//! The text your app stores for an [`Input`](crate::Input) or a
//! [`TextArea`](crate::TextArea), and the pieces a text component is built
//! from.
//!
//! Text fields are controlled like everything else: the content lives in app
//! state as an [`InputState`] or a [`TextAreaState`]. A keystroke takes the
//! current state, applies the edit, and emits a *new* state for the app to
//! store.
//!
//! Editing, cursor movement, selection, and scrolling belong to the
//! [`ratatui_textarea`] editor each state wraps. This module re-exports the
//! editor types a component needs, so a component copied into your project
//! depends on `ratcn` and `ratatui` alone, and holds the mechanics both fields
//! share: the key conversion, the editor's binding table, the mapping from a
//! pointer to a place in the text, the selection a drag makes, and
//! [`single_line_event`], the whole event policy of a one-line field.
//!
//! Undo history is switched off: a state is replaced on every keystroke, which
//! is the wrong place to keep a stack of past states. An app that wants undo
//! keeps its own history of states, at the cost of a whole editor, text
//! included, for each one.

use std::{
    fmt,
    sync::atomic::{AtomicU64, Ordering},
};

pub use ratatui_textarea::{
    CursorMove, DataCursor, Input as EditorInput, Key as EditorKey, TextArea as Editor, WrapMode,
};

use ratatui::layout::{Alignment, Position, Rect};

use crate::runtime::{
    Event, EventCtx, EventResult, KeyCode, KeyEvent, Modifiers, MouseButton, MouseKind,
};

/// A version no other state holds: drawn on every construction and every edit.
fn next_version() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The text, cursor, and selection of a single-line field, stored in app
/// state.
///
/// What [`Input`](crate::Input) reads and emits. It stays one line: a line
/// break becomes a space at construction, and the component never inserts one.
///
/// There is no `PartialEq`, because the editor has none. Two states with the
/// same [`version`](Self::version) are the same state.
///
/// `Debug` prints the cursor and the version but never the text, so a message
/// or app state that is logged does not carry what the user typed. Print
/// [`value`](Self::value) to see it.
#[derive(Clone)]
pub struct InputState {
    // Boxed so the state stays small: it travels inside the app's message.
    editor: Box<Editor<'static>>,
    version: u64,
}

impl Default for InputState {
    fn default() -> Self {
        Self::new("")
    }
}

impl InputState {
    /// A state holding `value`, with the cursor at its end. Each line break in
    /// `value` — `\r\n`, `\n`, or `\r` — becomes a space, and so does each
    /// tab; every other control character is dropped, as in a paste.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let mut editor = Editor::new(vec![single_line(&value.into())]);
        editor.move_cursor(CursorMove::End);
        Self::from_editor(editor)
    }

    /// The state an edit produced: `editor` adopted as it is, under a fresh
    /// version.
    ///
    /// This is how a component hands back the editor it changed — the one it
    /// painted, or a clone of [`editor`](Self::editor), with a key or a paste
    /// applied. Nothing is rebuilt from the text, so the editor's selection
    /// and scroll position carry over. Undo history is switched off, and the
    /// settings a field paints its own way are cleared: a block, line numbers,
    /// an alignment other than left, and the editor's placeholder.
    ///
    /// An editor holding more than one line — a key handed to it split the
    /// line, say — is the exception: its lines are joined with spaces, and the
    /// state starts over from that text with the cursor on the character it
    /// was on. Its selection and scroll do not carry over.
    #[must_use]
    pub fn from_editor(mut editor: Editor<'static>) -> Self {
        if editor.lines().len() > 1 {
            let DataCursor(row, column) = editor.cursor();
            let lines = editor.lines();
            let cursor = lines[..row]
                .iter()
                .map(|line| line.chars().count() + 1)
                .sum::<usize>()
                + column;
            editor = Editor::new(vec![lines.join(" ")]);
            editor.move_cursor(CursorMove::Jump(
                0,
                u16::try_from(cursor).unwrap_or(u16::MAX),
            ));
        }
        adopt(&mut editor);
        Self {
            editor: Box::new(editor),
            version: next_version(),
        }
    }

    /// The current text.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.editor.lines()[0]
    }

    /// The cursor position, as a character index into [`value`](Self::value).
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.editor.cursor().1
    }

    /// The editor behind this state. A component clones it to paint or edit.
    #[must_use]
    pub fn editor(&self) -> &Editor<'static> {
        &self.editor
    }

    /// What identifies this state: unique across the process, and new after
    /// every edit. A component compares it to tell whether the state it
    /// painted is still the one the app holds.
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }
}

/// The text, cursor, and selection of a multi-line field, stored in app state.
///
/// The multi-line counterpart of [`InputState`], with the same contract: no
/// `PartialEq`, a [`version`](Self::version) that identifies the state, and a
/// `Debug` that leaves the text out.
#[derive(Clone)]
pub struct TextAreaState {
    // Boxed so the state stays small: it travels inside the app's message.
    editor: Box<Editor<'static>>,
    version: u64,
}

impl Default for TextAreaState {
    fn default() -> Self {
        Self::new("")
    }
}

