//! A searchable list of commands: a prompt over ranked results, inline or as
//! a modal.
//!
//! ```text
//! ╭──────────────────────╮
//! │> inv                 │
//! │──────────────────────│
//! │ Invoices             │
//! │  New invoice  Ctrl+N │
//! │  Export invoices     │
//! ╰──────────────────────╯
//! ```
//!
//! The query and the highlighted command are app-owned: the palette reads an
//! [`InputState`] and a command key from app state and emits a message for
//! each edit or move. Enter or a click emits the chosen command; the app runs
//! it and closes the palette. Text editing is shared with
//! [`Input`](crate::Input) through the same editor; what lives in this module
//! is ranking, headings, the result rows, and modal dismissal.

use std::{borrow::Cow, fmt, sync::Arc};

use crate::{
    BorderStyle, InputState, ListItem, Theme,
    color::{
        FIELD_FOCUS_STEP, FIELD_HOVER_STEP, ROW_FOCUS_STEP, away_from, blendable, disabled_well,
        step,
    },
    linear_nav::{self, Axis, NavOutcome},
    list_core::{PressedItem, RowViewport, WheelHold},
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, KeyEvent, MouseButton,
        MouseEvent, MouseKind, PaintCtx, PointerShape, ScopeOptions,
    },
    text_edit::{self, Editor, WrapMode},
    text_width::display_width_u16,
    theme::resolve_style,
};
use ratatui::{
    buffer::Buffer,
    layout::{Constraint::Length, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Widget},
};

const PLACEHOLDER: &str = "Search commands";
const EMPTY: &str = "No matching commands";

/// A command, or a heading over the commands after it.
#[derive(Debug, Clone)]
pub struct CommandPaletteItem<T> {
    value: Option<Arc<T>>,
    label: String,
    hint: String,
    keywords: Vec<String>,
    disabled: bool,
}

impl<T> CommandPaletteItem<T> {
    /// Use a unique value for each command.
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value: Some(Arc::new(value)),
            label: label.into(),
            hint: String::new(),
            keywords: Vec::new(),
            disabled: false,
        }
    }
    /// A noninteractive group label over the commands after it, up to the
    /// next heading. It shows only while one of those commands does.
    #[must_use]
    pub fn heading(label: impl Into<String>) -> Self {
        Self {
            value: None,
            label: label.into(),
            hint: String::new(),
            keywords: Vec::new(),
            disabled: true,
        }
    }
    /// Right-aligned shortcut text. The application handles the shortcut.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
    /// Words the search also matches but the row does not show, ranked after
    /// label matches: `"dark"` can find **Toggle theme**.
    #[must_use]
    pub fn keywords(mut self, words: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keywords = words.into_iter().map(Into::into).collect();
        self
    }
    /// Show the command but never highlight or run it.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    fn runnable(&self) -> Option<&T> {
        self.value.as_deref().filter(|_| !self.disabled)
    }
}

/// Every color a command palette paints.
///
/// The panel fill responds to the palette's state: `disabled_*` wins over
/// `hovered_background`, which wins over `focused_background`, which wins over
/// `background` at rest. A modal palette does not take the hover fill. The
/// highlighted command fills with `focused_row_background`; a disabled
/// command keeps the disabled colors.
///
/// [`from_theme`](Self::from_theme) derives all of this from a [`Theme`] with
/// the same rungs as [`List`](crate::List) and the editing colors of
/// [`Input`](crate::Input).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandPaletteStyle {
    /// Prompt text.
    pub foreground: Color,
    /// Secondary text and placeholder.
    pub muted_foreground: Color,
    /// Resting well.
    pub background: Color,
    /// Focused well.
    pub focused_background: Color,
    /// Hovered well.
    pub hovered_background: Color,
    /// Highlighted command text, its hint included.
    pub focused_row_foreground: Color,
    /// Highlighted command fill.
    pub focused_row_background: Color,
    /// Panel border.
    pub border: Color,
    /// Text under the prompt caret.
    pub cursor_foreground: Color,
    /// Prompt caret fill.
    pub cursor_background: Color,
    /// Text inside a selection.
    pub selection_foreground: Color,
    /// Selection fill.
    pub selection_background: Color,
    /// Unavailable commands.
    pub disabled_foreground: Color,
    /// Unavailable command fill.
    pub disabled_background: Color,
    /// Which line-drawing characters the border and the line under the prompt
    /// use. See [`BorderStyle`].
    pub border_style: BorderStyle,
}
impl CommandPaletteStyle {
    /// Plain ANSI colors for a widget without a theme.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            foreground: Color::Reset,
            // Resting commands use this too, so it is not the disabled gray.
            muted_foreground: Color::Reset,
            background: Color::Reset,
            focused_background: Color::Reset,
            hovered_background: Color::Reset,
            focused_row_foreground: Color::Black,
            focused_row_background: Color::Cyan,
            border: Color::DarkGray,
            cursor_foreground: Color::Black,
            cursor_background: Color::Gray,
            selection_foreground: Color::Black,
            selection_background: Color::Cyan,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
            border_style: BorderStyle::Rounded,
        }
    }
    /// Resolve panel and highlight from the host theme.
    #[must_use]
    pub fn from_theme(t: &Theme) -> Self {
        let away = away_from(t.background);
        let (disabled_foreground, disabled_background) = disabled_well(
            t.muted_foreground,
            t.field,
            blendable(t.surface, t.background),
        );
        let focused_background = step(t.field, away, FIELD_FOCUS_STEP);
        let hovered_background = step(t.field, away, FIELD_HOVER_STEP);
        Self {
            foreground: t.foreground,
            muted_foreground: t.muted_foreground,
            background: t.field,
            focused_background,
            hovered_background,
            focused_row_foreground: t.foreground,
            focused_row_background: step(t.field, away, ROW_FOCUS_STEP),
            border: t.border,
            cursor_foreground: t.background,
            cursor_background: t.cursor,
            selection_foreground: t.primary_foreground,
            selection_background: t.primary,
            disabled_foreground,
            disabled_background,
            border_style: BorderStyle::Rounded,
        }
    }
    fn resolve_panel(self, focused: bool, hovered: bool, disabled: bool) -> Style {
        if disabled {
            return Style::default()
                .fg(self.disabled_foreground)
                .bg(self.disabled_background);
        }
        let bg = if hovered {
            self.hovered_background
        } else if focused {
            self.focused_background
        } else {
            self.background
        };
        Style::default().fg(self.foreground).bg(bg)
    }
}

