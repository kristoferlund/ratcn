//! A keyed hierarchy: branches fold and unfold, and the cursor and selection
//! work as they do in [`List`](crate::List).

use std::sync::Arc;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::Widget,
};

use crate::{
    ListItem, Theme,
    color::{
        FIELD_FOCUS_STEP, FIELD_HOVER_STEP, LINE_FLOOR, ROW_FOCUS_STEP, away_from, blendable,
        disabled_well, readable, step,
    },
    linear_nav::{self, Axis, NavOutcome},
    list_core::{self, PressedItem, RowIntent, RowViewport, WheelHold},
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, MouseButton, MouseEvent,
        MouseKind, PaintCtx, PointerShape, ScopeOptions,
    },
    selection_indicator::{self, MarkerColors, MarkerGlyphs},
    text_width::display_width_u16,
    theme::resolve_style,
};

/// One keyed row. Calling [`children`](Self::children) makes it a branch,
/// even if its children have not loaded yet.
#[derive(Clone, Debug)]
pub struct TreeItem<T> {
    value: Arc<T>,
    label: Arc<str>,
    disabled: bool,
    children: Option<Vec<Self>>,
}

impl<T> TreeItem<T> {
    /// A leaf row. Values must be unique across the whole tree, even in
    /// different branches.
    #[must_use]
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value: Arc::new(value),
            label: label.into().into(),
            disabled: false,
            children: None,
        }
    }

    /// The rows to show immediately below this one when expanded.
    #[must_use]
    pub fn children(mut self, children: impl IntoIterator<Item = Self>) -> Self {
        self.children = Some(children.into_iter().collect());
        self
    }

    /// Dim and skip this row. A disabled branch hides its descendants.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Every color a tree can paint, with the same meanings as
/// [`ListStyle`](crate::ListStyle).
///
/// The tree has a backdrop for rest, focus and hover, and `disabled_background`
/// replaces all three on a disabled tree. Rows are colored by two independent
/// facts, whether the cursor is on the row and whether it is selected, giving
/// four combinations; disabled overrides all of them. A row only counts as
/// focused while the cursor is shown, that is while the tree has focus or is
/// hovered.
///
/// [`from_theme`](Self::from_theme) derives all of this from a [`Theme`]; build
/// one by hand only for colors the theme cannot express, and pass it via
/// [`Tree::style`] or [`TreeWidget::style`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeStyle {
    /// Text color of an ordinary row.
    pub foreground: Color,
    /// Backdrop of the tree while it does not have focus. Disabled wins over
    /// all three backdrops: a disabled tree uses
    /// [`disabled_background`](Self::disabled_background) throughout.
    pub background: Color,
    /// Backdrop of the tree while it has focus.
    pub focused_background: Color,
    /// Backdrop of the tree while it is hovered. Hover wins over focus.
    pub hovered_background: Color,
    /// Text color of a selected row the cursor is not on. Selection has no fill
    /// of its own; the row keeps the tree's backdrop.
    pub selected_foreground: Color,
    /// Text color of the cursor row when it is not selected.
    pub focused_foreground: Color,
    /// Fill behind the cursor row when it is not selected.
    pub focused_row_background: Color,
    /// Text color of the cursor row when it is also selected.
    pub selected_focused_foreground: Color,
    /// Fill behind the cursor row when it is also selected.
    pub selected_focused_background: Color,
    /// The `●` marker on a selected leaf, shown when selection is bound.
    pub selected_marker: Color,
    /// The `○` marker on an unselected leaf, shown when selection is bound.
    pub unselected_marker: Color,
    /// Text color of a disabled row, and of its marker.
    pub disabled_foreground: Color,
    /// Fill behind a disabled row.
    pub disabled_background: Color,
}

impl TreeStyle {
    /// A neutral style using plain ANSI colors, for painting without a
    /// [`Theme`]: the same colors as [`ListStyle::fallback`](crate::ListStyle::fallback).
    /// Prefer [`from_theme`](Self::from_theme) when one is available.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            foreground: Color::Reset,
            background: Color::Reset,
            focused_background: Color::Reset,
            hovered_background: Color::Reset,
            selected_foreground: Color::Reset,
            focused_foreground: Color::Black,
            focused_row_background: Color::Cyan,
            selected_focused_foreground: Color::Black,
            selected_focused_background: Color::Cyan,
            selected_marker: Color::Green,
            unselected_marker: Color::DarkGray,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
        }
    }

    /// Derive every color from `theme` exactly as
    /// [`ListStyle::from_theme`](crate::ListStyle::from_theme) does.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let (disabled_foreground, disabled_background) = disabled_well(
            theme.muted_foreground,
            theme.field,
            blendable(theme.surface, theme.background),
        );
        let away = away_from(theme.background);
        let focused_background = step(theme.field, away, FIELD_FOCUS_STEP);
        let hovered_background = step(theme.field, away, FIELD_HOVER_STEP);
        let focused_row_background = step(theme.field, away, ROW_FOCUS_STEP);
        Self {
            foreground: theme.muted_foreground,
            background: theme.field,
            focused_background,
            hovered_background,
            selected_foreground: theme.foreground,
            focused_foreground: theme.foreground,
            focused_row_background,
            selected_focused_foreground: theme.foreground,
            selected_focused_background: focused_row_background,
            selected_marker: readable(
                theme.primary,
                &[theme.field, focused_background, hovered_background],
                LINE_FLOOR,
            ),
            unselected_marker: theme.muted_foreground,
            disabled_foreground,
            disabled_background,
        }
    }

    const fn resolve_surface(self, focused: bool, hovered: bool, disabled: bool) -> Color {
        if disabled {
            self.disabled_background
        } else if hovered {
            self.hovered_background
        } else if focused {
            self.focused_background
        } else {
            self.background
        }
    }

    fn resolve_row(
        self,
        focused: bool,
        selected: bool,
        disabled: bool,
        background: Color,
    ) -> Style {
        if disabled {
            return Style::default()
                .fg(self.disabled_foreground)
                .bg(self.disabled_background);
        }
        let (foreground, background) = match (focused, selected) {
            (true, true) => (
                self.selected_focused_foreground,
                self.selected_focused_background,
            ),
            (true, false) => (self.focused_foreground, self.focused_row_background),
            // Selection has no fill: keep whichever backdrop the tree has.
            (false, true) => (self.selected_foreground, background),
            (false, false) => (self.foreground, background),
        };
        Style::default().fg(foreground).bg(background)
    }
}

/// Everything a [`paint_item`](Tree::paint_item) closure knows about the row
/// it is drawing. The tree paints the indent and marker; the closure paints
/// the label area after them.
#[non_exhaustive]
#[expect(clippy::struct_excessive_bools, reason = "independent row facts")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeItemState<'a, T> {
    /// Position among the visible rows, counting from 0.
    pub index: usize,
    /// The row's identifying value.
    pub value: &'a T,
    /// The label given to [`TreeItem::new`].
    pub label: &'a str,
    /// Nesting level: 0 for a top-level row.
    pub depth: u16,
    /// The row has [`children`](TreeItem::children), loaded or not.
    pub branch: bool,
    /// The row is an expanded branch showing its children.
    pub open: bool,
    /// The row receives the tree's cursor styling.
    pub focused: bool,
    /// The row is part of the current selection.
    pub selected: bool,
    /// The row is disabled, individually or because the whole tree is.
    pub disabled: bool,
}

#[derive(Debug)]
struct Row<T> {
    value: Arc<T>,
    label: Arc<str>,
    disabled: bool,
    branch: bool,
    parent: Option<usize>,
    depth: u16,
    open: bool,
}

