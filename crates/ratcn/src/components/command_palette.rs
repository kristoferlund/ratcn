//! Search a set of named actions without committing the highlighted result.

use std::{fmt, sync::Arc};

use crate::{
    InputState, ListItem, Theme,
    linear_nav::{self, Axis, NavOutcome},
    list_core::{PressedItem, RowViewport, WheelHold},
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, KeyEvent, MouseButton,
        MouseKind, PaintCtx, PointerShape, ScopeOptions,
    },
    text_edit::{self, WrapMode},
    theme::resolve_style,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Widget},
};

/// Styles for the prompt and result rows.
#[derive(Clone, Copy, Debug)]
pub struct CommandPaletteStyle {
    /// Normal text and panel fill.
    pub panel: Style,
    /// Search prompt and border.
    pub accent: Style,
    /// Highlighted result.
    pub cursor: Style,
    /// Unavailable commands and empty states.
    pub muted: Style,
}
impl CommandPaletteStyle {
    /// Resolve panel and highlight from the host theme.
    #[must_use]
    pub fn from_theme(t: &Theme) -> Self {
        let panel = Style::default().fg(t.foreground).bg(t.surface);
        Self {
            panel,
            accent: panel.fg(t.primary),
            cursor: panel.fg(t.primary_foreground).bg(t.primary),
            muted: panel.fg(t.muted_foreground),
        }
    }
}

// Keep indices into the declaration; ranking never copies command labels.
// Prefer prefixes, then contiguous matches, then compact subsequences.
fn matches<T>(items: &[ListItem<T>], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..items.len()).collect();
    }
    let mut hits = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let label = item.label().to_lowercase();
        let score = if let Some(start) = label.find(&query) {
            (u8::from(start != 0), start)
        } else {
            let mut chars = label.chars().enumerate();
            let mut first = None;
            let mut last = 0;
            let found = query.chars().all(|needle| {
                let Some((i, _)) = chars.find(|(_, ch)| *ch == needle) else {
                    return false;
                };
                first.get_or_insert(i);
                last = i;
                true
            });
            if !found {
                continue;
            }
            (2, last - first.unwrap_or(0))
        };
        hits.push((score, index));
    }
    hits.sort_unstable();
    hits.into_iter().map(|(_, i)| i).collect()
}

fn cursor<T: PartialEq>(
    items: &[ListItem<T>],
    mut hits: impl Iterator<Item = usize>,
    focused: Option<&T>,
) -> Option<usize> {
    // A vanished or newly disabled command is not permission to run a
    // different one. Only an explicitly unset cursor defaults to the first.
    hits.position(|i| !items[i].is_disabled() && focused.is_none_or(|key| items[i].value() == key))
}

fn parts(area: Rect) -> (Rect, Rect) {
    let inner = Block::bordered().inner(area);
    let field = Rect::new(
        inner.x.saturating_add(2),
        inner.y,
        inner.width.saturating_sub(2),
        inner.height.min(1),
    );
    let rows = Rect::new(
        inner.x,
        inner.y.saturating_add(2),
        inner.width,
        inner.height.saturating_sub(2),
    );
    (field, rows)
}

/// Paint a single-line prompt and its ranked results. With no current key
/// the first enabled match is highlighted, just as Enter would choose it.
#[derive(Debug)]
#[must_use]
pub struct CommandPaletteWidget<'a, T> {
    items: &'a [ListItem<T>],
    query: &'a InputState,
    hits: Vec<usize>,
    focused_item: Option<&'a T>,
    focused: bool,
    disabled: bool,
    offset: Option<usize>,
    style: CommandPaletteStyle,
}
impl<'a, T> CommandPaletteWidget<'a, T> {
    /// Search command labels in declaration order, breaking ties by that order.
    pub fn new(items: &'a [ListItem<T>], query: &'a InputState) -> Self {
        Self::with_hits(items, query, matches(items, query.value()))
    }
    fn with_hits(items: &'a [ListItem<T>], query: &'a InputState, hits: Vec<usize>) -> Self {
        Self {
            items,
            query,
            hits,
            focused_item: None,
            focused: false,
            disabled: false,
            offset: None,
            style: CommandPaletteStyle::from_theme(&Theme::default_dark()),
        }
    }
    /// Choose a result by key, not rank.
    pub fn focused_item(mut self, value: Option<&'a T>) -> Self {
        self.focused_item = value;
        self
    }
    /// Show the editing cursor.
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
    /// Dim the prompt and results.
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Override the default dark style.
    pub const fn style(mut self, style: CommandPaletteStyle) -> Self {
        self.style = style;
        self
    }
}