impl TextAreaState {
    /// A state holding `value`, split into lines at each `\n`, `\r\n`, or
    /// `\r`, with tabs kept and every other control character dropped, as in
    /// a paste. The cursor starts at the end of the text.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let value: String = value
            .into()
            .replace("\r\n", "\n")
            .replace('\r', "\n")
            .chars()
            .filter(|char| matches!(char, '\n' | '\t') || !char.is_control())
            .collect();
        let mut editor = Editor::from(value.split('\n'));
        editor.move_cursor(CursorMove::Bottom);
        editor.move_cursor(CursorMove::End);
        Self::from_editor(editor)
    }

    /// The state an edit produced: `editor` adopted as it is, under a fresh
    /// version, with undo history switched off and the settings a field
    /// paints its own way cleared. See [`InputState::from_editor`].
    #[must_use]
    pub fn from_editor(mut editor: Editor<'static>) -> Self {
        adopt(&mut editor);
        Self {
            editor: Box::new(editor),
            version: next_version(),
        }
    }

    /// The current text, its lines joined with `\n`.
    #[must_use]
    pub fn value(&self) -> String {
        self.editor.lines().join("\n")
    }

    /// The current lines.
    #[must_use]
    pub fn lines(&self) -> &[String] {
        self.editor.lines()
    }

    /// The cursor position: the line, then the character index within it.
    #[must_use]
    pub fn cursor(&self) -> (usize, usize) {
        let DataCursor(row, column) = self.editor.cursor();
        (row, column)
    }

    /// The editor behind this state. A component clones it to paint or edit.
    #[must_use]
    pub fn editor(&self) -> &Editor<'static> {
        &self.editor
    }

    /// What identifies this state. See [`InputState::version`].
    #[must_use]
    pub const fn version(&self) -> u64 {
        self.version
    }
}

/// Ready `editor` to be a state, once, as it becomes one. History goes: a
/// state is replaced on every keystroke. So does whatever would draw the text
/// somewhere other than the cells a field reads clicks against — a block, line
/// numbers, another alignment — and the editor's placeholder, which a field
/// paints itself. The setters that re-measure the text run only when the
/// setting differs.
fn adopt(editor: &mut Editor<'static>) {
    editor.set_max_histories(0);
    editor.remove_block();
    if editor.line_number_style().is_some() {
        editor.remove_line_number();
    }
    if editor.alignment() != Alignment::Left {
        editor.set_alignment(Alignment::Left);
    }
    editor.set_placeholder_text("");
}

// Any field can hold a secret, and a state travels inside messages an app may
// log, so neither state prints its text.
impl fmt::Debug for InputState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputState")
            .field("cursor", &self.cursor())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for TextAreaState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextAreaState")
            .field("cursor", &self.cursor())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// Convert a key press into the editor's own input type.
///
/// The conversion is mechanical and carries no policy: which keys a field
/// takes, and which it leaves to bubble, is the component's decision. Two
/// adjustments make the editor see what the user meant:
///
/// - **`AltGr`.** Some terminals report `AltGr` as Ctrl+Alt, so `@`, `{`, or
///   `€` arrive looking like a chord. Ctrl+Alt with anything but an ASCII
///   letter or digit, or a control character, converts to the plain
///   character. The trade-off: a real Ctrl+Alt chord on punctuation or
///   Space, Ctrl+Alt+`[` say, is typed rather than delivered as a shortcut.
/// - **Chord letters.** The editor matches chords by lowercase letter, while
///   a backend reports Ctrl+Shift+A as `A`. A letter with Ctrl or Alt held
///   is lowercased; Shift stays set.
///
/// `None` only for [`KeyCode::BackTab`], which the editor has no key for.
#[must_use]
pub fn editor_input(event: &KeyEvent) -> Option<EditorInput> {
    let Modifiers {
        mut ctrl,
        mut alt,
        shift,
    } = event.modifiers;
    let key = match event.code {
        KeyCode::Char(char)
            if ctrl && alt && !char.is_ascii_alphanumeric() && !char.is_control() =>
        {
            ctrl = false;
            alt = false;
            EditorKey::Char(char)
        }
        KeyCode::Char(char) if ctrl || alt => EditorKey::Char(char.to_ascii_lowercase()),
        KeyCode::Char(char) => EditorKey::Char(char),
        KeyCode::Enter => EditorKey::Enter,
        KeyCode::Esc => EditorKey::Esc,
        KeyCode::Tab => EditorKey::Tab,
        KeyCode::BackTab => return None,
        KeyCode::Backspace => EditorKey::Backspace,
        KeyCode::Delete => EditorKey::Delete,
        KeyCode::Left => EditorKey::Left,
        KeyCode::Right => EditorKey::Right,
        KeyCode::Up => EditorKey::Up,
        KeyCode::Down => EditorKey::Down,
        KeyCode::Home => EditorKey::Home,
        KeyCode::End => EditorKey::End,
        KeyCode::PageUp => EditorKey::PageUp,
        KeyCode::PageDown => EditorKey::PageDown,
        KeyCode::F(number) => EditorKey::F(number),
    };
    Some(EditorInput {
        key,
        ctrl,
        alt,
        shift,
    })
}