// Prefer prefixes, then contiguous matches, then compact subsequences.
// Reuse one lowercase buffer for ASCII. `query` is already lowercase.
fn score(text: &str, query: &str, ascii: &mut String) -> Option<(u8, usize)> {
    let text = if text.is_ascii() {
        ascii.clear();
        ascii.push_str(text);
        ascii.make_ascii_lowercase();
        Cow::Borrowed(ascii.as_str())
    } else {
        Cow::Owned(text.to_lowercase())
    };
    if let Some(start) = text.find(query) {
        return Some((u8::from(start != 0), text[..start].chars().count()));
    }
    let mut chars = text.chars().enumerate();
    let mut first = None;
    let mut last = 0;
    for needle in query.chars() {
        let (i, _) = chars.find(|(_, ch)| *ch == needle)?;
        first.get_or_insert(i);
        last = i;
    }
    Some((2, last - first.unwrap_or(0)))
}

// Rows to show, as indices into the declaration: matching commands ranked by
// label, then keywords, ties in declaration order. Each group follows its
// heading, and groups come in the order of their best match. Without
// filtering every command shows in declaration order.
fn matches<T>(items: &[CommandPaletteItem<T>], query: &str, filter: bool) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut ascii = String::new();
    let mut hits = Vec::new();
    let mut heading = None;
    for (index, item) in items.iter().enumerate() {
        if item.value.is_none() {
            heading = Some(index);
            continue;
        }
        let rank = if !filter || query.is_empty() {
            Some((0, 0))
        } else {
            score(&item.label, &query, &mut ascii).or_else(|| {
                let words = item.keywords.iter();
                let best = words.filter_map(|w| score(w, &query, &mut ascii)).min();
                best.map(|(tier, at)| (tier + 3, at))
            })
        };
        if let Some(rank) = rank {
            hits.push((rank, index, heading));
        }
    }
    hits.sort_unstable();
    let mut groups: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
    for (_, index, heading) in hits {
        match groups.iter_mut().find(|(h, _)| *h == heading) {
            Some((_, rows)) => rows.push(index),
            None => groups.push((heading, vec![index])),
        }
    }
    groups
        .into_iter()
        .flat_map(|(heading, rows)| heading.into_iter().chain(rows))
        .collect()
}

// Only visible rows need spans. Keep original graphemes intact even when
// lowercasing expands a character, and prefer the same substring as ranking.
fn result_line<'a>(label: &'a str, query: &str) -> Line<'a> {
    let mut spans = vec![Span::raw("  ")];
    if query.is_empty() {
        spans.push(Span::raw(label));
        return Line::from(spans);
    }
    let lower = label.to_lowercase();
    let start = lower.find(query).unwrap_or(0);
    let mut needles = query.chars().peekable();
    let mut folded = lower.char_indices();
    let text = Span::raw(label);
    let mut offset = 0;
    for grapheme in text.styled_graphemes(Style::default()) {
        // Ratatui omits newlines. Account for skipped bytes before slicing.
        let Some(skip) = label[offset..].find(grapheme.symbol) else {
            break;
        };
        for _ in label[offset..offset + skip].chars() {
            folded.next();
        }
        offset += skip;
        let end = offset + grapheme.symbol.len();
        let mut matched = false;
        for (bytes, ch) in folded
            .by_ref()
            .take(grapheme.symbol.chars().flat_map(char::to_lowercase).count())
        {
            if bytes >= start && needles.next_if_eq(&ch).is_some() {
                matched = true;
            }
        }
        let style = if matched {
            Style::default().add_modifier(Modifier::UNDERLINED)
        } else {
            Style::default()
        };
        spans.push(Span::styled(&label[offset..end], style));
        offset = end;
    }
    Line::from(spans)
}

// The bound command while it is an enabled match, otherwise the first
// enabled match: Enter runs what the highlight shows.
fn cursor<T: PartialEq>(
    items: &[CommandPaletteItem<T>],
    hits: &[usize],
    focused: Option<&T>,
) -> Option<usize> {
    focused
        .and_then(|key| hits.iter().position(|&i| items[i].runnable() == Some(key)))
        .or_else(|| hits.iter().position(|&i| items[i].runnable().is_some()))
}

// Paint the hint right-aligned and answer the cells left for the label. As in
// Menu, the label keeps its room and a hint that no longer fits is hidden.
fn paint_hint<T>(item: &CommandPaletteItem<T>, row: Rect, style: Style, buf: &mut Buffer) -> Rect {
    let reserve = display_width_u16(&item.hint).saturating_add(2);
    let label = display_width_u16(&item.label).saturating_add(2);
    if item.hint.is_empty() || label.saturating_add(reserve) > row.width {
        return row;
    }
    let right = Rect {
        width: row.width - 1,
        ..row
    };
    Line::styled(item.hint.as_str(), style)
        .right_aligned()
        .render(right, buf);
    Rect {
        width: row.width - reserve,
        ..row
    }
}

// The offset that also shows the heading directly above the cursor, so the
// first command of a group is not shown with its heading scrolled off. Rows
// that hold only the cursor keep `offset`.
fn heading_offset<T>(
    items: &[CommandPaletteItem<T>],
    hits: &[usize],
    cursor: Option<usize>,
    offset: usize,
    height: usize,
) -> usize {
    match cursor {
        Some(c) if c > 0 && c == offset && height > 1 && items[hits[c - 1]].value.is_none() => {
            c - 1
        }
        _ => offset,
    }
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

/// A command palette that only draws, with no focus, events, or app state.
///
/// **Usable in any ratatui app.** Nothing here depends on
/// [`Ratcn`](crate::runtime::Ratcn) or the component layer: render it directly
/// and keep driving the query and highlight however you already do.
///
/// It paints a single-line prompt and the ranked results below it. Unless the
/// focused key is an enabled match, the first enabled match is highlighted,
/// just as Enter would choose it. Without [`first_item`](Self::first_item)
/// the results scroll just far enough to show the highlight.
#[derive(Debug)]
#[must_use]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent paint states and the filter switch; none combine into an enum"
)]
pub struct CommandPaletteWidget<'a, T> {
    items: &'a [CommandPaletteItem<T>],
    query: &'a InputState,
    hits: Option<Arc<[usize]>>,
    filter: bool,
    focused_item: Option<&'a T>,
    focused: bool,
    hovered: bool,
    placeholder: &'a str,
    empty_message: &'a str,
    disabled: bool,
    first_item: Option<usize>,
    style: CommandPaletteStyle,
}
impl<'a, T> CommandPaletteWidget<'a, T> {
    /// Search command labels and keywords, breaking ties by declaration order.
    pub const fn new(items: &'a [CommandPaletteItem<T>], query: &'a InputState) -> Self {
        Self {
            items,
            query,
            hits: None,
            filter: true,
            focused_item: None,
            focused: false,
            hovered: false,
            placeholder: PLACEHOLDER,
            empty_message: EMPTY,
            disabled: false,
            first_item: None,
            style: CommandPaletteStyle::fallback(),
        }
    }
    /// Rank and hide commands by the query, as by default. Turn it off to
    /// show `items` exactly as given, such as results your app searched.
    pub const fn filter(mut self, filter: bool) -> Self {
        self.filter = filter;
        self
    }
    /// Set the index of the first visible result row, headings included.
    /// Without it the view scrolls just far enough to show the highlight.
    pub const fn first_item(mut self, first: usize) -> Self {
        self.first_item = Some(first);
        self
    }
    // The component's matches for the declared query, so paint need not
    // rank the commands again.
    fn hits(mut self, hits: Arc<[usize]>) -> Self {
        self.hits = Some(hits);
        self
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
    /// Show hover on the panel.
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }
    /// Text shown when the query is empty.
    pub const fn placeholder(mut self, text: &'a str) -> Self {
        self.placeholder = text;
        self
    }
    /// Text shown when no commands match.
    pub const fn empty_message(mut self, text: &'a str) -> Self {
        self.empty_message = text;
        self
    }
    /// Take colors from a theme.
    pub fn themed(self, theme: &Theme) -> Self {
        self.style(CommandPaletteStyle::from_theme(theme))
    }
    /// Supply exact colors.
    pub const fn style(mut self, style: CommandPaletteStyle) -> Self {
        self.style = style;
        self
    }
}