fn rows<T>(items: &[TreeItem<T>], expanded: &dyn Fn(&T) -> bool) -> Vec<Row<T>> {
    fn visit<T>(
        items: &[TreeItem<T>],
        expanded: &dyn Fn(&T) -> bool,
        parent: Option<usize>,
        depth: u16,
        out: &mut Vec<Row<T>>,
    ) {
        for node in items {
            let open = node.children.is_some() && !node.disabled && expanded(&node.value);
            let index = out.len();
            out.push(Row {
                value: Arc::clone(&node.value),
                label: Arc::clone(&node.label),
                disabled: node.disabled,
                branch: node.children.is_some(),
                parent,
                depth,
                open,
            });
            if open {
                visit(
                    node.children.as_deref().unwrap_or_default(),
                    expanded,
                    Some(index),
                    depth.saturating_add(1),
                    out,
                );
            }
        }
    }
    let mut out = Vec::new();
    visit(items, expanded, None, 0, &mut out);
    out
}

/// The visible row showing `value`: its own, or while a fold hides it, its
/// nearest visible ancestor's — the row an editor's file tree would highlight.
fn visible_position<T: PartialEq>(
    items: &[TreeItem<T>],
    rows: &[Row<T>],
    value: &T,
) -> Option<usize> {
    fn path<'a, T: PartialEq>(items: &'a [TreeItem<T>], value: &T, out: &mut Vec<&'a T>) -> bool {
        items.iter().any(|node| {
            out.push(&node.value);
            let found = *node.value == *value
                || node
                    .children
                    .as_deref()
                    .is_some_and(|c| path(c, value, out));
            if !found {
                out.pop();
            }
            found
        })
    }
    let at = |key: &T| rows.iter().position(|row| *row.value == *key);
    at(value).or_else(|| {
        let mut keys = Vec::new();
        path(items, value, &mut keys);
        keys.into_iter().rev().find_map(at)
    })
}

/// The markers a tree shows: a pair for branches and, with a selection, a pair
/// for leaves.
#[derive(Debug, Clone, Copy)]
struct TreeGlyphs<'a> {
    open: &'a str,
    closed: &'a str,
    leaf: MarkerGlyphs<'a>,
    /// Whether leaves show their pair. No selection, no leaf markers.
    selects: bool,
}

impl TreeGlyphs<'_> {
    /// Cells the marker column takes, as wide as its widest marker so labels
    /// line up. A blank cell follows it.
    fn width(self) -> u16 {
        let branch = display_width_u16(self.open).max(display_width_u16(self.closed));
        if self.selects {
            branch
                .max(display_width_u16(self.leaf.selected))
                .max(display_width_u16(self.leaf.unselected))
        } else {
            branch
        }
    }

    /// The cells before a row's marker: two a level, but always leaving the
    /// marker, its blank and one cell of label.
    fn indent(self, depth: u16, width: u16) -> u16 {
        let needed = self.width().saturating_add(2);
        depth.saturating_mul(2).min(width.saturating_sub(needed))
    }
}

const DEFAULT_GLYPHS: TreeGlyphs<'static> = TreeGlyphs {
    open: "▾",
    closed: "▸",
    leaf: MarkerGlyphs::radio(),
    selects: false,
};

type WidgetPaintFn<'a, T> = Box<dyn for<'r> Fn(TreeItemState<'r, T>) -> Line<'static> + 'a>;

/// A tree that only draws — an ordinary ratatui [`Widget`] with no focus,
/// events, or state.
///
/// **Usable in any ratatui app.** Nothing here depends on
/// [`Ratcn`](crate::runtime::Ratcn) or the component layer: render it directly
/// and keep driving expansion, the cursor and selection however you already do.
///
/// Pass the same expansion predicate the app navigates with; the widget paints
/// the expanded branches in display order, one visible node per terminal row.
/// The cursor and selection are named by value, like [`Tree`]'s bindings.
/// Explicit colors in what [`paint_item`](Self::paint_item) returns are
/// preserved; row styles provide the colors for text that does not set its own.
///
/// Use [`Tree`] instead when you want keyboard and mouse handling as well. It
/// paints through this widget internally.
///
/// Like [`ListWidget`](crate::ListWidget), it never scrolls itself. Keep the
/// cursor on screen with [`position_of`](Self::position_of), [`len`](Self::len)
/// and [`linear_nav::cursor_visible_offset`](crate::linear_nav::cursor_visible_offset):
///
/// ```
/// # use ratcn::{TreeItem, TreeWidget, linear_nav};
/// # let items = [TreeItem::new(1, "src").children([TreeItem::new(2, "lib.rs")])];
/// # let (cursor, mut scroll, height) = (Some(2), 0, 10);
/// let tree = TreeWidget::new(&items, |_| true);
/// let at = cursor.as_ref().and_then(|c| tree.position_of(c));
/// scroll = linear_nav::cursor_visible_offset(tree.len(), height, scroll, at);
/// let tree = tree.first_item(scroll).focused_item(cursor.as_ref());
/// ```
#[must_use]
pub struct TreeWidget<'a, T> {
    items: &'a [TreeItem<T>],
    rows: Arc<[Row<T>]>,
    cursor: Option<&'a T>,
    selected: Option<&'a T>,
    glyphs: TreeGlyphs<'a>,
    first_item: usize,
    focused: bool,
    hovered: bool,
    disabled: bool,
    style: TreeStyle,
    paint_item: Option<WidgetPaintFn<'a, T>>,
}

impl<T: std::fmt::Debug> std::fmt::Debug for TreeWidget<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TreeWidget")
            .field("rows", &self.rows)
            .field("first_item", &self.first_item)
            .field("style", &self.style)
            .finish_non_exhaustive()
    }
}

impl<'a, T> TreeWidget<'a, T> {
    /// The rows `expanded` opens, nothing focused or selected, using
    /// [`TreeStyle::fallback`].
    pub fn new(items: &'a [TreeItem<T>], expanded: impl Fn(&T) -> bool) -> Self {
        Self::from_rows(items, rows(items, &expanded).into())
    }
    fn from_rows(items: &'a [TreeItem<T>], rows: Arc<[Row<T>]>) -> Self {
        Self {
            items,
            rows,
            cursor: None,
            selected: None,
            glyphs: DEFAULT_GLYPHS,
            first_item: 0,
            focused: false,
            hovered: false,
            disabled: false,
            style: TreeStyle::fallback(),
            paint_item: None,
        }
    }
    /// How many rows the expanded branches show.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    /// Whether no row is visible.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    /// The visible row of `value`, counting from the first row, or of its
    /// nearest visible ancestor while a fold hides it.
    #[must_use]
    pub fn position_of(&self, value: &T) -> Option<usize>
    where
        T: PartialEq,
    {
        visible_position(self.items, &self.rows, value)
    }
    /// Which row the cursor is on, by value. A value hidden by a fold
    /// highlights its nearest visible ancestor.
    ///
    /// Only highlighted while the tree is also [`focused`](Self::focused) — an
    /// unfocused tree shows no cursor, so two trees side by side cannot both
    /// look active.
    pub fn focused_item(mut self, value: Option<&'a T>) -> Self {
        self.cursor = value;
        self
    }
    /// Paint as the focused control: the focus backdrop and the cursor row
    /// highlighted. This is "the cursor is shown" rather than keyboard focus
    /// alone — [`Tree`] passes focused *or* hovered, and lets
    /// [`hovered`](Self::hovered) pick the backdrop.
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
    /// Paint the tree's hovered backdrop. Hover wins when the tree is also
    /// focused, while cursor-row visibility remains controlled by
    /// [`focused`](Self::focused).
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }
    /// The selected row, by value, or `None` for nothing selected.
    ///
    /// Calling this makes the tree a selection control: leaves show the
    /// [`radio`](MarkerGlyphs::radio) markers, `●` when selected and `○`
    /// otherwise, as a [`List`](crate::List) with a selection binding does.
    /// Without it leaves show no marker.
    pub fn selected_item(mut self, value: Option<&'a T>) -> Self {
        self.selected = value;
        self.glyphs.selects = true;
        self
    }
    /// The marker shown on a selected leaf, once
    /// [`selected_item`](Self::selected_item) is called.
    ///
    /// Any string works, including multi-character pairs like `[x]`. The marker
    /// column takes the widest marker the tree shows, so labels line up.
    pub const fn selected_marker(mut self, marker: &'a str) -> Self {
        self.glyphs.leaf.selected = marker;
        self
    }
    /// The marker shown on an unselected leaf.
    pub const fn unselected_marker(mut self, marker: &'a str) -> Self {
        self.glyphs.leaf.unselected = marker;
        self
    }
    /// The disclosure marker shown on an open branch.
    pub const fn open_marker(mut self, marker: &'a str) -> Self {
        self.glyphs.open = marker;
        self
    }
    /// The disclosure marker shown on a closed branch.
    pub const fn closed_marker(mut self, marker: &'a str) -> Self {
        self.glyphs.closed = marker;
        self
    }
    /// The visible row painted at the top of the area. Defaults to 0. The
    /// widget never adjusts it; see [`position_of`](Self::position_of).
    pub const fn first_item(mut self, first_item: usize) -> Self {
        self.first_item = first_item;
        self
    }
    /// Paint the whole tree as disabled, overriding per-row styling.
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Take colors from `theme`.
    pub fn themed(self, theme: &Theme) -> Self {
        self.style(TreeStyle::from_theme(theme))
    }
    /// Use these exact colors, ignoring any theme.
    pub const fn style(mut self, style: TreeStyle) -> Self {
        self.style = style;
        self
    }
    /// Paint each label area yourself, as [`Tree::paint_item`] does.
    pub fn paint_item<R: Into<Line<'static>>>(
        mut self,
        f: impl Fn(TreeItemState<'_, T>) -> R + 'a,
    ) -> Self {
        self.paint_item = Some(Box::new(move |row| f(row).into()));
        self
    }
}