/// Whether the editor binds `input` to something: an edit, a movement, a
/// selection, the yank buffer, or a page of scrolling.
///
/// This mirrors the keymap in upstream's [`Editor::input`], and a test holds
/// the two together. A component routes keys by it: a binding is consumed
/// even where it changes nothing — Ctrl+K at the end of the text — so that
/// whether a chord reaches the app never depends on where the cursor is. Shift
/// never decides a binding; the editor reads it as "select". The fields route
/// the copy and cut chords, Ctrl+C and Ctrl+X, themselves: they act only on a
/// selection, and bubble without one so that an app's Ctrl+C still works.
///
/// Undo and redo (Ctrl+U, Ctrl+R) are left out: a state keeps no history, so
/// in a state they do nothing. So is a control character typed as text, a tab
/// or an escape say, which the editor would insert unseen; a line break typed
/// is the editor's Enter.
#[must_use]
pub fn is_editor_binding(input: &EditorInput) -> bool {
    let EditorInput { key, ctrl, alt, .. } = *input;
    match key {
        EditorKey::Char(char) => match (ctrl, alt) {
            // Typing.
            (false, false) => !char.is_control() || matches!(char, '\n' | '\r'),
            (true, false) => matches!(
                char,
                'a' | 'b'
                    | 'c'
                    | 'd'
                    | 'e'
                    | 'f'
                    | 'h'
                    | 'j'
                    | 'k'
                    | 'm'
                    | 'n'
                    | 'p'
                    | 'v'
                    | 'w'
                    | 'x'
                    | 'y'
            ),
            (false, true) => matches!(
                char,
                'b' | 'd' | 'f' | 'h' | 'n' | 'p' | 'v' | '<' | '>' | '[' | ']'
            ),
            (true, true) => matches!(char, 'b' | 'f' | 'n' | 'p'),
        },
        EditorKey::Enter
        | EditorKey::Home
        | EditorKey::End
        | EditorKey::PageUp
        | EditorKey::PageDown
        | EditorKey::Copy
        | EditorKey::Cut
        | EditorKey::Paste
        | EditorKey::MouseScrollUp
        | EditorKey::MouseScrollDown => true,
        EditorKey::Tab => !ctrl && !alt,
        EditorKey::Backspace | EditorKey::Delete => !ctrl,
        // Alone, by character; with Ctrl, by word or paragraph; with
        // Ctrl+Alt, to the start or end of the line or the text.
        EditorKey::Left | EditorKey::Right | EditorKey::Up | EditorKey::Down => ctrl || !alt,
        _ => false,
    }
}

/// The move that puts the cursor on the character drawn under `pointer`.
///
/// `text` is where `editor` was painted, and the editor knows how far that
/// view is scrolled. A pointer outside `text` counts as one cell past the edge
/// it left by: that cell's character is the next one out of sight, so the
/// cursor steps onto it and the next paint scrolls it into view — a drag held
/// past an edge keeps extending as the pointer moves. Past the end of a line
/// the editor clamps to its end, and below the text to the last line.
#[must_use]
pub fn cursor_at(editor: &Editor<'_>, text: Rect, pointer: Position) -> CursorMove {
    let (top_row, top_column) = editor.scroll_offset();
    let along = |pointer: u16, start: u16, length: u16, scrolled: u16| {
        let offset = (i32::from(pointer) - i32::from(start))
            .min(i32::from(length))
            .max(-1);
        usize::try_from(i32::from(scrolled) + offset).unwrap_or(0)
    };
    let DataCursor(row, column) = editor.screen_to_data(
        along(pointer.y, text.y, text.height, top_row),
        along(pointer.x, text.x, text.width, top_column),
    );
    CursorMove::Jump(
        u16::try_from(row).unwrap_or(u16::MAX),
        u16::try_from(column).unwrap_or(u16::MAX),
    )
}

/// Select from `anchor` to `pointer`: the selection a drag makes, replacing
/// whatever was selected before. A drag that comes back to where it began
/// selects nothing — an empty selection is still one to the editor, and the
/// next arrow key would extend it.
pub fn select_dragged(editor: &mut Editor<'_>, anchor: CursorMove, pointer: CursorMove) {
    editor.cancel_selection();
    editor.move_cursor(anchor);
    let anchored = editor.cursor();
    editor.start_selection();
    editor.move_cursor(pointer);
    if editor.cursor() == anchored {
        editor.cancel_selection();
    }
}