impl<T: PartialEq> Widget for CommandPaletteWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.paint(area, buf);
    }
}
impl<T: PartialEq> CommandPaletteWidget<'_, T> {
    fn paint(self, area: Rect, buf: &mut Buffer) -> Option<Editor<'static>> {
        let (field, rows) = parts(area);
        let style = self.style;
        Clear.render(area, buf);
        let panel = style.resolve_panel(self.focused, self.hovered, self.disabled);
        let muted = if self.disabled {
            panel
        } else {
            panel.fg(style.muted_foreground)
        };
        let caret = Style::default()
            .fg(style.cursor_foreground)
            .bg(style.cursor_background);
        let selection = Style::default()
            .fg(style.selection_foreground)
            .bg(style.selection_background);
        let set = style.border_style.to_border_set();
        Block::bordered()
            .border_set(set)
            .style(panel)
            .border_style(panel.fg(style.border))
            .render(area, buf);
        if field.is_empty() {
            return None;
        }
        buf.set_string(field.x - 2, field.y, "> ", muted);
        let mut editor = self.query.editor().clone();
        editor.set_wrap_mode(WrapMode::None);
        editor.clear_mask_char();
        editor.set_style(panel);
        editor.set_cursor_line_style(Style::default());
        editor.set_selection_style(if self.disabled { panel } else { selection });
        let editing = self.focused && !self.disabled;
        editor.set_cursor_style(if editing { caret } else { Style::default() });
        (&editor).render(field, buf);
        if self.query.value().is_empty() && !self.placeholder.is_empty() {
            Span::styled(self.placeholder, muted).render(field, buf);
            if editing {
                buf.set_style(Rect::new(field.x, field.y, 1, 1), caret);
            }
        }
        if rows.is_empty() {
            return Some(editor);
        }
        for x in rows.x..rows.right() {
            buf.set_string(x, rows.y - 1, set.horizontal_top, muted);
        }
        let hits = self
            .hits
            .unwrap_or_else(|| matches(self.items, self.query.value(), self.filter).into());
        if hits.is_empty() {
            Line::styled(format!(" {}", self.empty_message), muted).render(rows, buf);
            return Some(editor);
        }
        let current = cursor(self.items, &hits, self.focused_item);
        let start = self.first_item.unwrap_or_else(|| {
            let height = usize::from(rows.height);
            let offset = linear_nav::cursor_visible_offset(hits.len(), height, 0, current);
            heading_offset(self.items, &hits, current, offset, height)
        });
        let query = self.query.value().trim().to_lowercase();
        let mut ascii = String::new();
        for (row, (i, index)) in rows.rows().zip(hits.iter().enumerate().skip(start)) {
            let item = &self.items[*index];
            if item.value.is_none() {
                let heading = muted.add_modifier(Modifier::BOLD);
                Line::styled(format!(" {}", item.label), heading).render(row, buf);
                continue;
            }
            let selected = current == Some(i) && !self.disabled && (self.focused || self.hovered);
            let color = if self.disabled || item.disabled {
                style.resolve_panel(false, false, true)
            } else if selected {
                panel
                    .fg(style.focused_row_foreground)
                    .bg(style.focused_row_background)
            } else {
                muted
            };
            buf.set_style(row, color);
            let hint = if self.disabled || item.disabled || selected {
                color
            } else {
                Style::default().fg(style.muted_foreground)
            };
            let label = paint_hint(item, row, hint, buf);
            // Underline only what the label shows: a keyword match or an
            // app's own results may not match the label at all.
            let shown = self.filter && score(&item.label, &query, &mut ascii).is_some();
            result_line(&item.label, if shown { &query } else { "" }).render(label, buf);
        }
        Some(editor)
    }
}

type QueryBinding<S, M> = (Box<dyn Fn(&S) -> &InputState>, Box<dyn Fn(InputState) -> M>);
type FocusBinding<T, S, M> = (Box<dyn Fn(&S) -> Option<T>>, Box<dyn Fn(T) -> M>);
type StyleFn = Box<dyn Fn(&Theme) -> CommandPaletteStyle>;