impl<T: PartialEq> Widget for TreeWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let s = self.style;
        let background = s.resolve_surface(self.focused, self.hovered, self.disabled);
        buf.set_style(area, Style::default().fg(s.foreground).bg(background));
        let cursor = self
            .cursor
            .filter(|_| self.focused)
            .and_then(|v| self.position_of(v));
        let column = self.glyphs.width().saturating_add(1);
        let shown = self.rows.iter().enumerate().skip(self.first_item);
        for (mut line, (index, row)) in area.rows().zip(shown) {
            let selected = self.selected == Some(&row.value);
            let disabled = self.disabled || row.disabled;
            let focused = cursor == Some(index);
            let row_style = s.resolve_row(focused, selected, disabled, background);
            buf.set_style(line, row_style);
            let indent = self.glyphs.indent(row.depth, line.width);
            line.x += indent;
            line.width -= indent;
            let marker = if row.open {
                Span::raw(self.glyphs.open)
            } else if row.branch {
                Span::raw(self.glyphs.closed)
            } else if self.glyphs.selects {
                let mut colors = MarkerColors {
                    disabled: s.disabled_foreground,
                    selected: s.selected_marker,
                    unselected: s.unselected_marker,
                };
                if focused {
                    colors = colors.on_cursor_row(row_style.fg.unwrap_or_default());
                }
                Span::styled(
                    self.glyphs.leaf.marker(selected),
                    Style::default().fg(selection_indicator::color(disabled, selected, colors)),
                )
            } else {
                // No selection, no marker: the label keeps its column so
                // leaves line up with their sibling branches.
                Span::raw("")
            };
            marker.render(line, buf);
            if line.width > column {
                line.x += column;
                line.width -= column;
                let state = TreeItemState {
                    index,
                    value: row.value.as_ref(),
                    label: &row.label,
                    depth: row.depth,
                    branch: row.branch,
                    open: row.open,
                    focused,
                    selected,
                    disabled,
                };
                match &self.paint_item {
                    Some(paint_item) => paint_item(state).render(line, buf),
                    None => Span::raw(state.label).render(line, buf),
                }
            }
        }
    }
}

type Binding<S, T, M> = (Box<dyn Fn(&S) -> Option<T>>, Box<dyn Fn(T) -> M>);
type FocusBinding<S, T, M> = (Box<dyn Fn(&S) -> Option<T>>, Box<dyn Fn(T, usize) -> M>);
type ScrollBinding<S, M> = (Box<dyn Fn(&S) -> usize>, Box<dyn Fn(usize) -> M>);
type Expansion<S, T, M> = (Box<dyn Fn(&S, &T) -> bool>, Box<dyn Fn(T, bool) -> M>);
type StyleFn = Box<dyn Fn(&Theme) -> TreeStyle>;
type PaintItemFn<S, T> = Box<dyn for<'a> Fn(&S, TreeItemState<'a, T>) -> Line<'static>>;

/// A hierarchy of [`TreeItem`]s whose branches fold and unfold, declared with
/// [`component`](crate::runtime::DeclareCtx::component).
///
/// # Cursor, selection and expansion are different things
///
/// The **cursor** (called *item focus* here) is where the user is looking. Up
/// and Down visit the visible rows, Right descends into an open branch and Left
/// returns to the parent, and moving it is not a choice. **Selection** is the
/// choice: Enter, Space, or a click commits the leaf under the cursor.
/// **Expansion** is which branches are open: Right or Space opens a branch,
/// Left or Space folds it, and Enter or a click toggles it unless
/// [`select_branches`](Self::select_branches) lets them select it instead.
///
/// A cursor hidden by a fold acts from its nearest visible ancestor, so folding
/// a branch never strands it.
///
/// # Bindings
///
/// Each binding is a pair — a reader for the current value and a constructor for
/// the message that changes it — passed in one call so a reader and writer
/// pointing at different fields cannot drift apart. Everything is keyed by your
/// item value, never by row index, so opening, folding or reordering branches
/// keeps the same item current.
///
/// Item values must be unique across the whole tree, branches included, or
/// focus, selection, expansion and pointer actions are ambiguous. A debug build
/// panics on duplicates during declaration.
///
/// - [`item_focus`](Self::item_focus) — the cursor. Without it the tree is
///   paint- and pointer-only, is not a keyboard focus stop, and ignores keys.
/// - [`selection`](Self::selection) — single selection.
/// - [`expanded`](Self::expanded) — which branches are open. Without it every
///   branch stays closed.
/// - [`scroll`](Self::scroll) — the scroll offset, only if something outside the
///   tree needs it.
///
/// Disabled items are dimmed and skipped by both keyboard and mouse.
///
/// ```
/// use std::collections::HashSet;
/// use ratcn::{Tree, TreeItem};
///
/// # struct AppState { cursor: Option<&'static str>, opened: Option<&'static str>, open: HashSet<&'static str> }
/// # enum Msg { Focused(&'static str, usize), Opened(&'static str), Expanded(&'static str, bool) }
/// let _tree = Tree::new([
///     TreeItem::new("src", "src").children([TreeItem::new("src/lib.rs", "lib.rs")]),
///     TreeItem::new("README.md", "README.md"),
/// ])
/// .item_focus(|s: &AppState| s.cursor, Msg::Focused)
/// .selection(|s: &AppState| s.opened, Msg::Opened)
/// .expanded(|s: &AppState, path| s.open.contains(path), Msg::Expanded);
/// ```
pub struct Tree<T, S, M> {
    items: Arc<[TreeItem<T>]>,
    cursor: Option<FocusBinding<S, T, M>>,
    selection: Option<Binding<S, T, M>>,
    expansion: Option<Expansion<S, T, M>>,
    scroll: Option<ScrollBinding<S, M>>,
    select_branches: bool,
    /// The markers the rows show, overriding the defaults.
    selected_marker: Option<String>,
    unselected_marker: Option<String>,
    open_marker: Option<String>,
    closed_marker: Option<String>,
    disabled: bool,
    paint_item: Option<PaintItemFn<S, T>>,
    style: Option<StyleFn>,
    // Pointer targets belong to the declaration, not a later keyboard edit.
    visible: Vec<ListItem<Arc<T>>>,
    declared: Arc<[Row<T>]>,
    viewport: RowViewport,
}