/// Apply `event` to a one-line field: the editing rules
/// [`Input`](crate::Input) and the [`CommandPalette`](crate::CommandPalette)
/// prompt share, answered as the state the field should emit.
///
/// `editor` is the one the field last painted while the app still holds the
/// state it was painted from, since only it knows how far the view is
/// scrolled, and otherwise the state's own. `text` is where it was painted.
/// `well` is the field around it; a press there beside the text means that
/// end of the text, however it is scrolled. Pass `text` twice when nothing
/// flanks it.
///
/// - **Keys.** Enter, Tab, `BackTab`, Esc, the function keys, the vertical
///   keys, and the chords the editor binds to vertical moves or line breaks
///   are ignored: they belong to the caller, focus traversal or the app.
///   Ctrl+C and Ctrl+X act as [`Event::Copy`] and [`Event::Cut`]. Of the
///   rest, a key the editor binds is the field's even where it changes
///   nothing, and any other key is ignored so app shortcuts pass through.
/// - **Copy and cut** put the selection on the clipboard, and on the yank
///   buffer so Ctrl+Y pastes it back. A copy keeps the selection. Without a
///   selection the request is ignored, so an app's Ctrl+C still reaches it.
/// - **Paste** inserts the text as one line, as [`InputState::new`] does.
/// - **Mouse.** A primary press in `well` captures the pointer, remembers
///   where it landed, and is otherwise ignored so the runtime can focus the
///   field. A click puts the cursor there; a drag selects from it.
pub fn single_line_event(
    editor: &Editor<'static>,
    event: &Event,
    well: Rect,
    text: Rect,
    ctx: &mut EventCtx<'_>,
) -> EventResult<InputState> {
    // Leave keys to single_line_key and skip cloning the editor on hover.
    let mut next;
    match event {
        Event::Key(key) if !key.modifiers.ctrl || key.modifiers.alt => {
            return single_line_key(editor, *key);
        }
        Event::Key(KeyEvent {
            code: KeyCode::Char('c' | 'C'),
            ..
        })
        | Event::Copy => {
            if !has_selection(editor) {
                return EventResult::Ignored;
            }
            // Upstream's copy ends the selection, and a copy should not: a
            // second Ctrl+C would no longer find one, and bubble.
            let mut copied = editor.clone();
            copied.copy();
            next = editor.clone();
            next.set_yank_text(copied.yank_text());
            ctx.set_clipboard(next.yank_text());
        }
        Event::Key(KeyEvent {
            code: KeyCode::Char('x' | 'X'),
            ..
        })
        | Event::Cut => {
            if !has_selection(editor) {
                return EventResult::Ignored;
            }
            next = editor.clone();
            next.cut();
            ctx.set_clipboard(next.yank_text());
        }
        Event::Key(key) => return single_line_key(editor, *key),
        Event::Paste(pasted) => {
            let pasted = single_line(pasted);
            if pasted.is_empty() {
                return EventResult::Ignored;
            }
            next = editor.clone();
            next.insert_str(pasted);
        }
        Event::Mouse(mouse) => {
            let pointer = Position::new(mouse.column, mouse.row);
            let press = |editor: &Editor<'_>| {
                if well.contains(pointer) && pointer.x < text.x {
                    CursorMove::Head
                } else if well.contains(pointer) && pointer.x >= text.right() {
                    CursorMove::End
                } else {
                    cursor_at(editor, text, pointer)
                }
            };
            match mouse.kind {
                MouseKind::Down(MouseButton::Left) if well.contains(pointer) => {
                    ctx.capture_pointer(MouseButton::Left);
                    *ctx.transient() = DragAnchor(press(editor));
                    return EventResult::Ignored;
                }
                MouseKind::Click(MouseButton::Left) if ctx.pointer_captured() => {
                    next = editor.clone();
                    next.cancel_selection();
                    next.move_cursor(press(editor));
                }
                MouseKind::Drag(MouseButton::Left) if ctx.pointer_captured() => {
                    let DragAnchor(anchor) = *ctx.transient();
                    next = editor.clone();
                    select_dragged(&mut next, anchor, cursor_at(editor, text, pointer));
                }
                _ => return EventResult::Ignored,
            }
            if (editor.cursor(), editor.selection_range())
                == (next.cursor(), next.selection_range())
            {
                return EventResult::Consumed;
            }
        }
        _ => return EventResult::Ignored,
    }
    EventResult::Emit(InputState::from_editor(next))
}

/// A key a one-line field takes: emitted when it edits, moves or selects,
/// consumed when the editor binds it but nothing changes — Left at the start
/// of the text must not walk out into the enclosing component — and ignored
/// otherwise.
fn single_line_key(editor: &Editor<'static>, key: KeyEvent) -> EventResult<InputState> {
    if bubbles(key) {
        return EventResult::Ignored;
    }
    let Some(input) = editor_input(&key).filter(is_editor_binding) else {
        return EventResult::Ignored;
    };
    let mut next = editor.clone();
    // The yank buffer changes only with the text, or on a copy, which ends
    // the selection: neither goes unseen here.
    let before = (next.cursor(), next.selection_range());
    if next.input(input) || before != (next.cursor(), next.selection_range()) {
        EventResult::Emit(InputState::from_editor(next))
    } else {
        EventResult::Consumed
    }
}