impl<T: PartialEq> Widget for CommandPaletteWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let (field, rows) = parts(area);
        let style = self.style;
        Clear.render(area, buf);
        let accent = if self.disabled {
            style.muted
        } else {
            style.accent
        };
        Block::bordered()
            .style(style.panel)
            .border_style(accent)
            .render(area, buf);
        if field.is_empty() {
            return;
        }
        buf.set_string(field.x - 2, field.y, "> ", accent);
        let mut editor = self.query.editor().clone();
        editor.set_wrap_mode(WrapMode::None);
        editor.clear_mask_char();
        editor.set_style(if self.disabled {
            style.muted
        } else {
            style.panel
        });
        editor.set_cursor_line_style(Style::default());
        editor.set_selection_style(style.cursor);
        let editing = self.focused && !self.disabled;
        editor.set_cursor_style(if editing {
            style.cursor
        } else {
            Style::default()
        });
        (&editor).render(field, buf);
        if self.query.value().is_empty() {
            Span::styled("Search commands", style.muted).render(field, buf);
            if editing {
                buf.set_style(Rect::new(field.x, field.y, 1, 1), style.cursor);
            }
        }
        if rows.is_empty() {
            return;
        }
        for x in rows.x..rows.right() {
            buf.set_string(x, rows.y - 1, "─", style.muted);
        }
        if self.hits.is_empty() {
            Line::styled(" No matching commands", style.muted).render(rows, buf);
            return;
        }
        let current = cursor(self.items, self.hits.iter().copied(), self.focused_item);
        let start = self.offset.unwrap_or_else(|| {
            linear_nav::cursor_visible_offset(self.hits.len(), usize::from(rows.height), 0, current)
        });
        for (row, (i, index)) in rows.rows().zip(self.hits.iter().enumerate().skip(start)) {
            let item = &self.items[*index];
            let selected = current == Some(i) && !self.disabled;
            let color = if self.disabled || item.is_disabled() {
                style.muted
            } else if selected {
                style.cursor.add_modifier(Modifier::BOLD)
            } else {
                style.panel
            };
            buf.set_style(row, color);
            let marker = if selected { "> " } else { "  " };
            Line::from(vec![Span::raw(marker), Span::raw(item.label())]).render(row, buf);
        }
    }
}

type QueryBinding<S, M> = (Box<dyn Fn(&S) -> &InputState>, Box<dyn Fn(InputState) -> M>);
type FocusBinding<T, S, M> = (Box<dyn Fn(&S) -> Option<T>>, Box<dyn Fn(T) -> M>);
type StyleFn = Box<dyn Fn(&Theme) -> CommandPaletteStyle>;