impl<T: std::fmt::Debug, S, M> std::fmt::Debug for Tree<T, S, M> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tree")
            .field("items", &self.items)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl<T, S, M> Tree<T, S, M> {
    /// A tree of `items`, with no bindings yet, so every branch is closed.
    #[must_use]
    pub fn new(items: impl IntoIterator<Item = TreeItem<T>>) -> Self {
        Self::from_shared(items.into_iter().collect())
    }
    /// A tree over items the app already holds, with no bindings yet.
    ///
    /// A tree is declared again every frame, and [`new`](Self::new) builds its
    /// items again every time. Keep a large hierarchy in app state as an
    /// `Arc<[TreeItem<T>]>` and hand a clone of the pointer here instead.
    #[must_use]
    pub fn from_shared(items: Arc<[TreeItem<T>]>) -> Self {
        Self {
            items,
            cursor: None,
            selection: None,
            expansion: None,
            scroll: None,
            select_branches: false,
            selected_marker: None,
            unselected_marker: None,
            open_marker: None,
            closed_marker: None,
            disabled: false,
            paint_item: None,
            style: None,
            visible: Vec::new(),
            declared: Arc::default(),
            viewport: RowViewport::new(1),
        }
    }
    /// Bind the cursor: where to read it from, and what message moves it.
    ///
    /// `read` returns the value of the item the cursor is on, or `None` when it
    /// is nowhere yet — in which case the first arrow key moves it onto the
    /// first enabled row. `on_change` is called with the value moved to and the
    /// resulting top-row scroll offset. Store both in one update when
    /// [`scroll`](Self::scroll) is bound; an unbound tree can ignore the offset.
    ///
    /// Moving the cursor commits nothing; see [`selection`](Self::selection).
    /// Without this binding the tree remains available for painting, bound
    /// scrolling, and pointer selection and expansion, but is not focusable and
    /// does not consume keys.
    #[must_use]
    pub fn item_focus(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_change: impl Fn(T, usize) -> M + 'static,
    ) -> Self {
        self.cursor = Some((Box::new(read), Box::new(on_change)));
        self
    }
    /// Bind expansion: whether a branch is open, and what message toggles it.
    ///
    /// `read` is a predicate asked of each branch, so the app can keep open
    /// branches however it likes, such as a set of keys: folding a branch then
    /// keeps the expansion inside it. `on_change` is called with the branch and
    /// whether it should now be open.
    ///
    /// A click can toggle a branch without a preceding pointer-move event. When
    /// [`item_focus`](Self::item_focus) is also bound, the update handling this
    /// message should store the branch as the cursor too, or a tree the wheel
    /// has scrolled returns to the old cursor.
    #[must_use]
    pub fn expanded(
        mut self,
        read: impl Fn(&S, &T) -> bool + 'static,
        on_change: impl Fn(T, bool) -> M + 'static,
    ) -> Self {
        self.expansion = Some((Box::new(read), Box::new(on_change)));
        self
    }
    /// Let Enter and a click on the label select a branch, as they select a
    /// leaf, for a branch with a detail view of its own. Space, Right, Left and
    /// a click on the disclosure marker still toggle it. Off by default.
    #[must_use]
    pub const fn select_branches(mut self, enabled: bool) -> Self {
        self.select_branches = enabled;
        self
    }
    /// Bind single selection: at most one item chosen at a time.
    ///
    /// `read` returns the selected value, or `None` for nothing selected.
    /// `on_select` is called with the item the user committed — Enter or Space
    /// on a leaf, or a click on it. Leaves then show the `●`/`○` markers a
    /// [`List`](crate::List) with a selection binding shows.
    ///
    /// A click can commit a row without a preceding pointer-move event. When
    /// [`item_focus`](Self::item_focus) is also bound, the update handling this
    /// message may store the committed value as the cursor too.
    #[must_use]
    pub fn selection(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_select: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.selection = Some((Box::new(read), Box::new(on_select)));
        self
    }
    /// Bind the requested scroll offset — the visible row at the top, counting
    /// from 0 as [`TreeItemState::index`] does.
    ///
    /// It works as [`List::scroll`](crate::List::scroll) does: before paint the
    /// tree adjusts the requested value to keep the cursor visible, a cursor
    /// move passes the resulting offset to [`item_focus`](Self::item_focus),
    /// and the wheel emits the offset one notch away, leaving the cursor where
    /// it is. Opening and folding branches changes how many rows there are but
    /// emits no offset; an offset past the end is painted as the last one that
    /// fills the view.
    ///
    /// Only needed when something outside the tree has to know or change where
    /// it is scrolled to, such as a scrollbar drawn alongside it. Left unbound,
    /// the tree owns the offset itself.
    #[must_use]
    pub fn scroll(
        mut self,
        read: impl Fn(&S) -> usize + 'static,
        on_change: impl Fn(usize) -> M + 'static,
    ) -> Self {
        self.scroll = Some((Box::new(read), Box::new(on_change)));
        self
    }
    /// Dim the whole tree and stop it responding.
    ///
    /// A disabled tree is not focusable, so Tab skips it — as does a tree whose
    /// top-level rows are all disabled. Disable individual rows with
    /// [`TreeItem::disabled`].
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Draw each label yourself. The tree still paints the indent and marker,
    /// and the row colors beneath, so unstyled text inherits them. Return
    /// anything that converts into a one-line [`Line`]; see [`TreeItemState`].
    #[must_use]
    pub fn paint_item<R: Into<Line<'static>>>(
        mut self,
        f: impl for<'a> Fn(&S, TreeItemState<'a, T>) -> R + 'static,
    ) -> Self {
        self.paint_item = Some(Box::new(move |state, row| f(state, row).into()));
        self
    }
    /// The marker shown on the selected leaf, instead of `●`.
    ///
    /// Any string works, including multi-character pairs like `[x]`. The marker
    /// column takes the widest marker the tree shows, so labels line up. Without
    /// a [`selection`](Self::selection) binding leaves show no marker.
    #[must_use]
    pub fn selected_marker(mut self, marker: impl Into<String>) -> Self {
        self.selected_marker = Some(marker.into());
        self
    }
    /// The marker shown on an unselected leaf, instead of `○`.
    #[must_use]
    pub fn unselected_marker(mut self, marker: impl Into<String>) -> Self {
        self.unselected_marker = Some(marker.into());
        self
    }
    /// The disclosure marker shown on an open branch, instead of `▾`. A click on
    /// it folds the branch.
    #[must_use]
    pub fn open_marker(mut self, marker: impl Into<String>) -> Self {
        self.open_marker = Some(marker.into());
        self
    }
    /// The disclosure marker shown on a closed branch, instead of `▸`. A click
    /// on it opens the branch.
    #[must_use]
    pub fn closed_marker(mut self, marker: impl Into<String>) -> Self {
        self.closed_marker = Some(marker.into());
        self
    }
    /// Replace the theme-derived [`TreeStyle`].
    ///
    /// The closure receives the active theme each render, so a style built from
    /// its argument follows theme switches. Ignore the argument (`|_| STYLE`)
    /// for colors that should stay fixed.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> TreeStyle + 'static) -> Self {
        self.style = Some(Box::new(style));
        self
    }

    fn open(&self, state: &S, value: &T) -> bool {
        self.expansion
            .as_ref()
            .is_some_and(|(read, _)| read(state, value))
    }
    fn toggles(&self, row: &Row<T>, disclosure: bool) -> bool {
        row.branch && (disclosure || !self.select_branches || self.selection.is_none())
    }

    fn glyphs(&self) -> TreeGlyphs<'_> {
        let default = DEFAULT_GLYPHS;
        TreeGlyphs {
            open: self.open_marker.as_deref().unwrap_or(default.open),
            closed: self.closed_marker.as_deref().unwrap_or(default.closed),
            leaf: MarkerGlyphs {
                selected: self
                    .selected_marker
                    .as_deref()
                    .unwrap_or(default.leaf.selected),
                unselected: self
                    .unselected_marker
                    .as_deref()
                    .unwrap_or(default.leaf.unselected),
            },
            selects: self.selection.is_some(),
        }
    }

    fn toggles_at(&self, row: &Row<T>, area: Rect, column: u16) -> bool {
        let glyphs = self.glyphs();
        let marker = area.x.saturating_add(glyphs.indent(row.depth, area.width));
        self.toggles(
            row,
            (marker..marker.saturating_add(glyphs.width())).contains(&column),
        )
    }

    fn acts_on(&self, toggle: bool) -> bool {
        if toggle {
            self.expansion.is_some()
        } else {
            self.selection.is_some()
        }
    }
}