/// The keys a one-line field leaves alone, whatever the editor binds them
/// to. Enter is the caller's to submit or run. Tab and `BackTab` belong to
/// focus traversal, Esc and the function keys to enclosing components and
/// the app. One line has no vertical movement to make, so the vertical keys
/// go too, with the chords the editor binds to the same moves. Ctrl+M and a
/// raw line break would insert a newline, and Ctrl+J — a line feed, as a
/// terminal reports it — would delete back to the start of the line.
fn bubbles(key: KeyEvent) -> bool {
    let Modifiers { ctrl, alt, .. } = key.modifiers;
    match key.code {
        KeyCode::Enter
        | KeyCode::Tab
        | KeyCode::BackTab
        | KeyCode::Esc
        | KeyCode::F(_)
        | KeyCode::Up
        | KeyCode::Down
        | KeyCode::PageUp
        | KeyCode::PageDown
        // A raw line break, under any modifiers.
        | KeyCode::Char('\n' | '\r') => true,
        KeyCode::Char(char) => match (ctrl, alt) {
            (false, false) => false,
            (true, false) => matches!(char.to_ascii_lowercase(), 'j' | 'm' | 'n' | 'p' | 'v'),
            (false, true) => matches!(
                char.to_ascii_lowercase(),
                'n' | 'p' | 'v' | '<' | '>' | '[' | ']'
            ),
            (true, true) => matches!(char.to_ascii_lowercase(), 'n' | 'p'),
        },
        _ => false,
    }
}

/// Whether `event` asks a field to copy or cut: [`Event::Copy`],
/// [`Event::Cut`], Ctrl+C or Ctrl+X. A field holding a secret refuses these
/// before [`single_line_event`] sees them, as a browser's password field does.
#[must_use]
pub fn is_clipboard_request(event: &Event) -> bool {
    match event {
        Event::Copy | Event::Cut => true,
        Event::Key(key) => {
            key.modifiers.ctrl
                && !key.modifiers.alt
                && matches!(key.code, KeyCode::Char('c' | 'C' | 'x' | 'X'))
        }
        _ => false,
    }
}

fn has_selection(editor: &Editor<'_>) -> bool {
    editor
        .selection_range()
        .is_some_and(|(from, to)| from != to)
}

/// Text as one line: each line break and each tab becomes a space, and every
/// other control character is dropped.
fn single_line(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter_map(|char| match char {
            '\n' | '\r' | '\t' => Some(' '),
            char if char.is_control() => None,
            char => Some(char),
        })
        .collect()
}

/// The character a press landed on, kept at the field's identity while the
/// button is held: where the selection a drag makes begins. It is a position
/// in the text, not on screen, so it holds while the drag scrolls the view.
#[derive(Clone, Copy)]
struct DragAnchor(CursorMove);