/// An inline or modal command search. Bind the query, item focus and action.
/// Clear item focus when the query changes to start at the best enabled match.
/// An empty result set remains editable. The host opens and closes the palette.
///
/// ```
/// use ratcn::{CommandPalette, InputState, ListItem};
/// # struct State { query: InputState, cursor: Option<u8> }
/// # enum Msg { Query(InputState), Focus(u8), Run(u8) }
/// let palette = CommandPalette::new([ListItem::new(1, "New invoice")])
///     .query(|s: &State| &s.query, Msg::Query)
///     .item_focus(|s| s.cursor, Msg::Focus)
///     .on_select(Msg::Run);
/// ```
pub struct CommandPalette<T, S, M> {
    items: Arc<[ListItem<T>]>,
    query: Option<QueryBinding<S, M>>,
    focus: Option<FocusBinding<T, S, M>>,
    select: Option<Box<dyn Fn(T) -> M>>,
    dismiss: Option<Box<dyn Fn() -> M>>,
    style: Option<StyleFn>,
    disabled: bool,
    // Mapping for the last declared result list. Fast keyboard edits instead
    // resolve matches from the live query, even before a second declaration.
    visible: Vec<ListItem<usize>>,
    declared_query: Option<u64>,
    viewport: RowViewport,
}
impl<T: fmt::Debug, S, M> fmt::Debug for CommandPalette<T, S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandPalette")
            .field("items", &self.items)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl<T, S, M> CommandPalette<T, S, M> {
    /// Keys must be unique; duplicates panic during debug declaration.
    pub fn new(items: impl IntoIterator<Item = impl Into<ListItem<T>>>) -> Self {
        Self::from_shared(items.into_iter().map(Into::into).collect())
    }
    /// Reuse a command list across frames.
    pub fn from_shared(items: Arc<[ListItem<T>]>) -> Self {
        Self {
            items,
            query: None,
            focus: None,
            select: None,
            dismiss: None,
            style: None,
            disabled: false,
            visible: Vec::new(),
            declared_query: None,
            viewport: RowViewport::new(1),
        }
    }
    /// Bind the search editor. Store the returned state in full.
    #[must_use]
    pub fn query(
        mut self,
        read: impl Fn(&S) -> &InputState + 'static,
        on_change: impl Fn(InputState) -> M + 'static,
    ) -> Self {
        self.query = Some((Box::new(read), Box::new(on_change)));
        self
    }
    /// Bind the highlighted command independently of activation.
    #[must_use]
    pub fn item_focus(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_change: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.focus = Some((Box::new(read), Box::new(on_change)));
        self
    }
    /// Invoke an enabled command by value on Enter or click.
    #[must_use]
    pub fn on_select(mut self, select: impl Fn(T) -> M + 'static) -> Self {
        self.select = Some(Box::new(select));
        self
    }
    /// Request dismissal on plain Escape. Without a handler Escape bubbles.
    #[must_use]
    pub fn on_dismiss(mut self, dismiss: impl Fn() -> M + 'static) -> Self {
        self.dismiss = Some(Box::new(dismiss));
        self
    }
    /// Dim the palette and skip it in focus traversal.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Override the theme-derived styles.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> CommandPaletteStyle + 'static) -> Self {
        self.style = Some(Box::new(style));
        self
    }
    fn active(&self) -> bool {
        !self.disabled && self.query.is_some() && self.focus.is_some() && self.select.is_some()
    }
    fn item_at(&self, area: Rect, p: Position) -> Option<&ListItem<T>> {
        let i = self.viewport.row_at(area, self.visible.len(), p.x, p.y)?;
        Some(&self.items[*self.visible[i].value()])
    }
}

fn edit<M>(key: KeyEvent, query: &InputState, change: &dyn Fn(InputState) -> M) -> EventResult<M> {
    if matches!(
        key.code,
        KeyCode::Tab
            | KeyCode::BackTab
            | KeyCode::Esc
            | KeyCode::Enter
            | KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::F(_)
            | KeyCode::Char('\n' | '\r')
    ) || (key.modifiers.ctrl
        && matches!(key.code, KeyCode::Char('j' | 'J' | 'm' | 'M' | 'v' | 'V')))
    {
        return EventResult::Ignored;
    }
    let Some(input) = text_edit::editor_input(&key).filter(text_edit::is_editor_binding) else {
        return EventResult::Ignored;
    };
    let mut editor = query.editor().clone();
    let before = (editor.cursor(), editor.selection_range());
    if editor.input(input) || before != (editor.cursor(), editor.selection_range()) {
        EventResult::Emit(change(InputState::from_editor(editor)))
    } else {
        EventResult::Consumed
    }
}

impl<T: PartialEq, S, M> CommandPalette<T, S, M> {
    fn scroll_view(
        &mut self,
        dir: crate::runtime::ScrollDirection,
        focus: Option<&T>,
        rows: Rect,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        let current = cursor(
            &self.items,
            self.visible.iter().map(|row| *row.value()),
            focus,
        );
        if self
            .viewport
            .wheel(dir, &self.visible, current, rows, ctx)
            .is_some()
        {
            EventResult::Consumed
        } else {
            EventResult::Ignored
        }
    }
}