impl<T: Clone + PartialEq + 'static, S, M> Tree<T, S, M> {
    fn activate(&self, row: &Row<T>, toggle: bool, state: &S) -> EventResult<M> {
        let value = row.value.as_ref();
        if toggle {
            if let Some((_, emit)) = &self.expansion {
                return EventResult::Emit(emit(value.clone(), !self.open(state, value)));
            }
        } else if let Some((_, emit)) = &self.selection {
            return EventResult::Emit(emit(value.clone()));
        }
        EventResult::Ignored
    }

    /// Move the cursor onto `rows[index]`, if it is bound and not there already.
    fn focus(
        &mut self,
        cursor: Option<&T>,
        rows: &[Row<T>],
        index: usize,
        state: &S,
        area: Rect,
    ) -> EventResult<M> {
        let value = rows[index].value.as_ref();
        let Some((_, on_change)) = &self.cursor else {
            return EventResult::Ignored;
        };
        if cursor == Some(value) {
            return EventResult::Consumed;
        }
        let requested = self.scroll.as_ref().map(|(read, _)| read(state));
        let offset = self
            .viewport
            .scroll_to_cursor(area, rows.len(), requested, Some(index));
        EventResult::Emit(on_change(value.clone(), offset))
    }

    fn handle_mouse(
        &mut self,
        mouse: MouseEvent,
        cursor: Option<&T>,
        state: &S,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        let kind = mouse.kind;
        // The wheel addresses the view rather than a row, so it is answered
        // before the row decision is asked for.
        if let MouseKind::Scroll(direction) = kind
            && !self.disabled
        {
            return self.scroll_view(direction, cursor, state, ctx);
        }
        let area = ctx.area();
        let index = self
            .viewport
            .row_at(area, self.declared.len(), mouse.column, mouse.row);
        // A click acts only on the item its press landed on, even if a redraw
        // has since moved another one under it.
        let row = index.map(|i| &self.declared[i]);
        let toggle = row.is_some_and(|r| self.toggles_at(r, area, mouse.column));
        let mut pressed_here = true;
        if matches!(
            kind,
            MouseKind::Down(MouseButton::Left) | MouseKind::Click(MouseButton::Left)
        ) {
            // A selectable branch has two targets. Record misses too, even
            // while empty or disabled, so a redraw cannot create a click.
            let hit = row
                .filter(|r| !self.disabled && !r.disabled)
                .map(|r| (Arc::clone(&r.value), toggle));
            if kind == MouseKind::Down(MouseButton::Left) {
                PressedItem::press(ctx, hit);
            } else {
                pressed_here = PressedItem::releases_on(ctx, hit.as_ref());
            }
        }
        if self.disabled {
            return EventResult::Ignored;
        }
        let cursor_index = cursor.and_then(|v| visible_position(&self.items, &self.declared, v));
        // The decision List makes; only what a committed row does is the tree's.
        match list_core::row_intent(
            kind,
            &self.visible,
            index,
            cursor_index,
            self.acts_on(toggle),
        ) {
            RowIntent::Focus(_) | RowIntent::Commit(_) if !pressed_here => EventResult::Consumed,
            RowIntent::BlockPress | RowIntent::Stay => EventResult::Consumed,
            RowIntent::Focus(i) => {
                let rows = Arc::clone(&self.declared);
                self.focus(cursor, &rows, i, state, area)
            }
            RowIntent::Commit(i) => self.activate(&self.declared[i], toggle, state),
            RowIntent::Bubble => EventResult::Ignored,
        }
    }

    fn scroll_view(
        &mut self,
        dir: crate::runtime::ScrollDirection,
        cursor: Option<&T>,
        state: &S,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        let index = cursor.and_then(|v| visible_position(&self.items, &self.declared, v));
        let Some(next) = self
            .viewport
            .wheel(dir, &self.visible, index, ctx.area(), ctx)
        else {
            return EventResult::Ignored;
        };
        match &self.scroll {
            Some((read, on_change)) if read(state) != next => EventResult::Emit(on_change(next)),
            _ => EventResult::Consumed,
        }
    }
}

#[cfg(debug_assertions)]
fn assert_unique<T: PartialEq>(items: &[TreeItem<T>]) {
    // Disabled branches hide their children even when expanded, so the
    // visible-row projection cannot validate identity across the whole tree.
    fn collect<'a, T>(items: &'a [TreeItem<T>], keys: &mut Vec<&'a T>) {
        for node in items {
            keys.push(node.value.as_ref());
            if let Some(children) = &node.children {
                collect(children, keys);
            }
        }
    }
    let mut keys = Vec::new();
    collect(items, &mut keys);
    crate::list_core::assert_unique_values(keys, "Tree");
}