/// An inline or modal command search. Bind the query, item focus and action.
/// While the focused command is not an enabled match, or the query text has
/// changed since it was chosen, the first enabled match is highlighted and
/// Enter runs it. An empty result set remains editable.
/// The host opens and closes the palette.
///
/// ```
/// use ratcn::{CommandPalette, CommandPaletteItem, InputState};
/// # struct State { query: InputState, cursor: Option<u8> }
/// # enum Msg { Query(InputState), Focus(u8), Run(u8) }
/// let palette = CommandPalette::new([
///     CommandPaletteItem::heading("Invoices"),
///     CommandPaletteItem::new(1, "New invoice").hint("Ctrl+N"),
///     CommandPaletteItem::new(2, "Export invoices").keywords(["csv"]),
/// ])
///     .query(|s: &State| &s.query, Msg::Query)
///     .item_focus(|s| s.cursor, Msg::Focus)
///     .on_select(Msg::Run);
/// ```
pub struct CommandPalette<T, S, M> {
    items: Arc<[CommandPaletteItem<T>]>,
    query: Option<QueryBinding<S, M>>,
    focus: Option<FocusBinding<T, S, M>>,
    select: Option<Box<dyn Fn(T) -> M>>,
    dismiss: Option<Box<dyn Fn() -> M>>,
    dismiss_on_backdrop: bool,
    outer_width: u16,
    outer_height: u16,
    placeholder: Cow<'static, str>,
    empty_message: Cow<'static, str>,
    style: Option<StyleFn>,
    disabled: bool,
    filter: bool,
    // Mapping for the last declared result list. Fast keyboard edits instead
    // resolve matches from the live query, even before a second declaration.
    // The wheel holds the highlighted command by key, even when an app
    // replaces the results with a different set of the same length.
    visible: Vec<ListItem<Option<Arc<T>>>>,
    declared_query: String,
    // The bound command as declared, or `None` once the query outdates it.
    declared_focus: Option<T>,
    hits: Arc<[usize]>,
    // As in Input, a rendered editor knows its horizontal scroll offset.
    painted: Option<(u64, Editor<'static>)>,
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
    pub fn new(items: impl IntoIterator<Item = CommandPaletteItem<T>>) -> Self {
        Self::from_shared(items.into_iter().collect())
    }
    /// Reuse a command list across frames.
    #[must_use]
    pub fn from_shared(items: Arc<[CommandPaletteItem<T>]>) -> Self {
        Self {
            items,
            query: None,
            focus: None,
            select: None,
            dismiss: None,
            dismiss_on_backdrop: false,
            outer_width: u16::MAX,
            outer_height: u16::MAX,
            placeholder: Cow::Borrowed(PLACEHOLDER),
            empty_message: Cow::Borrowed(EMPTY),
            style: None,
            disabled: false,
            filter: true,
            visible: Vec::new(),
            declared_query: String::new(),
            declared_focus: None,
            hits: Arc::default(),
            painted: None,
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
    ///
    /// The command keeps the highlight while it matches and the query text is
    /// the one it was chosen under. Editing the text returns the highlight to
    /// the best match, so the app need not clear the key.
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
    /// Also dismiss when a primary click begins and ends outside the panel
    /// within the allocated area. Use with `outer_width` and `outer_height`.
    #[must_use]
    pub const fn dismiss_on_backdrop(mut self) -> Self {
        self.dismiss_on_backdrop = true;
        self
    }
    /// Center the panel within its allocation and limit its width.
    #[must_use]
    pub const fn outer_width(mut self, width: u16) -> Self {
        self.outer_width = width;
        self
    }
    /// Center the panel within its allocation and limit its height.
    #[must_use]
    pub const fn outer_height(mut self, height: u16) -> Self {
        self.outer_height = height;
        self
    }
    /// Replace the empty prompt text.
    #[must_use]
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = Cow::Owned(text.into());
        self
    }
    /// Replace the no-results message.
    #[must_use]
    pub fn empty_message(mut self, text: impl Into<String>) -> Self {
        self.empty_message = Cow::Owned(text.into());
        self
    }
    fn panel(&self, area: Rect) -> Rect {
        area.centered(
            Length(self.outer_width.min(area.width)),
            Length(self.outer_height.min(area.height)),
        )
    }
    /// Rank and hide commands by the query, as by default. Turn it off to
    /// show the items exactly as given, such as results your app searched
    /// or ranked itself from the bound query.
    #[must_use]
    pub const fn filter(mut self, filter: bool) -> Self {
        self.filter = filter;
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
    // Like Dialog's box, a modal panel keeps its fill under the pointer.
    fn modal(&self) -> bool {
        self.dismiss_on_backdrop && self.dismiss.is_some()
    }
    fn active(&self) -> bool {
        !self.disabled && self.query.is_some() && self.focus.is_some() && self.select.is_some()
    }
    fn item_at(&self, area: Rect, p: Position) -> Option<&CommandPaletteItem<T>> {
        let i = self.viewport.row_at(area, self.visible.len(), p.x, p.y)?;
        Some(&self.items[self.hits[i]])
    }
    /// The painted editor while the app still holds the state it painted,
    /// since only it knows how far the prompt is scrolled.
    fn editor<'a>(&'a self, query: &'a InputState) -> &'a Editor<'static> {
        match &self.painted {
            Some((version, editor)) if *version == query.version() => editor,
            _ => query.editor(),
        }
    }
}

#[derive(Default)]
struct BackdropPress(bool);

// The bound command and the query text it was chosen under. Hover and arrows
// bind a command the user may not have meant to keep, so an edit outdates it:
// otherwise Enter would run it over the best match.
#[derive(Clone)]
struct Choice<T> {
    key: Option<T>,
    query: String,
}
impl<T> Default for Choice<T> {
    fn default() -> Self {
        Self {
            key: None,
            query: String::new(),
        }
    }
}
impl<T: PartialEq> Choice<T> {
    // `key` while it still holds for `query`. A key other than the recorded
    // one was set by the app since, so it holds.
    fn live(&self, key: Option<T>, query: &str) -> Option<T> {
        if self.key != key || self.query == query {
            key
        } else {
            None
        }
    }
}

fn lift<M>(edited: EventResult<InputState>, change: &dyn Fn(InputState) -> M) -> EventResult<M> {
    match edited {
        EventResult::Emit(next) => EventResult::Emit(change(next)),
        EventResult::Consumed => EventResult::Consumed,
        EventResult::Ignored => EventResult::Ignored,
    }
}

impl<T: PartialEq + 'static, S, M> CommandPalette<T, S, M> {
    fn scroll_view(
        &mut self,
        dir: crate::runtime::ScrollDirection,
        focus: Option<&T>,
        rows: Rect,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        let current = cursor(&self.items, &self.hits, focus);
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

impl<T: Clone + PartialEq + 'static, S, M> CommandPalette<T, S, M> {
    /// The command Enter runs or a navigation key moves to.
    fn result_key(
        &self,
        key: KeyEvent,
        query: &InputState,
        focus: Option<&T>,
        rows: Rect,
    ) -> Option<T> {
        if rows.is_empty() {
            return None;
        }
        let fresh;
        let hits = if query.value() == self.declared_query {
            self.hits.as_ref()
        } else {
            fresh = matches(&self.items, query.value(), self.filter);
            &fresh
        };
        let current = cursor(&self.items, hits, focus);
        let value = |i: usize| self.items[hits[i]].runnable().cloned();
        if key.code == KeyCode::Enter {
            return current.and_then(value);
        }
        match linear_nav::nav_key_target(
            key,
            Axis::Vertical,
            hits.len(),
            current,
            usize::from(rows.height),
            |i| self.items[hits[i]].runnable().is_none(),
        ) {
            Some(NavOutcome::Move(i)) => value(i),
            _ => None,
        }
    }

    fn backdrop(
        &self,
        mouse: &MouseEvent,
        ctx: &mut EventCtx<'_>,
        area: Rect,
    ) -> Option<EventResult<M>> {
        let close = self.dismiss.as_ref().filter(|_| self.dismiss_on_backdrop)?;
        let outside = !area.contains(Position::new(mouse.column, mouse.row));
        match mouse.kind {
            MouseKind::Down(MouseButton::Left) => ctx.transient::<BackdropPress>().0 = outside,
            MouseKind::Click(MouseButton::Left)
                if std::mem::take(&mut ctx.transient::<BackdropPress>().0) && outside =>
            {
                return Some(EventResult::Emit(close()));
            }
            _ => {}
        }
        (outside && !ctx.pointer_captured()).then_some(EventResult::Consumed)
    }
}

impl<T: Clone + PartialEq + 'static, S, M> Component<S, M> for CommandPalette<T, S, M> {
    fn scope_options(&self, _: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(self.active())
    }
    fn interaction_area(&self, area: Rect, _: &S) -> Rect {
        // A modal must still receive Escape after a resize. Guard invisible
        // edits and actions separately rather than dropping the focus target.
        if self.modal() { area } else { self.panel(area) }
    }
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        #[cfg(debug_assertions)]
        crate::list_core::assert_unique_values(
            self.items.iter().filter_map(|item| item.value.as_ref()),
            "CommandPalette",
        );
        let state = ctx.state();
        let query = self.query.as_ref().map(|(read, _)| read(state));
        self.declared_query = query.map_or("", InputState::value).to_owned();
        self.hits = matches(&self.items, &self.declared_query, self.filter).into();
        let key = self.focus.as_ref().and_then(|(read, _)| read(state));
        let choice = ctx.transient::<Choice<T>>();
        if choice.key != key {
            *choice = Choice {
                key: key.clone(),
                query: self.declared_query.clone(),
            };
        }
        self.declared_focus = choice.live(key, &self.declared_query);
        let current = cursor(&self.items, &self.hits, self.declared_focus.as_ref());
        self.visible = self
            .hits
            .iter()
            .map(|&i| ListItem::new(self.items[i].value.clone(), ""))
            .collect();
        let rows = parts(self.panel(ctx.area())).1;
        WheelHold::settle_in(ctx, &self.visible, current, None, &mut self.viewport, rows);
        let painted = self.viewport.painted_offset();
        let offset = heading_offset(
            &self.items,
            &self.hits,
            current,
            painted,
            rows.height.into(),
        );
        if offset != painted {
            ctx.transient::<WheelHold<Option<Arc<T>>>>()
                .reveal(offset, &mut self.viewport);
        }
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
        let area = self.panel(ctx.area());
        let (field, rows) = parts(area);
        let hover = ctx.hover_position().filter(|p| area.contains(*p));
        let widget = CommandPaletteWidget::new(&self.items, query)
            .hits(Arc::clone(&self.hits))
            .first_item(self.viewport.painted_offset())
            .filter(self.filter)
            .focused_item(self.declared_focus.as_ref())
            .focused(ctx.focused())
            .hovered(self.active() && !self.modal() && hover.is_some())
            .placeholder(&self.placeholder)
            .empty_message(&self.empty_message)
            .disabled(self.disabled)
            .style(resolve_style(
                self.style.as_deref(),
                ctx.theme,
                CommandPaletteStyle::from_theme,
            ));
        if self.disabled {
            ctx.set_pointer_shape(PointerShape::NotAllowed);
        } else if self.active() && !field.is_empty() {
            if ctx.pointer_captured() || hover.is_some_and(|p| field.contains(p)) {
                ctx.set_pointer_shape(PointerShape::Text);
            } else if hover
                .and_then(|p| self.item_at(rows, p))
                .is_some_and(|i| i.runnable().is_some())
            {
                ctx.set_pointer_shape(PointerShape::Pointer);
            }
        }
        self.painted = ctx
            .with_buffer(area, |area, buf| widget.paint(area, buf))
            .map(|editor| (query.version(), editor));
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        // A press outside a live result cannot become a command click if
        // the panel moves or the palette becomes active before release.
        if matches!(event, Event::Mouse(mouse) if mouse.kind == MouseKind::Down(MouseButton::Left))
        {
            PressedItem::<T>::press(ctx, None);
            ctx.transient::<BackdropPress>().0 = false;
        }
        let (Some((read, change)), Some((focused, move_to)), Some(run)) =
            (&self.query, &self.focus, &self.select)
        else {
            return EventResult::Ignored;
        };
        if self.disabled {
            return EventResult::Ignored;
        }
        let query = read(state);
        let focus = ctx
            .transient::<Choice<T>>()
            .live(focused(state), query.value());
        let choose = |v: T, ctx: &mut EventCtx<'_>| {
            *ctx.transient() = Choice {
                key: Some(v.clone()),
                query: query.value().to_owned(),
            };
            EventResult::Emit(move_to(v))
        };
        let area = self.panel(ctx.area());
        let (field, rows) = parts(area);
        match event {
            Event::Key(key) if key.code == KeyCode::Esc && !key.modifiers.any() => self
                .dismiss
                .as_ref()
                .map_or(EventResult::Ignored, |close| EventResult::Emit(close())),
            Event::Mouse(mouse) => {
                if let Some(result) = self.backdrop(mouse, ctx, area) {
                    return result;
                }
                if field.is_empty() {
                    return EventResult::Consumed;
                }
                if ctx.pointer_captured() || field.contains(Position::new(mouse.column, mouse.row))
                {
                    let edited =
                        text_edit::single_line_event(self.editor(query), event, field, field, ctx);
                    return lift(edited, &**change);
                }
                // Caret and selection changes do not invalidate result geometry.
                if self.declared_query != query.value() || rows.is_empty() {
                    return EventResult::Consumed;
                }
                if let MouseKind::Scroll(dir) = mouse.kind {
                    return self.scroll_view(dir, focus.as_ref(), rows, ctx);
                }
                let hit = self.item_at(rows, Position::new(mouse.column, mouse.row));
                let value = hit.and_then(CommandPaletteItem::runnable);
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
                        Some(v) if Some(v) != focus.as_ref() => choose(v.clone(), ctx),
                        _ => EventResult::Ignored,
                    },
                    MouseKind::Click(MouseButton::Left) if PressedItem::releases_on(ctx, value) => {
                        value.map_or(EventResult::Ignored, |v| EventResult::Emit(run(v.clone())))
                    }
                    _ => EventResult::Ignored,
                }
            }
            _ if field.is_empty() => EventResult::Ignored,
            Event::Key(key) if is_result_key(*key) => {
                match self.result_key(*key, query, focus.as_ref(), rows) {
                    Some(v) if key.code == KeyCode::Enter => EventResult::Emit(run(v)),
                    Some(v) => choose(v, ctx),
                    None => EventResult::Consumed,
                }
            }
            _ => {
                let edited =
                    text_edit::single_line_event(self.editor(query), event, field, field, ctx);
                lift(edited, &**change)
            }
        }
    }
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
    use crate::test_support::{Driver, assert_border, key, mouse};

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
    // The cursor row shows by its fill, as in List and Select.
    fn highlighted<S, M>(d: &Driver<S, M>, row: u16) -> bool {
        let style = CommandPaletteStyle::from_theme(&Theme::default_dark());
        d.cell(2, row).bg == style.focused_row_background
    }
    fn palette() -> CommandPalette<u8, State, Msg> {
        CommandPalette::new([
            CommandPaletteItem::new(1, "New client"),
            CommandPaletteItem::new(2, "Invoice history").disabled(true),
            CommandPaletteItem::new(3, "New invoice"),
            CommandPaletteItem::new(4, "Invoice report"),
            CommandPaletteItem::new(5, "Jobs"),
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
        // The stale key 1 is no match for the new query, so Enter runs the
        // highlighted first match without the app clearing the key.
        s.query = InputState::new("jb");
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
    fn a_stale_or_disabled_key_highlights_and_runs_the_first_enabled_match() {
        let mut d = Driver::new(25, 9);
        for id in [2, 99] {
            let s = State {
                query: InputState::new("invoice"),
                focus: Some(id),
            };
            d.render(&s, draw);
            // What the user sees is what Enter runs: "Invoice report".
            assert!(d.row(4).starts_with("│  Invoice report") && highlighted(&d, 4));
            assert!(matches!(
                d.event(key(KeyCode::Enter), &s),
                EventResult::Emit(Msg::Run(4))
            ));
            assert!(matches!(
                d.event(key(KeyCode::Down), &s),
                EventResult::Emit(Msg::Focus(3))
            ));
        }
    }

    #[test]
    fn a_bound_key_that_still_matches_keeps_the_highlight() {
        let mut d = Driver::new(25, 9);
        let s = State {
            query: InputState::new("new"),
            focus: Some(3),
        };
        d.render(&s, draw);
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(3))
        ));
    }

    // An arrow key or a resting mouse binds a command. Typing after that asks
    // for the best match, so Enter must not run the earlier one just because
    // it matches too, whether or not a frame was drawn in between.
    #[test]
    fn editing_the_query_returns_the_highlight_to_the_best_match() {
        let choose = [key(KeyCode::Down), mouse(MouseKind::Moved, 4, 5)];
        for (event, redraw) in choose
            .into_iter()
            .flat_map(|e| [(e.clone(), false), (e, true)])
        {
            let mut d = Driver::new(25, 9);
            let mut s = State::default();
            d.render(&s, draw);
            let EventResult::Emit(Msg::Focus(id)) = d.event(event, &s) else {
                panic!("focus");
            };
            assert_eq!(id, 3);
            s.focus = Some(id);
            // Before the edit, the chosen command is what Enter runs.
            assert!(matches!(
                d.event(key(KeyCode::Enter), &s),
                EventResult::Emit(Msg::Run(3))
            ));
            for ch in "inv".chars() {
                let EventResult::Emit(Msg::Query(query)) = d.event(key(KeyCode::Char(ch)), &s)
                else {
                    panic!("query");
                };
                s.query = query;
                if redraw {
                    d.render(&s, draw);
                }
            }
            assert!(matches!(
                d.event(key(KeyCode::Enter), &s),
                EventResult::Emit(Msg::Run(4))
            ));
            d.render(&s, draw);
            assert!(d.row(4).contains("Invoice report") && highlighted(&d, 4));
            // Choosing the same command again, under the new text, holds.
            assert!(matches!(
                d.event(key(KeyCode::Down), &s),
                EventResult::Emit(Msg::Focus(3))
            ));
            assert!(matches!(
                d.event(key(KeyCode::Enter), &s),
                EventResult::Emit(Msg::Run(3))
            ));
            d.render(&s, draw);
            assert!(d.row(5).contains("New invoice") && highlighted(&d, 5));
            // Moving the caret leaves the text, and so the choice, alone.
            let EventResult::Emit(Msg::Query(query)) = d.event(key(KeyCode::Left), &s) else {
                panic!("caret");
            };
            s.query = query;
            assert!(matches!(
                d.event(key(KeyCode::Enter), &s),
                EventResult::Emit(Msg::Run(3))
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
    fn modal_can_always_dismiss_even_when_it_cannot_show_a_result() {
        let s = State::default();
        for (width, height) in [(1, 1), (4, 9), (20, 4)] {
            let mut d = Driver::new(width, height);
            d.render(&s, |c| c.modal("p", palette(), c.area()));
            for code in [KeyCode::Down, KeyCode::Enter] {
                assert!(!matches!(d.event(key(code), &s), EventResult::Emit(_)));
            }
            assert!(matches!(
                d.event(key(KeyCode::Esc), &s),
                EventResult::Emit(Msg::Close)
            ));
        }
    }

    #[test]
    fn dismiss_only_on_a_complete_backdrop_click() {
        let mut d = Driver::new(36, 12);
        let s = State::default();
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            c.modal(
                "p",
                palette()
                    .outer_width(20)
                    .outer_height(8)
                    .dismiss_on_backdrop(),
                c.area(),
            );
        };
        d.render(&s, draw);
        let left = MouseButton::Left;
        d.event(mouse(MouseKind::Down(left), 1, 1), &s);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(left), 10, 5), &s),
            EventResult::Emit(_)
        ));
        d.event(mouse(MouseKind::Down(left), 10, 5), &s);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(left), 1, 1), &s),
            EventResult::Emit(_)
        ));
        d.event(mouse(MouseKind::Down(left), 1, 1), &s);
        d.render(&s, draw);
        assert!(matches!(
            d.event(mouse(MouseKind::Up(left), 1, 1), &s),
            EventResult::Emit(Msg::Close)
        ));
    }

    #[test]
    fn a_modal_panel_keeps_its_fill_under_the_pointer() {
        let style = CommandPaletteStyle::from_theme(&Theme::default_dark());
        let s = State::default();
        for modal in [false, true] {
            let mut d = Driver::new(36, 12);
            let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
                let palette = palette().outer_width(20).outer_height(8);
                let palette = if modal {
                    palette.dismiss_on_backdrop()
                } else {
                    palette
                };
                c.modal("p", palette, c.area());
            };
            d.render(&s, draw);
            d.event(mouse(MouseKind::Moved, 20, 3), &s);
            d.render(&s, draw);
            let hovered = d.cell(26, 3).bg == style.hovered_background;
            assert_eq!(hovered, !modal, "modal: {modal}");
        }
    }

    #[test]
    fn prompt_click_and_drag_use_terminal_cells_and_preserve_the_anchor() {
        let mut d = Driver::new(26, 9);
        let mut s = State {
            query: InputState::new("台北 jobs"),
            focus: None,
        };
        d.render(&s, draw);
        let left = MouseButton::Left;
        d.event(mouse(MouseKind::Moved, 8, 1), &s);
        d.render(&s, draw);
        assert_eq!(d.ratcn.pointer_shape(), PointerShape::Text);
        d.event(mouse(MouseKind::Down(left), 8, 1), &s);
        let EventResult::Emit(Msg::Query(query)) = d.event(mouse(MouseKind::Up(left), 8, 1), &s)
        else {
            panic!("click");
        };
        assert_eq!(query.cursor(), 3);
        s.query = query;
        d.event(mouse(MouseKind::Down(left), 8, 1), &s);
        d.render(&s, draw);
        let EventResult::Emit(Msg::Query(query)) = d.event(mouse(MouseKind::Drag(left), 12, 1), &s)
        else {
            panic!("drag");
        };
        s.query = query;
        d.event(mouse(MouseKind::Up(left), 12, 1), &s);
        d.event(Event::Copy, &s);
        assert_eq!(d.ratcn.take_clipboard().as_deref(), Some("jobs"));
    }

    #[test]
    fn an_unbound_palette_has_neither_an_active_result_nor_disabled_colors() {
        let mut d: Driver<(), ()> = Driver::new(25, 8);
        let style = CommandPaletteStyle::from_theme(&Theme::nord());
        d.render(&(), |c| {
            c.component(
                "p",
                CommandPalette::new([CommandPaletteItem::new(1, "Run")]).style(move |_| style),
                c.area(),
            );
        });
        assert_eq!(d.cell(1, 3).symbol(), " ");
        assert_eq!(d.cell(3, 3).bg, style.background);
        assert_eq!(d.event(key(KeyCode::Enter), &()), EventResult::Ignored);
    }

    #[test]
    fn caret_only_edits_do_not_invalidate_clicks() {
        let mut d = Driver::new(25, 8);
        let mut s = State {
            query: InputState::new("jobs"),
            focus: None,
        };
        d.render(&s, draw);
        let EventResult::Emit(Msg::Query(query)) = d.event(key(KeyCode::Left), &s) else {
            panic!("caret");
        };
        s.query = query;
        d.event(mouse(MouseKind::Down(MouseButton::Left), 4, 3), &s);
        assert!(matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 4, 3), &s),
            EventResult::Emit(Msg::Run(5))
        ));
    }

    #[test]
    fn custom_copy_and_highlighting_preserve_wide_labels() {
        let mut d = Driver::new(25, 8);
        let mut s = State::default();
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            c.component(
                "p",
                palette().placeholder("Find").empty_message("Nothing here"),
                c.area(),
            );
        };
        d.render(&s, draw);
        assert!(d.row(1).contains("Find"));
        s.query = InputState::new("zz");
        d.render(&s, draw);
        assert!(d.row(3).contains("Nothing here"));
        let items = [
            CommandPaletteItem::new(0, "abfile"),
            CommandPaletteItem::new(1, "台file"),
        ];
        assert_eq!(matches(&items, "file", true), [1, 0]);
        let area = Rect::new(0, 0, 20, 6);
        let mut buf = Buffer::empty(area);
        let query = InputState::new("fl");
        CommandPaletteWidget::new(&items, &query)
            .focused_item(Some(&1))
            .render(area, &mut buf);
        assert_eq!(buf[(3, 4)].symbol(), "台");
        assert!(buf[(5, 4)].modifier.contains(Modifier::UNDERLINED));
        assert!(!buf[(6, 4)].modifier.contains(Modifier::UNDERLINED));
        assert!(buf[(7, 4)].modifier.contains(Modifier::UNDERLINED));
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
    fn a_disabled_palette_cannot_start_a_command_click() {
        let mut d = Driver::new(24, 9);
        let s = State::default();
        d.render(&s, |c| c.component("p", palette().disabled(true), c.area()));
        d.event(mouse(MouseKind::Down(MouseButton::Left), 4, 3), &s);
        d.render(&s, draw);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 4, 3), &s),
            EventResult::Emit(Msg::Run(_))
        ));
    }

    #[test]
    fn replacing_commands_reveals_the_new_highlight_after_wheeling() {
        let mut d = Driver::new(24, 6);
        let s = State::default();
        let render = |base: u8| {
            move |c: &mut DeclareCtx<'_, State, Msg>| {
                let items =
                    (base..base + 6).map(|i| CommandPaletteItem::new(i, format!("Run {i}")));
                let commands = CommandPalette::new(items)
                    .filter(false)
                    .query(|s: &State| &s.query, Msg::Query)
                    .item_focus(|s| s.focus, Msg::Focus)
                    .on_select(Msg::Run);
                c.component("p", commands, c.area());
            }
        };
        d.render(&s, render(0));
        d.event(
            mouse(
                MouseKind::Scroll(crate::runtime::ScrollDirection::Down),
                4,
                3,
            ),
            &s,
        );
        d.render(&s, render(0));
        assert!(!d.row(3).contains("Run 0"));
        d.render(&s, render(10));
        assert!(d.row(3).contains("Run 10"));
        assert!(highlighted(&d, 3));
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
        .map(|s| CommandPaletteItem::new(s, s));
        assert_eq!(matches(&items, "FiLE", true), [1, 3, 0, 2]);
        assert_eq!(matches(&items, "核戶", true), [4]);
    }
    #[test]
    fn a_small_offset_widget_does_not_clear_adjacent_cells() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 14, 9));
        let query = InputState::new("x");
        let items = [CommandPaletteItem::new(1, "Export")];
        for size in 0..=7 {
            CommandPaletteWidget::new(&items, &query)
                .focused(true)
                .render(Rect::new(3, 1, size, size), &mut buf);
        }
        assert_eq!(buf[(3, 4)].symbol(), "│");
        assert_eq!(buf[(6, 4)].symbol(), "E");
        assert_eq!(buf[(10, 4)], ratatui::buffer::Cell::default());
    }

    #[test]
    fn the_widget_starts_at_first_item() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 6));
        let query = InputState::default();
        let items = [1, 2, 3].map(|i| CommandPaletteItem::new(i, format!("Run {i}")));
        CommandPaletteWidget::new(&items, &query)
            .first_item(1)
            .render(buf.area, &mut buf);
        assert_eq!(buf[(3, 3)].symbol(), "R");
        assert_eq!(buf[(7, 3)].symbol(), "2");
    }

    fn grouped() -> Vec<CommandPaletteItem<u8>> {
        vec![
            CommandPaletteItem::heading("Invoices"),
            CommandPaletteItem::new(1, "New invoice").hint("Ctrl+N"),
            CommandPaletteItem::new(2, "Export invoices").keywords(["csv"]),
            CommandPaletteItem::heading("View"),
            CommandPaletteItem::new(3, "Toggle theme").keywords(["dark"]),
            CommandPaletteItem::heading("Nothing yet"),
        ]
    }

    #[test]
    fn headings_follow_their_matching_commands_and_keywords_find_hidden_words() {
        let items = grouped();
        // An empty group never shows its heading.
        assert_eq!(matches(&items, "", true), [0, 1, 2, 3, 4]);
        // A keyword finds a command its label does not name, and only the
        // group with a match keeps its heading.
        assert_eq!(matches(&items, "dark", true), [3, 4]);
        assert_eq!(matches(&items, "csv", true), [0, 2]);
        // Groups follow their best match: "Toggle theme" starts with "t".
        assert_eq!(matches(&items, "t", true), [3, 4, 0, 2]);
        // A label match outranks a keyword match.
        let items = [
            CommandPaletteItem::new(1, "Theme").keywords(["toggle"]),
            CommandPaletteItem::new(2, "Toggle").keywords(["theme"]),
        ];
        assert_eq!(matches(&items, "theme", true), [0, 1]);
    }

    #[test]
    fn navigation_and_enter_skip_headings() {
        let mut d = Driver::new(30, 10);
        let mut s = State::default();
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            let palette = CommandPalette::new(grouped())
                .query(|s: &State| &s.query, Msg::Query)
                .item_focus(|s| s.focus, Msg::Focus)
                .on_select(Msg::Run);
            c.component("p", palette, c.area());
        };
        d.render(&s, draw);
        assert!(d.row(3).contains("Invoices"));
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(1))
        ));
        s.focus = Some(2);
        assert!(matches!(
            d.event(key(KeyCode::Down), &s),
            EventResult::Emit(Msg::Focus(3))
        ));
        s.focus = Some(1);
        assert!(matches!(
            d.event(key(KeyCode::Up), &s),
            EventResult::Consumed
        ));
        // A heading under the pointer is neither highlighted nor run.
        d.event(mouse(MouseKind::Moved, 4, 3), &s);
        d.event(mouse(MouseKind::Down(MouseButton::Left), 4, 3), &s);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 4, 3), &s),
            EventResult::Emit(_)
        ));
        s.query = InputState::new("dark");
        d.render(&s, draw);
        assert!(d.row(3).contains("View"));
        assert!(d.row(4).contains("Toggle theme"));
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(3))
        ));
    }

    #[test]
    fn a_hint_is_right_aligned_and_muted_and_yields_to_the_label() {
        let items = grouped();
        let query = InputState::default();
        let style = CommandPaletteStyle::fallback();
        let mut buf = Buffer::empty(Rect::new(0, 0, 26, 8));
        CommandPaletteWidget::new(&items, &query).render(buf.area, &mut buf);
        // Border, then one space before the hint ends.
        assert_eq!(buf[(18, 4)].symbol(), "C");
        assert_eq!(buf[(23, 4)].symbol(), "N");
        assert_eq!(buf[(23, 4)].fg, style.muted_foreground);
        assert!(!buf[(10, 3)].modifier.contains(Modifier::UNDERLINED));
        // Too narrow for both: the label keeps its cells.
        let mut buf = Buffer::empty(Rect::new(0, 0, 19, 8));
        CommandPaletteWidget::new(&items, &query).render(buf.area, &mut buf);
        assert!(!(0..19).any(|x| buf[(x, 4)].symbol() == "+"));
        assert!(
            (0..19)
                .map(|x| buf[(x, 4)].symbol())
                .collect::<String>()
                .contains("New invoice")
        );
    }

    #[test]
    fn moving_back_to_a_group_s_first_command_shows_its_heading() {
        // Three result rows for a heading and four commands.
        let mut d = Driver::new(30, 7);
        let mut s = State::default();
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            let items = [
                CommandPaletteItem::heading("Invoices"),
                CommandPaletteItem::new(1, "New invoice"),
                CommandPaletteItem::new(2, "Export invoices"),
                CommandPaletteItem::new(3, "Void invoice"),
                CommandPaletteItem::new(4, "Invoice report"),
            ];
            let palette = CommandPalette::new(items)
                .query(|s: &State| &s.query, Msg::Query)
                .item_focus(|s| s.focus, Msg::Focus)
                .on_select(Msg::Run);
            c.component("p", palette, c.area());
        };
        d.render(&s, draw);
        for code in [KeyCode::Down, KeyCode::Down, KeyCode::Down] {
            let EventResult::Emit(Msg::Focus(id)) = d.event(key(code), &s) else {
                panic!("focus");
            };
            s.focus = Some(id);
            d.render(&s, draw);
        }
        assert!(d.row(5).contains("Invoice report") && highlighted(&d, 5));
        assert!(!d.row(3).contains("Invoices"));
        for _ in 0..3 {
            let EventResult::Emit(Msg::Focus(id)) = d.event(key(KeyCode::Up), &s) else {
                panic!("focus");
            };
            s.focus = Some(id);
            d.render(&s, draw);
        }
        assert!(d.row(3).contains("Invoices"));
        assert!(d.row(4).contains("New invoice") && highlighted(&d, 4));
        // Moving down again does not scroll the heading away early.
        let EventResult::Emit(Msg::Focus(id)) = d.event(key(KeyCode::Down), &s) else {
            panic!("focus");
        };
        s.focus = Some(id);
        d.render(&s, draw);
        assert!(d.row(3).contains("Invoices"));
        assert!(d.row(5).contains("Export invoices") && highlighted(&d, 5));
    }

    #[test]
    fn without_filtering_the_app_s_results_show_as_given() {
        let mut d = Driver::new(25, 9);
        let s = State {
            query: InputState::new("jobs"),
            focus: None,
        };
        d.render(&s, |c| c.component("p", palette().filter(false), c.area()));
        // Not re-ranked or hidden: the app already chose these results.
        assert!(d.row(3).contains("New client"));
        assert!(d.row(7).contains("Jobs"));
        assert!(!d.cell(4, 7).modifier.contains(Modifier::UNDERLINED));
        assert!(matches!(
            d.event(key(KeyCode::Enter), &s),
            EventResult::Emit(Msg::Run(1))
        ));
    }

    /// The style picks the glyphs of the border and of the line under the
    /// prompt, which meets it at both ends: a heavy box crossed by a thin line
    /// would look broken. Left alone the box is rounded, as everything that
    /// floats above the content is.
    #[test]
    fn the_style_picks_the_border_and_prompt_line_glyphs() {
        fn assert_glyphs(buffer: &Buffer, style: BorderStyle) {
            assert_border(buffer, buffer.area, style);
            for x in 1..buffer.area.width - 1 {
                assert_eq!(
                    buffer[(x, 2)].symbol(),
                    style.to_border_set().horizontal_top
                );
            }
        }
        let theme = Theme::default_dark();
        let query = InputState::default();
        let items = [CommandPaletteItem::new(1, "Run")];
        for (style, border) in [
            (CommandPaletteStyle::fallback(), BorderStyle::Rounded),
            (
                CommandPaletteStyle::from_theme(&theme),
                BorderStyle::Rounded,
            ),
            (
                CommandPaletteStyle {
                    border_style: BorderStyle::Single,
                    ..CommandPaletteStyle::fallback()
                },
                BorderStyle::Single,
            ),
        ] {
            let mut buf = Buffer::empty(Rect::new(0, 0, 20, 6));
            CommandPaletteWidget::new(&items, &query)
                .style(style)
                .render(buf.area, &mut buf);
            assert_glyphs(&buf, border);
        }

        let mut d = Driver::new(20, 6);
        d.render(&State::default(), |c| {
            let palette = palette().style(|theme| CommandPaletteStyle {
                border_style: BorderStyle::Heavy,
                ..CommandPaletteStyle::from_theme(theme)
            });
            c.modal("p", palette, c.area());
        });
        assert_glyphs(d.buffer(), BorderStyle::Heavy);
    }
}