impl Default for DragAnchor {
    fn default() -> Self {
        Self(CursorMove::Jump(0, 0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    const ALT: Modifiers = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    const CTRL_ALT: Modifiers = Modifiers {
        ctrl: true,
        alt: true,
        shift: false,
    };

    fn convert(code: KeyCode, modifiers: Modifiers) -> EditorInput {
        editor_input(&KeyEvent { code, modifiers }).expect("the editor has this key")
    }

    /// What the editor does with a converted key, which is the point of
    /// converting it: `(text, cursor column, selection)` afterwards.
    fn apply(text: &str, code: KeyCode, modifiers: Modifiers) -> (String, usize, bool) {
        let mut editor = InputState::new(text).editor().clone();
        editor.input(convert(code, modifiers));
        (
            editor.lines()[0].clone(),
            editor.cursor().1,
            editor.is_selecting(),
        )
    }

    #[test]
    fn states_start_with_the_cursor_at_the_end() {
        let input = InputState::new("hello");
        assert_eq!((input.value(), input.cursor()), ("hello", 5));

        let area = TextAreaState::new("one\ntwo");
        assert_eq!(area.lines(), ["one", "two"]);
        assert_eq!(area.value(), "one\ntwo");
        assert_eq!(area.cursor(), (1, 3));

        assert_eq!(InputState::default().value(), "");
        assert_eq!(TextAreaState::default().lines(), [""]);
        assert_eq!(
            TextAreaState::new("one\r\ntwo\n").lines(),
            ["one", "two", ""],
            "a Windows line ending must not leave a carriage return in the line"
        );
        assert_eq!(
            TextAreaState::new("one\rtwo").lines(),
            ["one", "two"],
            "a bare carriage return breaks the line, as it does in a paste"
        );
    }

    /// The version is how a component tells "the state I painted" from "a
    /// state the app replaced it with", so no two distinct states may share
    /// one — not even two built from the same text — while a clone, which is
    /// the same state, must keep it.
    #[test]
    fn every_construction_and_edit_takes_a_fresh_version() {
        let first = InputState::new("same");
        let second = InputState::new("same");
        assert_ne!(first.version(), second.version());
        assert_eq!(first.clone().version(), first.version());

        let edited = InputState::from_editor(first.editor().clone());
        assert_ne!(edited.version(), first.version());

        let area = TextAreaState::new("same");
        assert_ne!(area.version(), TextAreaState::new("same").version());
        assert_ne!(
            TextAreaState::from_editor(area.editor().clone()).version(),
            area.version()
        );
        assert_ne!(InputState::default().version(), area.version());
    }

    /// A state is replaced on every keystroke, so an undo stack inside it
    /// would be copied with each one. `from_editor` is the only way in, and it
    /// switches history off whatever the editor arrived with.
    #[test]
    fn history_is_off_in_every_state() {
        assert_eq!(InputState::new("a").editor().max_histories(), 0);
        assert_eq!(TextAreaState::new("a").editor().max_histories(), 0);
        assert_eq!(
            InputState::from_editor(Editor::default())
                .editor()
                .max_histories(),
            0
        );
        assert_eq!(
            TextAreaState::from_editor(Editor::default())
                .editor()
                .max_histories(),
            0
        );
    }

    /// A value often comes from data the app does not control — a record,
    /// a file, a paste through some other route — and a line break in it is
    /// no reason to crash. Each one becomes a space, as a paste's would, and
    /// so does a tab.
    #[test]
    fn an_input_state_flattens_line_breaks_to_spaces() {
        let state = InputState::new("one\r\ntwo\nthree\rfour\tfive");
        assert_eq!(state.value(), "one two three four five");
        assert_eq!(state.cursor(), 23);
    }

    /// The buffer draws no control character, so one kept in a state would
    /// be a cell with no cursor, a Right that looks dead, and an escape the
    /// app gets back from `value()`. Data the app does not control goes in
    /// as a paste would.
    #[test]
    fn states_drop_control_characters_as_a_paste_does() {
        let input = InputState::new("a\u{1b}[2Jb\u{7}c\u{0}");
        assert_eq!((input.value(), input.cursor()), ("a[2Jbc", 6));

        let area = TextAreaState::new("a\u{1b}[2J\tb\r\nc\u{7}\u{0}");
        assert_eq!(area.lines(), ["a[2J\tb", "c"]);
        assert_eq!(area.cursor(), (1, 1));
    }

    /// A state travels inside the app's messages, and an app that logs those
    /// must not write what the user typed: any field can hold a secret. The
    /// cursor and version are still there to follow an edit by.
    #[test]
    fn debug_leaves_the_text_out_and_shows_the_cursor_and_version() {
        #[derive(Debug)]
        #[expect(dead_code, reason = "read through Debug alone")]
        enum Msg {
            Password(InputState),
            Notes(TextAreaState),
        }

        let input = InputState::new("hunter2");
        let area = TextAreaState::new("my\nhunter2");
        let input_debug = format!(
            "InputState {{ cursor: 7, version: {}, .. }}",
            input.version()
        );
        let area_debug = format!(
            "TextAreaState {{ cursor: (1, 7), version: {}, .. }}",
            area.version()
        );
        assert_eq!(format!("{input:?}"), input_debug);
        assert_eq!(format!("{area:?}"), area_debug);
        assert_eq!(
            format!("{:?}", Msg::Password(input)),
            format!("Password({input_debug})")
        );
        assert_eq!(
            format!("{:?}", Msg::Notes(area)),
            format!("Notes({area_debug})")
        );
    }

    /// An editor reaches `from_editor` with a line break in it when a key
    /// split its line — Enter handed to it by a loop of the app's own. That
    /// is no reason to crash: the lines are joined, as `new` would join them,
    /// and the cursor stays on the character it was on.
    #[test]
    fn an_input_state_joins_a_multi_line_editor() {
        let mut editor = Editor::from(["one", "two"]);
        editor.move_cursor(CursorMove::Jump(1, 1));
        let state = InputState::from_editor(editor);
        assert_eq!((state.value(), state.cursor()), ("one two", 5));
    }

    #[test]
    fn every_key_maps_to_the_editors_key_of_the_same_name() {
        for (code, key) in [
            (KeyCode::Char('a'), EditorKey::Char('a')),
            (KeyCode::Char('A'), EditorKey::Char('A')),
            (KeyCode::Char('é'), EditorKey::Char('é')),
            (KeyCode::Enter, EditorKey::Enter),
            (KeyCode::Esc, EditorKey::Esc),
            (KeyCode::Tab, EditorKey::Tab),
            (KeyCode::Backspace, EditorKey::Backspace),
            (KeyCode::Delete, EditorKey::Delete),
            (KeyCode::Left, EditorKey::Left),
            (KeyCode::Right, EditorKey::Right),
            (KeyCode::Up, EditorKey::Up),
            (KeyCode::Down, EditorKey::Down),
            (KeyCode::Home, EditorKey::Home),
            (KeyCode::End, EditorKey::End),
            (KeyCode::PageUp, EditorKey::PageUp),
            (KeyCode::PageDown, EditorKey::PageDown),
            (KeyCode::F(5), EditorKey::F(5)),
        ] {
            assert_eq!(
                convert(code, Modifiers::NONE),
                EditorInput {
                    key,
                    ctrl: false,
                    alt: false,
                    shift: false,
                },
                "{code:?}"
            );
        }
    }

    #[test]
    fn back_tab_has_no_editor_key() {
        assert_eq!(editor_input(&KeyEvent::new(KeyCode::BackTab)), None);
    }

    #[test]
    fn modifiers_are_carried_through() {
        for modifiers in [CTRL, ALT, SHIFT, CTRL_ALT] {
            let input = convert(KeyCode::Left, modifiers);
            assert_eq!(
                (input.key, input.ctrl, input.alt, input.shift),
                (
                    EditorKey::Left,
                    modifiers.ctrl,
                    modifiers.alt,
                    modifiers.shift
                )
            );
        }
    }

    /// A shifted letter is text: the backend already delivers the capital,
    /// and it must be inserted as such, Shift flag or not.
    #[test]
    fn shift_types_the_shifted_character() {
        assert_eq!(
            apply("ab", KeyCode::Char('C'), SHIFT),
            ("abC".to_owned(), 3, false)
        );
        assert_eq!(
            apply("ab", KeyCode::Char('!'), SHIFT),
            ("ab!".to_owned(), 3, false)
        );
    }

    /// Shift with a movement key is how the editor selects, so the flag must
    /// arrive on the converted key.
    #[test]
    fn shift_with_a_movement_key_selects() {
        assert_eq!(
            apply("abc", KeyCode::Left, SHIFT),
            ("abc".to_owned(), 2, true)
        );
        assert_eq!(
            apply("abc", KeyCode::Left, Modifiers::NONE),
            ("abc".to_owned(), 2, false)
        );
        assert_eq!(
            apply("abc", KeyCode::Home, SHIFT),
            ("abc".to_owned(), 0, true)
        );
    }

    /// The editor's readline chords must still be chords after conversion,
    /// not inserted letters.
    #[test]
    fn ctrl_chords_reach_the_editor_as_chords() {
        let ctrl = |char| apply("one two", KeyCode::Char(char), CTRL);
        assert_eq!(ctrl('a'), ("one two".to_owned(), 0, false), "head");
        assert_eq!(ctrl('b'), ("one two".to_owned(), 6, false), "back");
        assert_eq!(ctrl('h'), ("one tw".to_owned(), 6, false), "backspace");
        assert_eq!(ctrl('w'), ("one ".to_owned(), 4, false), "delete word");
        assert_eq!(ctrl('j'), (String::new(), 0, false), "delete to head");
        assert_eq!(
            apply("one two", KeyCode::Left, CTRL),
            ("one two".to_owned(), 4, false),
            "word back"
        );
    }

    #[test]
    fn alt_chords_reach_the_editor_as_chords() {
        assert_eq!(
            apply("one two", KeyCode::Char('b'), ALT),
            ("one two".to_owned(), 4, false),
            "word back"
        );
        assert_eq!(
            apply("one two", KeyCode::Backspace, ALT),
            ("one ".to_owned(), 4, false),
            "delete word"
        );
    }

    /// A backend reports Ctrl+Shift+A as `A`, and the editor matches chords
    /// by lowercase letter: without the lowercasing the chord would do
    /// nothing, and selecting to the head of the line would be unreachable.
    #[test]
    fn a_shifted_chord_letter_is_lowercased_and_keeps_shift() {
        let input = convert(
            KeyCode::Char('A'),
            Modifiers {
                ctrl: true,
                alt: false,
                shift: true,
            },
        );
        assert_eq!(
            input,
            EditorInput {
                key: EditorKey::Char('a'),
                ctrl: true,
                alt: false,
                shift: true,
            }
        );
        assert_eq!(
            apply(
                "abc",
                KeyCode::Char('A'),
                Modifiers {
                    ctrl: true,
                    alt: false,
                    shift: true,
                }
            ),
            ("abc".to_owned(), 0, true)
        );
        assert_eq!(convert(KeyCode::Char('B'), ALT).key, EditorKey::Char('b'));
    }

    /// `AltGr` characters arrive as Ctrl+Alt on some terminals. They are text
    /// the user typed, and must be inserted rather than dropped as an unknown
    /// chord.
    #[test]
    fn altgr_characters_are_typed_as_plain_text() {
        for char in ['@', '{', '}', '[', ']', '\\', '|', '~', '€', 'ł', 'µ'] {
            assert_eq!(
                convert(KeyCode::Char(char), CTRL_ALT),
                EditorInput {
                    key: EditorKey::Char(char),
                    ctrl: false,
                    alt: false,
                    shift: false,
                },
                "{char:?}"
            );
            assert_eq!(
                apply("a", KeyCode::Char(char), CTRL_ALT),
                (format!("a{char}"), 2, false),
                "{char:?}"
            );
        }
    }

    /// A control character is never `AltGr` output, and must not become an
    /// unmodified one: Ctrl+Alt+`\n` typed as text would split a one-line
    /// field.
    #[test]
    fn ctrl_alt_control_characters_stay_chords() {
        for char in ['\n', '\r', '\t', '\u{1b}'] {
            let input = convert(KeyCode::Char(char), CTRL_ALT);
            assert_eq!((input.ctrl, input.alt), (true, true), "{char:?}");
            assert!(!is_editor_binding(&input), "{char:?}");
        }
    }

    /// A control character typed as text would be an invisible one in the
    /// field: a tab character, an escape for the terminal to act on. A line
    /// break is the editor's Enter, not text.
    #[test]
    fn a_control_character_is_never_typed() {
        for char in ['\t', '\u{1b}', '\u{7}', '\u{0}'] {
            let input = convert(KeyCode::Char(char), Modifiers::NONE);
            assert!(!is_editor_binding(&input), "{char:?}");
        }
        assert!(is_editor_binding(&convert(
            KeyCode::Char('\n'),
            Modifiers::NONE
        )));
    }

    /// An ASCII letter or digit with Ctrl+Alt is a real chord — the editor
    /// binds Ctrl+Alt+B/F/N/P, and the rest are the app's shortcuts — so it
    /// must never be typed.
    #[test]
    fn ctrl_alt_letters_and_digits_stay_chords() {
        for char in ['b', 'f', 's', 'S', '1'] {
            let input = convert(KeyCode::Char(char), CTRL_ALT);
            assert_eq!(
                (input.key, input.ctrl, input.alt),
                (EditorKey::Char(char.to_ascii_lowercase()), true, true),
                "{char:?}"
            );
        }
        assert_eq!(
            apply("abc", KeyCode::Char('b'), CTRL_ALT),
            ("abc".to_owned(), 0, false),
            "the editor's Ctrl+Alt+B moves to the head"
        );
        assert_eq!(
            apply("abc", KeyCode::Char('s'), CTRL_ALT),
            ("abc".to_owned(), 3, false),
            "an unbound chord changes nothing"
        );
    }

    /// The binding table has to be the editor's keymap, or a key would be
    /// consumed while doing nothing, or bubble to the app after the editor
    /// acted on it. Every key, under every modifier, is tried on editors
    /// where each binding has something to do: a key is a binding exactly
    /// when it changes the text, the cursor, the selection, the yank buffer,
    /// or the view in one of them. Undo and redo change nothing, because a
    /// state keeps no history, so they are not bindings; nor is a control
    /// character typed as text, which the editor would insert unseen.
    #[test]
    fn the_binding_table_is_the_editors_keymap() {
        let text = (0..30)
            .map(|line| if line % 10 == 9 { "" } else { "one two three" })
            .collect::<Vec<_>>()
            .join("\n");
        let mut plain = TextAreaState::new(text).editor().clone();
        plain.move_cursor(CursorMove::Jump(15, 5));
        plain.set_yank_text("yanked");
        let area = ratatui::layout::Rect::new(0, 0, 20, 5);
        ratatui::widgets::Widget::render(&plain, area, &mut ratatui::buffer::Buffer::empty(area));
        let mut selecting = plain.clone();
        selecting.start_selection();
        selecting.move_cursor(CursorMove::Forward);
        let observe = |editor: &Editor<'_>| {
            (
                editor.lines().to_vec(),
                editor.cursor(),
                editor.selection_range(),
                editor.yank_text(),
                editor.scroll_offset(),
            )
        };

        let mut keys = vec![
            EditorKey::Enter,
            EditorKey::Esc,
            EditorKey::Tab,
            EditorKey::Backspace,
            EditorKey::Delete,
            EditorKey::Left,
            EditorKey::Right,
            EditorKey::Up,
            EditorKey::Down,
            EditorKey::Home,
            EditorKey::End,
            EditorKey::PageUp,
            EditorKey::PageDown,
            EditorKey::F(1),
            EditorKey::Copy,
            EditorKey::Cut,
            EditorKey::Paste,
            EditorKey::MouseScrollUp,
            EditorKey::MouseScrollDown,
            EditorKey::Null,
        ];
        keys.extend(
            ('a'..='z')
                .chain([
                    'A', '1', ' ', '<', '>', '[', ']', '\n', '\r', '\t', '\u{1b}',
                ])
                .map(EditorKey::Char),
        );
        for key in keys {
            for bits in 0..8 {
                let input = EditorInput {
                    key,
                    ctrl: bits & 1 != 0,
                    alt: bits & 2 != 0,
                    shift: bits & 4 != 0,
                };
                let acts = [&plain, &selecting].into_iter().any(|editor| {
                    let mut edited = editor.clone();
                    edited.input(input.clone());
                    observe(&edited) != observe(editor)
                });
                let control_text = !input.ctrl
                    && !input.alt
                    && matches!(key, EditorKey::Char(char) if char.is_control() && !matches!(char, '\n' | '\r'));
                assert_eq!(
                    is_editor_binding(&input),
                    acts && !control_text,
                    "{input:?}"
                );
            }
        }
    }

    /// Alt alone is not `AltGr`: Alt+`<` is the editor's jump-to-top chord and
    /// must stay one.
    #[test]
    fn a_single_modifier_never_becomes_plain_text() {
        for modifiers in [CTRL, ALT] {
            let input = convert(KeyCode::Char('<'), modifiers);
            assert_eq!(
                (input.key, input.ctrl, input.alt),
                (EditorKey::Char('<'), modifiers.ctrl, modifiers.alt)
            );
        }
    }
}