impl<T: Clone + PartialEq + 'static, S, M> Component<S, M> for Tree<T, S, M> {
    fn scope_options(&self, _: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(
            !self.disabled && self.cursor.is_some() && self.items.iter().any(|node| !node.disabled),
        )
    }
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        #[cfg(debug_assertions)]
        assert_unique(&self.items);
        let state = ctx.state();
        self.declared = rows(&self.items, &|v| self.open(state, v)).into();
        self.visible = self
            .declared
            .iter()
            .map(|r| ListItem::new(Arc::clone(&r.value), "").disabled(r.disabled))
            .collect();
        let cursor = self
            .cursor
            .as_ref()
            .and_then(|(read, _)| read(state))
            .and_then(|v| visible_position(&self.items, &self.declared, &v));
        let requested = self.scroll.as_ref().map(|(read, _)| read(state));
        WheelHold::settle_in(
            ctx,
            &self.visible,
            cursor,
            requested,
            &mut self.viewport,
            ctx.area(),
        );
    }
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let state = ctx.state();
        let cursor = self.cursor.as_ref().and_then(|(read, _)| read(state));
        let selected = self.selection.as_ref().and_then(|(read, _)| read(state));
        let area = ctx.area();
        let mut widget = TreeWidget::from_rows(&self.items, Arc::clone(&self.declared))
            .focused_item(cursor.as_ref())
            .focused(ctx.focused() || ctx.hovered())
            .hovered(ctx.hovered())
            .first_item(self.viewport.painted_offset())
            .disabled(self.disabled)
            .style(resolve_style(
                self.style.as_deref(),
                ctx.theme,
                TreeStyle::from_theme,
            ));
        widget.selected = selected.as_ref();
        widget.glyphs = self.glyphs();
        if let Some(paint_item) = &self.paint_item {
            widget = widget.paint_item(move |row| paint_item(state, row));
        }
        if !self.disabled
            && ctx.hover_position().is_some_and(|p| {
                self.viewport
                    .row_at(area, self.visible.len(), p.x, p.y)
                    .is_some_and(|i| {
                        let row = &self.declared[i];
                        !row.disabled && self.acts_on(self.toggles_at(row, area, p.x))
                    })
            })
        {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        ctx.widget(widget, area);
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        let cursor = self.cursor.as_ref().and_then(|(read, _)| read(state));
        let area = ctx.area();
        match event {
            Event::Mouse(mouse) => self.handle_mouse(*mouse, cursor.as_ref(), state, ctx),
            Event::Key(key) if !self.disabled && self.cursor.is_some() => {
                let rows = rows(&self.items, &|v| self.open(state, v));
                let disabled = |i: usize| rows[i].disabled;
                let current = cursor
                    .as_ref()
                    .and_then(|v| visible_position(&self.items, &rows, v));
                if let Some(nav) = linear_nav::nav_key_target(
                    *key,
                    Axis::Vertical,
                    rows.len(),
                    current,
                    usize::from(area.height),
                    disabled,
                ) {
                    return match nav {
                        NavOutcome::Stay => EventResult::Consumed,
                        NavOutcome::Move(i) => self.focus(cursor.as_ref(), &rows, i, state, area),
                    };
                }
                if key.modifiers.any() {
                    return EventResult::Ignored;
                }
                // A cursor on a disabled row can leave it, but not act on it.
                let Some(i) = current.filter(|&i| !rows[i].disabled) else {
                    return EventResult::Ignored;
                };
                let row = &rows[i];
                match key.code {
                    KeyCode::Enter => self.activate(row, self.toggles(row, false), state),
                    KeyCode::Char(' ') => self.activate(row, row.branch, state),
                    KeyCode::Left | KeyCode::Char('h') if row.open => {
                        self.activate(row, true, state)
                    }
                    KeyCode::Left | KeyCode::Char('h') => {
                        row.parent.map_or(EventResult::Consumed, |p| {
                            self.focus(cursor.as_ref(), &rows, p, state, area)
                        })
                    }
                    KeyCode::Right | KeyCode::Char('l') if row.open => (i + 1..rows.len())
                        .take_while(|&c| rows[c].parent == Some(i))
                        .find(|&c| !rows[c].disabled)
                        .map_or(EventResult::Consumed, |c| {
                            self.focus(cursor.as_ref(), &rows, c, state, area)
                        }),
                    KeyCode::Right | KeyCode::Char('l') if row.branch => {
                        self.activate(row, true, state)
                    }
                    KeyCode::Right | KeyCode::Char('l') => EventResult::Consumed,
                    _ => EventResult::Ignored,
                }
            }
            _ => EventResult::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::ScrollDirection;
    use crate::test_support::{Driver, key, mouse};

    #[derive(Debug, PartialEq, Clone)]
    enum Msg {
        Focus(u8),
        Open(u8, bool),
        Pick(u8),
    }
    type State = (u8, bool);
    #[test]
    fn a_row_appearing_or_becoming_enabled_cannot_inherit_a_press() {
        for (empty, disabled_row, disabled_tree) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let mut d = Driver::new(12, 2);
            let draw = |c: &mut DeclareCtx<'_, bool, Msg>| {
                let ready = *c.state();
                let row = TreeItem::new(1, "file").disabled(disabled_row && !ready);
                let files = Tree::new((ready || !empty).then_some(row))
                    .disabled(disabled_tree && !ready)
                    .selection(|_| None, Msg::Pick);
                c.component("t", files, c.area());
            };
            d.render(&false, draw);
            d.event(mouse(MouseKind::Down(MouseButton::Left), 3, 0), &false);
            d.render(&true, draw);
            assert!(!matches!(
                d.event(mouse(MouseKind::Up(MouseButton::Left), 3, 0), &true),
                EventResult::Emit(_)
            ));
        }
    }

    #[test]
    fn a_press_cannot_switch_between_selecting_and_toggling_a_branch() {
        let state = (1, false);
        let mut d = Driver::new(16, 3);
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            c.component("t", tree().select_branches(true), Rect::new(2, 1, 12, 2));
        };
        d.render(&state, draw);
        for (down, up) in [(2, 4), (4, 2)] {
            d.event(mouse(MouseKind::Down(MouseButton::Left), down, 1), &state);
            d.render(&state, draw);
            assert_eq!(
                d.event(mouse(MouseKind::Up(MouseButton::Left), up, 1), &state),
                EventResult::Consumed
            );
        }
        d.event(mouse(MouseKind::Down(MouseButton::Left), 4, 1), &state);
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 1), &state),
            EventResult::Emit(Msg::Pick(1))
        );
    }

    #[test]
    fn commit_keys_bubble_without_a_bound_action() {
        let mut d = Driver::new(12, 2);
        d.render(&1, |c| {
            let browse = Tree::new([
                TreeItem::new(1, "file"),
                TreeItem::new(2, "src").children([]),
            ])
            .item_focus(|s: &u8| Some(*s), |v, _| Msg::Focus(v));
            c.component("t", browse, c.area());
        });
        for cursor in [1, 2] {
            for code in [KeyCode::Enter, KeyCode::Char(' ')] {
                assert_eq!(d.event(key(code), &cursor), EventResult::Ignored);
            }
        }
        assert_eq!(
            d.event(mouse(MouseKind::Click(MouseButton::Left), 3, 1), &1),
            EventResult::Emit(Msg::Focus(2))
        );
    }

    #[test]
    fn a_tree_without_bindings_still_scrolls_and_bubbles_at_the_end() {
        let mut d = Driver::new(12, 2);
        let draw = |c: &mut DeclareCtx<'_, (), Msg>| {
            let rows = (0..4).map(|i| TreeItem::new(i, format!("file{i}")));
            c.component("t", Tree::new(rows), c.area());
        };
        let wheel = || {
            mouse(
                MouseKind::Scroll(crate::runtime::ScrollDirection::Down),
                2,
                0,
            )
        };
        d.render(&(), draw);
        assert_eq!(d.event(wheel(), &()), EventResult::Consumed);
        d.render(&(), draw);
        assert!(d.row(1).contains("file3"));
        assert_eq!(d.event(wheel(), &()), EventResult::Ignored);
    }

    // An app can disable the row under the cursor at any time. The keys must
    // go on from there, as List's do, not send the user back to the top.
    #[test]
    fn a_cursor_on_a_disabled_row_moves_on_from_it() {
        let mut d = Driver::new(12, 10);
        d.render(&5, |c| {
            let rows = (0..10).map(|i| {
                // A cursor inside the disabled branch acts from it too.
                TreeItem::new(i, "row")
                    .disabled(i == 5)
                    .children([TreeItem::new(i + 50, "in")])
            });
            let tree = Tree::new(rows)
                .item_focus(|s: &u8| Some(*s), |v, _| Msg::Focus(v))
                .expanded(|_, _| false, Msg::Open)
                .selection(|_| None, Msg::Pick);
            c.component("t", tree, c.area());
        });
        for cursor in [5, 55] {
            for (code, to) in [
                (KeyCode::Down, 6),
                (KeyCode::Up, 4),
                (KeyCode::PageDown, 9),
                (KeyCode::Home, 0),
                (KeyCode::End, 9),
            ] {
                assert_eq!(
                    d.event(key(code), &cursor),
                    EventResult::Emit(Msg::Focus(to)),
                    "{code:?} from {cursor}"
                );
            }
            for code in [KeyCode::Enter, KeyCode::Char(' '), KeyCode::Right] {
                assert_eq!(d.event(key(code), &cursor), EventResult::Ignored);
            }
        }
    }

    fn tree() -> Tree<u8, State, Msg> {
        Tree::new([
            TreeItem::new(1, "src").children([
                TreeItem::new(2, "target").disabled(true),
                TreeItem::new(3, "lib.rs"),
            ]),
            TreeItem::new(4, "README.md"),
        ])
        .item_focus(|s: &State| Some(s.0), |v, _| Msg::Focus(v))
        .expanded(|s, _| s.1, Msg::Open)
        .selection(|_| None, Msg::Pick)
    }
    #[test]
    fn empty_branch_can_be_loaded_and_selected_independently() {
        let mut d = Driver::new(14, 3);
        let state = (1, false);
        d.render(&state, |c| {
            c.component(
                "t",
                Tree::new([TreeItem::new(1, "src").children([])])
                    .item_focus(|s: &State| Some(s.0), |v, _| Msg::Focus(v))
                    .expanded(|s, _| s.1, Msg::Open)
                    .selection(|_| None, Msg::Pick)
                    .select_branches(true),
                Rect::new(2, 1, 11, 1),
            );
        });
        assert_eq!(
            d.event(key(KeyCode::Right), &state),
            EventResult::Emit(Msg::Open(1, true))
        );
        assert_eq!(
            d.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Pick(1))
        );
        for (x, msg) in [(2, Msg::Open(1, true)), (5, Msg::Pick(1))] {
            d.event(mouse(MouseKind::Down(MouseButton::Left), x, 1), &state);
            assert_eq!(
                d.event(mouse(MouseKind::Up(MouseButton::Left), x, 1), &state),
                EventResult::Emit(msg)
            );
        }
    }

    #[test]
    fn the_tree_uses_list_contrast_and_disabled_overrides_hover() {
        let items = [TreeItem::new(1, "lib.rs")];
        let area = Rect::new(0, 0, 9, 2);
        let mut buf = Buffer::empty(area);
        TreeWidget::new(&items, |_| false).render(area, &mut buf);
        assert_eq!(buf[(1, 0)].bg, Color::Reset);
        for theme in [
            Theme::default_dark(),
            Theme::adaptive(Color::White, Color::Black, None),
            Theme::terminal(),
        ] {
            let style = TreeStyle::from_theme(&theme);
            let widget = || {
                TreeWidget::new(&items, |_| false)
                    .themed(&theme)
                    .focused_item(Some(&1))
                    .focused(true)
                    .hovered(true)
            };
            widget().render(area, &mut buf);
            assert_eq!(buf[(1, 0)].bg, style.focused_row_background);
            assert_eq!(buf[(1, 1)].bg, style.hovered_background);
            widget().disabled(true).render(area, &mut buf);
            assert_eq!(buf[(1, 0)].bg, style.disabled_background);
            assert_eq!(buf[(1, 1)].bg, style.disabled_background);
        }
    }

    #[test]
    fn expansion_composes_with_descent_before_redraw() {
        let mut d = Driver::new(15, 4);
        d.render(&(1, false), |c| c.component("t", tree(), c.area()));
        assert!(d.row(1).contains("README.md"));
        assert_eq!(
            d.event(key(KeyCode::Right), &(1, false)),
            EventResult::Emit(Msg::Open(1, true))
        );
        assert_eq!(
            d.event(key(KeyCode::Right), &(1, true)),
            EventResult::Emit(Msg::Focus(3))
        );
        assert_eq!(
            d.event(key(KeyCode::Enter), &(3, true)),
            EventResult::Emit(Msg::Pick(3))
        );
        assert_eq!(
            d.event(key(KeyCode::Left), &(3, true)),
            EventResult::Emit(Msg::Focus(1))
        );
        assert_eq!(
            d.event(key(KeyCode::Left), &(1, true)),
            EventResult::Emit(Msg::Open(1, false))
        );
        assert_eq!(
            d.event(key(KeyCode::Down), &(1, false)),
            EventResult::Emit(Msg::Focus(4))
        );
    }
    #[test]
    fn a_fold_between_press_and_release_cannot_select_another_row() {
        let mut d = Driver::new(14, 6);
        let render =
            |c: &mut DeclareCtx<'_, State, Msg>| c.component("t", tree(), Rect::new(2, 1, 11, 4));
        d.render(&(1, true), render);
        // Press the enabled lib.rs leaf, not the disabled row above it.
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 3), &(1, true));
        d.render(&(1, false), render);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 2), &(1, false)),
            EventResult::Emit(_)
        ));
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 2), &(1, false));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 2), &(1, false)),
            EventResult::Emit(Msg::Pick(4))
        );
    }
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "Tree item values must be unique")]
    fn disabled_branches_cannot_hide_a_duplicate_key() {
        let mut d: Driver<(), ()> = Driver::new(12, 3);
        d.render(&(), |c| {
            c.component(
                "t",
                Tree::new([
                    TreeItem::new(1, "Archive")
                        .disabled(true)
                        .children([TreeItem::new(2, "Old")]),
                    TreeItem::new(2, "Live"),
                ]),
                c.area(),
            );
        });
    }

    #[test]
    fn a_cursor_hidden_by_a_fold_acts_from_its_visible_ancestor() {
        let mut d = Driver::new(16, 2);
        d.render(&(4, true), |c| c.component("t", tree(), c.area()));
        assert!(d.row(0).contains("lib.rs"));
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 0), &(4, true));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 0), &(4, true)),
            EventResult::Emit(Msg::Pick(3))
        );
        // The app folds src but leaves its cursor on lib.rs, as it may: src
        // stands in for it, as in an editor's file tree, instead of the
        // keyboard losing its place.
        assert_eq!(
            d.event(key(KeyCode::Enter), &(3, false)),
            EventResult::Emit(Msg::Open(1, true))
        );
        assert_eq!(
            d.event(key(KeyCode::Down), &(3, false)),
            EventResult::Emit(Msg::Focus(4))
        );
        let items = [TreeItem::new(1, "src").children([TreeItem::new(3, "lib.rs")])];
        let style = TreeStyle::fallback();
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 1));
        TreeWidget::new(&items, |_| false)
            .focused_item(Some(&3))
            .focused(true)
            .render(buf.area, &mut buf);
        assert_eq!(buf[(2, 0)].bg, style.focused_row_background);
    }

    #[test]
    fn paint_item_draws_file_browser_icons_after_the_tree_marker() {
        let mut d = Driver::new(18, 4);
        d.render(&(1, true), |c| {
            let icons = tree().paint_item(|_, row: TreeItemState<'_, u8>| {
                let icon = match (row.branch, row.open) {
                    (true, true) => "[-]",
                    (true, false) => "[+]",
                    (false, _) => "-",
                };
                format!("{icon} {} {}", row.label, row.depth)
            });
            c.component("t", icons, c.area());
        });
        assert_eq!(d.row(0).trim_end(), "▾ [-] src 0");
        assert_eq!(d.row(1).trim_end(), "  ○ - target 1");
        // Unstyled text inherits the row colors; explicit colors survive.
        let items = [TreeItem::new(1, "lib.rs")];
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 1));
        TreeWidget::new(&items, |_| false)
            .focused_item(Some(&1))
            .focused(true)
            .paint_item(|row| {
                Line::from(vec![
                    Span::styled("$", Style::default().fg(Color::Red)),
                    Span::raw(row.label.to_owned()),
                ])
            })
            .render(buf.area, &mut buf);
        assert_eq!(buf[(2, 0)].fg, Color::Red);
        assert_eq!(buf[(3, 0)].fg, TreeStyle::fallback().focused_foreground);
    }

    /// The column fits the widest marker in use, leaf markers included.
    #[test]
    fn a_wide_leaf_marker_widens_the_column() {
        let items = [
            TreeItem::new(1, "src").children([TreeItem::new(2, "lib.rs")]),
            TreeItem::new(3, "README.md"),
        ];
        let mut buf = Buffer::empty(Rect::new(0, 0, 16, 3));
        TreeWidget::new(&items, |_| true)
            .selected_marker("[x]")
            .unselected_marker("[ ]")
            .selected_item(Some(&2))
            .render(buf.area, &mut buf);
        let row = |y| (0..16).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert_eq!(row(0).trim_end(), "▾   src");
        assert_eq!(row(1).trim_end(), "  [x] lib.rs");
        assert_eq!(row(2).trim_end(), "[ ] README.md");
    }

    #[test]
    fn a_plain_ratatui_caller_can_keep_the_cursor_on_screen() {
        let items = [
            TreeItem::new(0, "src").children((1..=9).map(|i| TreeItem::new(i, format!("f{i}"))))
        ];
        let tree = TreeWidget::new(&items, |_| true);
        let at = tree.position_of(&9);
        let first = crate::linear_nav::cursor_visible_offset(tree.len(), 3, 0, at);
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 3));
        tree.first_item(first)
            .focused_item(Some(&9))
            .focused(true)
            .render(buf.area, &mut buf);
        assert_eq!((at, first), (Some(9), 7));
        assert_eq!(buf[(4, 2)].symbol(), "f");
        assert_eq!(buf[(4, 2)].bg, TreeStyle::fallback().focused_row_background);
        // Folded, the same key scrolls its ancestor into view instead.
        assert_eq!(TreeWidget::new(&items, |_| false).position_of(&9), Some(0));
    }

    /// Every field, by name: a field added to one style and not the other
    /// stops this compiling rather than slipping past a partial comparison.
    fn as_list_style(style: TreeStyle) -> crate::ListStyle {
        let TreeStyle {
            foreground,
            background,
            focused_background,
            hovered_background,
            selected_foreground,
            focused_foreground,
            focused_row_background,
            selected_focused_foreground,
            selected_focused_background,
            selected_marker,
            unselected_marker,
            disabled_foreground,
            disabled_background,
        } = style;
        crate::ListStyle {
            foreground,
            background,
            focused_background,
            hovered_background,
            selected_foreground,
            focused_foreground,
            focused_row_background,
            selected_focused_foreground,
            selected_focused_background,
            selected_marker,
            unselected_marker,
            disabled_foreground,
            disabled_background,
        }
    }

    #[test]
    fn every_tree_color_is_the_list_color() {
        assert_eq!(
            as_list_style(TreeStyle::fallback()),
            crate::ListStyle::fallback()
        );
        for theme in Theme::presets() {
            assert_eq!(
                as_list_style(TreeStyle::from_theme(theme)),
                crate::ListStyle::from_theme(theme),
                "{}",
                theme.name
            );
        }
    }

    #[test]
    fn selected_rows_resolve_exactly_like_list_rows() {
        // Distinct colors show the cursor+selected row is not the plain cursor row.
        let style = TreeStyle {
            selected_focused_foreground: Color::Yellow,
            selected_focused_background: Color::Blue,
            unselected_marker: Color::Magenta,
            ..TreeStyle::fallback()
        };
        let items = [TreeItem::new(1, "lib.rs"), TreeItem::new(2, "README.md")];
        let paint = |focused| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 8, 2));
            TreeWidget::new(&items, |_| false)
                .focused_item(Some(&1))
                .selected_item(Some(&1))
                .focused(focused)
                .style(style)
                .render(buf.area, &mut buf);
            buf
        };
        let buf = paint(true);
        assert_eq!(
            (buf[(2, 0)].fg, buf[(2, 0)].bg),
            (Color::Yellow, Color::Blue)
        );
        assert_eq!(buf[(0, 0)].fg, Color::Yellow, "the row's own text color");
        assert_eq!(buf[(0, 1)].fg, Color::Magenta);
        assert_eq!(paint(false)[(0, 0)].fg, style.selected_marker);
    }

    /// Markers say "this is a choice", so a tree with nothing to choose shows
    /// none, as a List without a selection binding does.
    #[test]
    fn leaves_show_radio_markers_only_when_selection_is_bound() {
        let browse = || {
            Tree::new([TreeItem::new(1, "lib.rs")])
                .item_focus(|s: &State| Some(s.0), |v, _| Msg::Focus(v))
        };
        let mut d = Driver::new(10, 1);
        d.render(&(1, false), |c| c.component("t", browse(), c.area()));
        assert_eq!(d.row(0).trim_end(), "  lib.rs");
        d.render(&(1, false), |c| {
            c.component("t", browse().selection(|_| None, Msg::Pick), c.area());
        });
        let radio = MarkerGlyphs::radio();
        assert_eq!(d.row(0).trim_end(), format!("{} lib.rs", radio.unselected));
    }

    /// A disabled row is dead content: its press is consumed so it cannot
    /// focus the tree, and its click bubbles, exactly as on a List row.
    #[test]
    fn a_click_on_a_disabled_row_bubbles_like_a_list_row() {
        let mut d = Driver::new(14, 4);
        d.render(&(1, true), |c| c.component("t", tree(), c.area()));
        assert_eq!(
            d.event(mouse(MouseKind::Down(MouseButton::Left), 4, 1), &(1, true)),
            EventResult::Consumed
        );
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 4, 1), &(1, true)),
            EventResult::Ignored
        );
        // A click with no press recorded, as an injected one is, too.
        assert_eq!(
            d.event(mouse(MouseKind::Click(MouseButton::Left), 4, 1), &(1, true)),
            EventResult::Ignored
        );
    }

    #[test]
    fn disabled_tree_leaves_keys_to_the_host() {
        let mut d = Driver::new(10, 2);
        d.render(&(1, true), |c| {
            c.component("t", tree().disabled(true), c.area());
        });
        assert_eq!(
            d.event(key(KeyCode::Right), &(1, true)),
            EventResult::Ignored
        );
    }
    #[test]
    fn clipped_widget_keeps_the_marker_and_never_spills() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 6, 2));
        let items = [TreeItem::new(1, "A").children([TreeItem::new(2, "文件")])];
        TreeWidget::new(&items, |_| true)
            .selected_item(Some(&2))
            .first_item(1)
            .render(Rect::new(1, 1, 3, 1), &mut buf);
        assert_eq!(buf[(1, 1)].symbol(), "●");
        assert_eq!(buf[(4, 1)], ratatui::buffer::Cell::default());
    }

    /// Bound scroll works as List's does: a cursor move reports where the view
    /// lands, so the app can store both at once, and the wheel reports a view
    /// the cursor may have left.
    #[test]
    fn a_bound_offset_follows_the_cursor_and_the_wheel() {
        #[derive(Debug, PartialEq)]
        enum Moved {
            Focus(u8, usize),
            Scroll(usize),
        }
        // The cursor, whether the branch is open, and the offset.
        type State = (u8, bool, usize);
        let mut d = Driver::new(12, 3);
        let draw = |c: &mut DeclareCtx<'_, State, Moved>| {
            let files = Tree::new([
                TreeItem::new(1, "src").children((2..=5).map(|n| TreeItem::new(n, "file"))),
                TreeItem::new(6, "last"),
            ])
            .item_focus(|s: &State| Some(s.0), Moved::Focus)
            .expanded(|s, _| s.1, |_, _| Moved::Scroll(99))
            .scroll(|s| s.2, Moved::Scroll);
            c.component("t", files, c.area());
        };
        let wheel = |direction| mouse(MouseKind::Scroll(direction), 2, 0);

        d.render(&(3, true, 0), draw);
        // Two keys before a redraw build on the offset the app stored.
        assert_eq!(
            d.event(key(KeyCode::Down), &(3, true, 0)),
            EventResult::Emit(Moved::Focus(4, 1))
        );
        assert_eq!(
            d.event(key(KeyCode::Down), &(4, true, 1)),
            EventResult::Emit(Moved::Focus(5, 2))
        );
        // Left jumps to the parent, above the view.
        d.render(&(5, true, 2), draw);
        assert_eq!(
            d.event(key(KeyCode::Left), &(5, true, 2)),
            EventResult::Emit(Moved::Focus(1, 0))
        );
        assert_eq!(
            d.event(wheel(ScrollDirection::Down), &(1, true, 0)),
            EventResult::Emit(Moved::Scroll(3)),
            "the wheel builds on the painted offset and stops at the end"
        );

        // A fold leaves the app's offset past the end; the tree still fills.
        d.render(&(1, false, 3), draw);
        assert!(d.row(0).contains("src"), "{}", d.row(0));
        assert!(d.row(1).contains("last"), "{}", d.row(1));
    }

    /// Custom markers widen the one marker column, so labels stay lined up
    /// whatever a row shows, and the whole disclosure marker is the target.
    #[test]
    fn custom_markers_line_labels_up_and_stay_clickable() {
        let mut d = Driver::new(16, 5);
        let state = (3, true);
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            let files = tree()
                .select_branches(true)
                .open_marker("[-]")
                .closed_marker("+")
                .selected_marker("*")
                .unselected_marker("·");
            c.component("t", files, Rect::new(1, 0, 15, 5));
        };
        d.render(&state, draw);
        assert_eq!(d.row(0).trim_end(), " [-] src");
        assert_eq!(d.row(2).trim_end(), "   ·   lib.rs");
        assert_eq!(d.row(3).trim_end(), " ·   README.md");
        for (column, message) in [
            (1, Msg::Open(1, false)),
            (3, Msg::Open(1, false)),
            (4, Msg::Pick(1)),
        ] {
            d.event(mouse(MouseKind::Down(MouseButton::Left), column, 0), &state);
            assert_eq!(
                d.event(mouse(MouseKind::Up(MouseButton::Left), column, 0), &state),
                EventResult::Emit(message),
                "column {column}"
            );
        }
        d.render(&(1, false), draw);
        assert_eq!(d.row(0).trim_end(), " +   src");
    }
}