impl<T: Clone + PartialEq + 'static, S, M> Component<S, M> for CommandPalette<T, S, M> {
    fn scope_options(&self, _: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(self.active())
    }
    fn interaction_area(&self, area: Rect, _: &S) -> Rect {
        let (field, rows) = parts(area);
        if rows.is_empty() || field.is_empty() {
            Rect::ZERO
        } else {
            area
        }
    }
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        #[cfg(debug_assertions)]
        crate::list_core::assert_unique_values(
            self.items.iter().map(ListItem::value),
            "CommandPalette",
        );
        let state = ctx.state();
        let query = self.query.as_ref().map(|(read, _)| read(state));
        self.declared_query = query.map(InputState::version);
        let hits = matches(&self.items, query.map_or("", InputState::value));
        let value = self.focus.as_ref().and_then(|(read, _)| read(state));
        let current = cursor(&self.items, hits.iter().copied(), value.as_ref());
        self.visible = hits.into_iter().map(|i| ListItem::new(i, "")).collect();
        WheelHold::settle_in(
            ctx,
            &self.visible,
            current,
            None,
            &mut self.viewport,
            parts(ctx.area()).1,
        );
    }
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let state = ctx.state();
        let empty;
        let query = if let Some((read, _)) = &self.query {
            read(state)
        } else {
            empty = InputState::default();
            &empty
        };
        let value = self.focus.as_ref().and_then(|(read, _)| read(state));
        let hits = self.visible.iter().map(|row| *row.value()).collect();
        let mut widget = CommandPaletteWidget::with_hits(&self.items, query, hits)
            .focused_item(value.as_ref())
            .focused(ctx.focused())
            .disabled(!self.active())
            .style(resolve_style(
                self.style.as_deref(),
                ctx.theme,
                CommandPaletteStyle::from_theme,
            ));
        widget.offset = Some(self.viewport.painted_offset());
        let area = ctx.area();
        if self.active()
            && ctx
                .hover_position()
                .and_then(|p| self.item_at(parts(area).1, p))
                .is_some_and(|item| !item.is_disabled())
        {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        ctx.widget(widget, area);
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        let (Some((read, change)), Some((focused, move_to)), Some(run)) =
            (&self.query, &self.focus, &self.select)
        else {
            return EventResult::Ignored;
        };
        if self.disabled {
            return EventResult::Ignored;
        }
        let query = read(state);
        let focus = focused(state);
        let rows = parts(ctx.area()).1;
        match event {
            // A query edit invalidates row geometry until the next declaration.
            Event::Mouse(_) if self.declared_query != Some(query.version()) => {
                EventResult::Consumed
            }
            Event::Mouse(mouse) => {
                if let MouseKind::Scroll(dir) = mouse.kind {
                    return self.scroll_view(dir, focus.as_ref(), rows, ctx);
                }
                let hit = self.item_at(rows, Position::new(mouse.column, mouse.row));
                let value = hit.filter(|item| !item.is_disabled()).map(ListItem::value);
                match mouse.kind {
                    MouseKind::Down(MouseButton::Left) => {
                        PressedItem::press(ctx, value.cloned());
                        if hit.is_some() && value.is_none() {
                            EventResult::Consumed
                        } else {
                            EventResult::Ignored
                        }
                    }
                    MouseKind::Moved => match value {
                        Some(v) if Some(v) != focus.as_ref() => {
                            EventResult::Emit(move_to(v.clone()))
                        }
                        _ => EventResult::Ignored,
                    },
                    MouseKind::Click(MouseButton::Left) if PressedItem::releases_on(ctx, value) => {
                        value.map_or(EventResult::Ignored, |v| EventResult::Emit(run(v.clone())))
                    }
                    _ => EventResult::Ignored,
                }
            }
            Event::Key(key) if key.code == KeyCode::Esc && !key.modifiers.any() => self
                .dismiss
                .as_ref()
                .map_or(EventResult::Ignored, |close| EventResult::Emit(close())),
            Event::Key(key) if is_result_key(*key) => {
                let hits = matches(&self.items, query.value());
                let current = cursor(&self.items, hits.iter().copied(), focus.as_ref());
                if key.code == KeyCode::Enter {
                    return current.map_or(EventResult::Consumed, |i| {
                        EventResult::Emit(run(self.items[hits[i]].value().clone()))
                    });
                }
                match linear_nav::nav_key_target(
                    *key,
                    Axis::Vertical,
                    hits.len(),
                    current,
                    usize::from(rows.height),
                    |i| self.items[hits[i]].is_disabled(),
                ) {
                    Some(NavOutcome::Move(i)) => {
                        EventResult::Emit(move_to(self.items[hits[i]].value().clone()))
                    }
                    _ => EventResult::Consumed,
                }
            }
            Event::Key(key)
                if key.modifiers.ctrl
                    && !key.modifiers.alt
                    && matches!(key.code, KeyCode::Char('x' | 'X' | 'c' | 'C')) =>
            {
                clipboard(
                    query,
                    matches!(key.code, KeyCode::Char('x' | 'X')),
                    &**change,
                    ctx,
                )
            }
            Event::Copy | Event::Cut => {
                clipboard(query, matches!(event, Event::Cut), &**change, ctx)
            }
            Event::Key(key) => edit(*key, query, &**change),
            Event::Paste(text) => {
                let paste = InputState::new(text.as_str());
                if paste.value().is_empty() {
                    return EventResult::Ignored;
                }
                let mut editor = query.editor().clone();
                editor.insert_str(paste.value());
                EventResult::Emit(change(InputState::from_editor(editor)))
            }
            _ => EventResult::Ignored,
        }
    }
}

fn clipboard<M>(
    query: &InputState,
    cut: bool,
    change: &dyn Fn(InputState) -> M,
    ctx: &mut EventCtx<'_>,
) -> EventResult<M> {
    if query.editor().selection_range().is_none_or(|(a, b)| a == b) {
        return EventResult::Ignored;
    }
    let mut editor = query.editor().clone();
    if cut {
        editor.cut();
    } else {
        let mut copy = editor.clone();
        copy.copy();
        editor.set_yank_text(copy.yank_text());
    }
    ctx.set_clipboard(editor.yank_text());
    EventResult::Emit(change(InputState::from_editor(editor)))
}

// Printable letters (including j/k and spaces) always edit the query.
fn is_result_key(key: KeyEvent) -> bool {
    (!key.modifiers.any()
        && matches!(
            key.code,
            KeyCode::Enter | KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
        ))
        || (key.modifiers.ctrl
            && !key.modifiers.alt
            && !key.modifiers.shift
            && matches!(key.code, KeyCode::Char('n' | 'p')))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Driver, key, mouse};

    #[derive(Debug, Default)]
    struct State {
        query: InputState,
        focus: Option<u8>,
    }
    #[derive(Debug, Clone)]
    enum Msg {
        Query(InputState),
        Focus(u8),
        Run(u8),
        Close,
    }
    fn palette() -> CommandPalette<u8, State, Msg> {
        CommandPalette::new([
            ListItem::new(1, "New client"),
            ListItem::new(2, "Invoice history").disabled(true),
            ListItem::new(3, "New invoice"),
            ListItem::new(4, "Invoice report"),
            ListItem::new(5, "Jobs"),
        ])
        .query(|s: &State| &s.query, Msg::Query)
        .item_focus(|s| s.focus, Msg::Focus)
        .on_select(Msg::Run)
        .on_dismiss(|| Msg::Close)
    }
    fn draw(c: &mut DeclareCtx<'_, State, Msg>) {
        c.component("p", palette(), c.area());
    }
    #[test]
    fn typing_navigation_and_commit_use_live_results_before_redraw() {
        let mut d = Driver::new(25, 8);
        let mut s = State::default();
        d.render(&s, draw);
        for ch in "inv".chars() {
            let EventResult::Emit(Msg::Query(query)) = d.event(key(KeyCode::Char(ch)), &s) else {
                panic!("query");
            };
            s.query = query;
        }
        assert_eq!(s.query.value(), "inv");
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(4))
        ));
        let EventResult::Emit(Msg::Focus(id)) = d.event(key(KeyCode::Down), &s) else {
            panic!("focus");
        };
        s.focus = Some(id);
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(3))
        ));
    }
    #[test]
    fn letters_are_query_text_and_no_results_never_execute_a_stale_key() {
        let mut d = Driver::new(23, 7);
        let mut s = State {
            query: InputState::new("z"),
            focus: Some(1),
        };
        d.render(&s, draw);
        assert!(d.row(3).contains("No matching"));
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Consumed
        ));
        let EventResult::Emit(Msg::Query(q)) = d.event(key(KeyCode::Char('j')), &s) else {
            panic!("j should type");
        };
        assert_eq!(q.value(), "zj");
        s.query = InputState::new("jb");
        s.focus = None;
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(5))
        ));
        assert!(matches!(
            d.event(key(KeyCode::Esc), &s),
            EventResult::Emit(Msg::Close)
        ));
    }
    #[test]
    fn stale_or_disabled_cursor_cannot_redirect_enter_to_a_different_command() {
        let mut d = Driver::new(25, 9);
        for id in [2, 99] {
            let s = State {
                query: InputState::new("invoice"),
                focus: Some(id),
            };
            d.render(&s, draw);
            assert!(matches!(
                d.event(key(KeyCode::Enter), &s),
                EventResult::Consumed
            ));
            assert!(matches!(
                d.event(key(KeyCode::Down), &s),
                EventResult::Emit(Msg::Focus(4))
            ));
        }
    }

    #[test]
    fn narrow_prompt_does_not_spill_or_lose_the_end_of_a_long_unicode_edit() {
        let mut d = Driver::new(12, 6);
        let s = State {
            query: InputState::new("台北 office"),
            focus: None,
        };
        d.render(&s, draw);
        assert!(d.row(1).contains("ice"));
        let EventResult::Emit(Msg::Query(query)) = d.event(key(KeyCode::Backspace), &s) else {
            panic!("edit");
        };
        assert_eq!(query.value(), "台北 offic");
        assert_eq!(d.cell(11, 1).symbol(), "│");
    }

    #[test]
    fn a_query_edit_invalidates_pointer_targets_before_redraw() {
        let mut d = Driver::new(25, 9);
        let mut s = State::default();
        d.render(&s, draw);
        d.event(mouse(MouseKind::Down(MouseButton::Left), 4, 3), &s);
        s.query = InputState::new("jobs");
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 4, 3), &s),
            EventResult::Emit(Msg::Run(_))
        ));
        assert!(!matches!(
            d.event(mouse(MouseKind::Moved, 4, 3), &s),
            EventResult::Emit(Msg::Focus(_))
        ));
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(5))
        ));
    }

    #[test]
    fn a_prompt_without_space_for_results_cannot_run_a_command() {
        let mut d = Driver::new(22, 4);
        let s = State::default();
        d.render(&s, draw);
        assert!(!matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(_))
        ));
    }

    #[test]
    fn a_reordered_result_does_not_inherit_the_press() {
        let mut d = Driver::new(24, 9);
        let mut s = State::default();
        d.render(&s, draw);
        let down = mouse(MouseKind::Down(MouseButton::Left), 4, 3);
        let up = mouse(MouseKind::Up(MouseButton::Left), 4, 3);
        d.event(down.clone(), &s);
        s.query = InputState::new("jobs");
        d.render(&s, draw);
        assert!(!matches!(
            d.event(up.clone(), &s),
            EventResult::Emit(Msg::Run(_))
        ));
        d.event(down, &s);
        assert!(matches!(d.event(up, &s), EventResult::Emit(Msg::Run(5))));
    }
    #[test]
    fn paste_stays_one_line_and_disabled_search_ignores_typing() {
        let mut d = Driver::new(23, 7);
        let s = State::default();
        d.render(&s, draw);
        let EventResult::Emit(Msg::Query(q)) = d.event(Event::Paste("New\r\ninvoice".into()), &s)
        else {
            panic!("paste");
        };
        assert_eq!(q.value(), "New invoice");
        d.render(&s, |c| c.component("p", palette().disabled(true), c.area()));
        assert!(matches!(
            d.event(key(KeyCode::Char('x')), &s),
            EventResult::Ignored
        ));
    }
    #[test]
    fn matching_is_case_insensitive_and_ranking_stable() {
        let items = [
            "Print file",
            "File",
            "Find latest entry",
            "File settings",
            "覆核帳戶",
        ]
        .map(|s| ListItem::new(s, s));
        assert_eq!(matches(&items, "FiLE"), [1, 3, 0, 2]);
        assert_eq!(matches(&items, "核戶"), [4]);
    }
    #[test]
    fn a_small_offset_widget_does_not_clear_adjacent_cells() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 14, 9));
        let query = InputState::new("x");
        let items = [ListItem::new(1, "Export")];
        for size in 0..=7 {
            CommandPaletteWidget::new(&items, &query).render(Rect::new(3, 1, size, size), &mut buf);
        }
        assert_eq!(buf[(3, 4)].symbol(), "│");
        assert_eq!(buf[(4, 4)].symbol(), ">");
        assert_eq!(buf[(10, 4)], ratatui::buffer::Cell::default());
    }
}
