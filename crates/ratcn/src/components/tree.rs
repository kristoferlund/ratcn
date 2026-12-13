//! A hierarchy with independent expansion, cursor and selection.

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
        DISABLED_DIM, FIELD_FOCUS_SHIFT, FIELD_HOVER_SHIFT, ROW_FOCUS_SHIFT, away_from, blendable,
        dim,
    },
    linear_nav::{self, Axis, NavOutcome},
    list_core::{PressedItem, RowViewport, WheelHold},
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, MouseButton, MouseKind,
        PaintCtx, PointerShape, ScopeOptions,
    },
    selection_indicator::{self, MarkerColors},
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
    /// Values must be unique across the whole tree, even in different branches.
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
/// [`ListStyle`](crate::ListStyle): a backdrop for rest, focus, hover and
/// disabled, and row colors for the four cursor and selection combinations.
/// Disabled overrides all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeStyle {
    /// Text color of an ordinary row.
    pub foreground: Color,
    /// Backdrop while the tree does not have focus.
    pub background: Color,
    /// Backdrop while the tree has focus.
    pub focused_background: Color,
    /// Backdrop while the tree is hovered. Hover wins over focus.
    pub hovered_background: Color,
    /// Text color of a selected row the cursor is not on.
    pub selected_foreground: Color,
    /// Text color of the cursor row when it is not selected.
    pub focused_foreground: Color,
    /// Fill behind the cursor row when it is not selected.
    pub focused_row_background: Color,
    /// Text color of the cursor row when it is also selected.
    pub selected_focused_foreground: Color,
    /// Fill behind the cursor row when it is also selected.
    pub selected_focused_background: Color,
    /// The `●` marker on a selected leaf.
    pub selected_marker: Color,
    /// The `·` marker on an unselected leaf.
    pub unselected_marker: Color,
    /// Text color of a disabled row, and of its marker.
    pub disabled_foreground: Color,
    /// Fill behind a disabled row.
    pub disabled_background: Color,
}

impl TreeStyle {
    /// Plain ANSI colors for a widget without a theme.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            foreground: Color::Reset,
            background: Color::Reset,
            focused_background: Color::Reset,
            hovered_background: Color::DarkGray,
            selected_foreground: Color::Reset,
            focused_foreground: Color::Black,
            focused_row_background: Color::Cyan,
            selected_focused_foreground: Color::Black,
            selected_focused_background: Color::Cyan,
            selected_marker: Color::LightGreen,
            unselected_marker: Color::DarkGray,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
        }
    }

    /// Derive every color from `theme` exactly as
    /// [`ListStyle::from_theme`](crate::ListStyle::from_theme) does.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let backdrop = blendable(theme.background, theme.surface);
        let away = away_from(theme.background);
        let focused_background = dim(theme.field, away, FIELD_FOCUS_SHIFT);
        let hovered_background = dim(theme.field, away, FIELD_HOVER_SHIFT);
        let focused_row_background = dim(focused_background, away, ROW_FOCUS_SHIFT);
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
            selected_marker: theme.primary,
            unselected_marker: theme.muted_foreground,
            disabled_foreground: dim(theme.muted_foreground, backdrop, DISABLED_DIM),
            disabled_background: dim(theme.field, backdrop, DISABLED_DIM),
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

type WidgetPaintFn<'a, T> = Box<dyn for<'r> Fn(TreeItemState<'r, T>) -> Line<'static> + 'a>;

/// Standalone Ratatui tree. Pass the same expansion predicate as the app uses
/// to navigate. One visible node occupies one terminal row.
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
    /// Project the expanded branches, in display order.
    pub fn new(items: &'a [TreeItem<T>], expanded: impl Fn(&T) -> bool) -> Self {
        Self::from_rows(items, rows(items, &expanded).into())
    }
    fn from_rows(items: &'a [TreeItem<T>], rows: Arc<[Row<T>]>) -> Self {
        Self {
            items,
            rows,
            cursor: None,
            selected: None,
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
    /// The cursor's key. A key hidden by a fold highlights its nearest visible
    /// ancestor. Only shown while [`focused`](Self::focused).
    pub fn focused_item(mut self, value: Option<&'a T>) -> Self {
        self.cursor = value;
        self
    }
    /// Paint as the focused control: the focus backdrop and the cursor row.
    /// [`Tree`] passes focused *or* hovered, and lets
    /// [`hovered`](Self::hovered) pick the backdrop.
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
    /// Paint the hovered backdrop. Hover wins over focus.
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }
    /// Mark a committed row independently of focus.
    pub fn selected_item(mut self, value: Option<&'a T>) -> Self {
        self.selected = value;
        self
    }
    /// The visible row painted at the top of the area. Defaults to 0. The
    /// widget never adjusts it; see [`position_of`](Self::position_of).
    pub const fn first_item(mut self, first_item: usize) -> Self {
        self.first_item = first_item;
        self
    }
    /// Dim the entire tree.
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Derive the tree colors from a theme.
    pub fn themed(self, theme: &Theme) -> Self {
        self.style(TreeStyle::from_theme(theme))
    }
    /// Override the tree colors.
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
        let shown = self.rows.iter().enumerate().skip(self.first_item);
        for (mut line, (index, row)) in area.rows().zip(shown) {
            let selected = self.selected == Some(&row.value);
            let disabled = self.disabled || row.disabled;
            let focused = cursor == Some(index);
            buf.set_style(line, s.resolve_row(focused, selected, disabled, background));
            let indent = indent(row.depth, line.width);
            line.x += indent;
            line.width -= indent;
            let marker = if row.open {
                Span::raw("▾")
            } else if row.branch {
                Span::raw("▸")
            } else {
                let colors = MarkerColors {
                    disabled: s.disabled_foreground,
                    selected: s.selected_marker,
                    unselected: s.unselected_marker,
                };
                Span::styled(
                    if selected { "●" } else { "·" },
                    Style::default().fg(selection_indicator::color(disabled, selected, colors)),
                )
            };
            marker.render(line, buf);
            if line.width > 2 {
                line.x += 2;
                line.width -= 2;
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

fn indent(depth: u16, width: u16) -> u16 {
    depth.saturating_mul(2).min(width.saturating_sub(3))
}

type Binding<S, T, M> = (Box<dyn Fn(&S) -> Option<T>>, Box<dyn Fn(T) -> M>);
type Expansion<S, T, M> = (Box<dyn Fn(&S, &T) -> bool>, Box<dyn Fn(T, bool) -> M>);
type StyleFn = Box<dyn Fn(&Theme) -> TreeStyle>;
type PaintItemFn<S, T> = Box<dyn for<'a> Fn(&S, TreeItemState<'a, T>) -> Line<'static>>;

/// Browse a forest by value. Up and Down visit visible rows. Right expands or
/// descends; Left folds or returns to the parent. Enter, Space and click toggle
/// a branch or commit a leaf. With [`select_branches`](Self::select_branches),
/// Enter and label clicks select branches too. A cursor hidden by a fold acts
/// from its nearest visible ancestor, so folding never strands it.
///
/// ```
/// use ratcn::{Tree, TreeItem};
/// # struct State { cursor: Option<u8>, open: bool }
/// # enum Msg { Focus(u8), Expand(u8,bool) }
/// let tree = Tree::new([TreeItem::new(1, "Assets")
///     .children([TreeItem::new(2, "Cash")])])
///     .item_focus(|s: &State| s.cursor, Msg::Focus)
///     .expanded(|s, _| s.open, Msg::Expand);
/// ```
pub struct Tree<T, S, M> {
    items: Arc<[TreeItem<T>]>,
    cursor: Option<Binding<S, T, M>>,
    selection: Option<Binding<S, T, M>>,
    expansion: Option<Expansion<S, T, M>>,
    select_branches: bool,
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
    /// A tree with all branches closed. Duplicate keys panic in debug builds.
    pub fn new(items: impl IntoIterator<Item = TreeItem<T>>) -> Self {
        Self::from_shared(items.into_iter().collect())
    }
    /// Reuse a hierarchy across declarations.
    #[must_use]
    pub fn from_shared(items: Arc<[TreeItem<T>]>) -> Self {
        Self {
            items,
            cursor: None,
            selection: None,
            expansion: None,
            select_branches: false,
            disabled: false,
            paint_item: None,
            style: None,
            visible: Vec::new(),
            declared: Arc::default(),
            viewport: RowViewport::new(1),
        }
    }
    /// Bind navigation. Without a cursor the tree is pointer-only.
    #[must_use]
    pub fn item_focus(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_change: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.cursor = Some((Box::new(read), Box::new(on_change)));
        self
    }
    /// Bind open branches, using e.g. membership in an app-owned set.
    #[must_use]
    pub fn expanded(
        mut self,
        read: impl Fn(&S, &T) -> bool + 'static,
        on_change: impl Fn(T, bool) -> M + 'static,
    ) -> Self {
        self.expansion = Some((Box::new(read), Box::new(on_change)));
        self
    }
    /// Allow branch selection with Enter or a label click. Space and the
    /// disclosure marker still toggle expansion.
    #[must_use]
    pub const fn select_branches(mut self, enabled: bool) -> Self {
        self.select_branches = enabled;
        self
    }
    /// Read and commit a row by key.
    #[must_use]
    pub fn selection(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_select: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.selection = Some((Box::new(read), Box::new(on_select)));
        self
    }
    /// Skip traversal and ignore events.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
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
    /// Resolve colors at paint time.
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
    fn active(&self) -> bool {
        !self.disabled
            && self.items.iter().any(|node| !node.disabled)
            && (self.cursor.is_some() || self.selection.is_some() || self.expansion.is_some())
    }
}

impl<T: Clone + PartialEq + 'static, S, M> Tree<T, S, M> {
    fn activate(&self, row: &Row<T>, disclosure: bool, state: &S) -> EventResult<M> {
        let value = row.value.as_ref();
        if row.branch && (disclosure || !self.select_branches || self.selection.is_none()) {
            if let Some((_, emit)) = &self.expansion {
                return EventResult::Emit(emit(value.clone(), !self.open(state, value)));
            }
        } else if let Some((_, emit)) = &self.selection {
            return EventResult::Emit(emit(value.clone()));
        }
        match &self.cursor {
            Some((read, emit)) if read(state).as_ref() != Some(value) => {
                EventResult::Emit(emit(value.clone()))
            }
            _ => EventResult::Consumed,
        }
    }

    fn scroll_view(
        &mut self,
        dir: crate::runtime::ScrollDirection,
        cursor: Option<&T>,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        let index = cursor.and_then(|v| visible_position(&self.items, &self.declared, v));
        if self
            .viewport
            .wheel(dir, &self.visible, index, ctx.area(), ctx)
            .is_some()
        {
            EventResult::Consumed
        } else {
            EventResult::Ignored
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
        ScopeOptions::default().focusable(self.active() && self.cursor.is_some())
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
        WheelHold::settle_in(
            ctx,
            &self.visible,
            cursor,
            None,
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
            .selected_item(selected.as_ref())
            .first_item(self.viewport.painted_offset())
            .disabled(self.disabled)
            .style(resolve_style(
                self.style.as_deref(),
                ctx.theme,
                TreeStyle::from_theme,
            ));
        if let Some(paint_item) = &self.paint_item {
            widget = widget.paint_item(move |row| paint_item(state, row));
        }
        if !self.disabled
            && ctx
                .hover_position()
                .and_then(|p| self.viewport.row_at(area, self.visible.len(), p.x, p.y))
                .is_some_and(|i| {
                    let row = &self.declared[i];
                    !row.disabled
                        && ((row.branch && self.expansion.is_some())
                            || ((!row.branch || self.select_branches) && self.selection.is_some()))
                })
        {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        ctx.widget(widget, area);
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        if !self.active() {
            return EventResult::Ignored;
        }
        let cursor = self.cursor.as_ref().and_then(|(read, _)| read(state));
        let focus = |v: &T| match &self.cursor {
            Some((_, emit)) if cursor.as_ref() != Some(v) => EventResult::Emit(emit(v.clone())),
            _ => EventResult::Consumed,
        };
        let area = ctx.area();
        match event {
            Event::Mouse(mouse) => {
                if let MouseKind::Scroll(dir) = mouse.kind {
                    return self.scroll_view(dir, cursor.as_ref(), ctx);
                }
                let hit = self
                    .viewport
                    .row_at(area, self.declared.len(), mouse.column, mouse.row);
                let target = hit
                    .map(|i| &self.declared[i])
                    .filter(|r| !r.disabled)
                    .map(|row| {
                        let disclosure = row.branch
                            && mouse.column == area.x.saturating_add(indent(row.depth, area.width));
                        (Arc::clone(&row.value), disclosure)
                    });
                match mouse.kind {
                    MouseKind::Down(MouseButton::Left) => {
                        let blocked = hit.is_some() && target.is_none();
                        PressedItem::press(ctx, target);
                        if blocked {
                            EventResult::Consumed
                        } else {
                            EventResult::Ignored
                        }
                    }
                    MouseKind::Moved => target.map_or(EventResult::Ignored, |(v, _)| focus(&v)),
                    MouseKind::Click(MouseButton::Left)
                        if PressedItem::releases_on(ctx, target.as_ref()) =>
                    {
                        let live = rows(&self.items, &|v| self.open(state, v));
                        match (target, hit.and_then(|i| live.get(i))) {
                            (Some((value, disclosure)), Some(row)) if value == row.value => {
                                self.activate(row, disclosure, state)
                            }
                            _ => EventResult::Consumed,
                        }
                    }
                    _ => EventResult::Ignored,
                }
            }
            Event::Key(key) if self.cursor.is_some() => {
                let rows = rows(&self.items, &|v| self.open(state, v));
                let disabled = |i: usize| rows[i].disabled;
                let current = cursor
                    .as_ref()
                    .and_then(|v| visible_position(&self.items, &rows, v))
                    .filter(|&i| !rows[i].disabled);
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
                        NavOutcome::Move(i) => focus(&rows[i].value),
                    };
                }
                if key.modifiers.any() {
                    return EventResult::Ignored;
                }
                let Some(i) = current else {
                    return EventResult::Ignored;
                };
                let row = &rows[i];
                match key.code {
                    KeyCode::Enter => self.activate(row, false, state),
                    KeyCode::Char(' ') => self.activate(row, true, state),
                    KeyCode::Left | KeyCode::Char('h') if row.open => {
                        self.activate(row, true, state)
                    }
                    KeyCode::Left | KeyCode::Char('h') => row
                        .parent
                        .map_or(EventResult::Consumed, |p| focus(&rows[p].value)),
                    KeyCode::Right | KeyCode::Char('l') if row.open => rows[i + 1..]
                        .iter()
                        .take_while(|r| r.parent == Some(i))
                        .find(|r| !r.disabled)
                        .map_or(EventResult::Consumed, |c| focus(&c.value)),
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
    use crate::test_support::{Driver, key, mouse};

    #[derive(Debug, PartialEq, Clone)]
    enum Msg {
        Focus(u8),
        Open(u8, bool),
        Pick(u8),
    }
    type State = (u8, bool);
    fn tree() -> Tree<u8, State, Msg> {
        Tree::new([
            TreeItem::new(1, "Bank").children([
                TreeItem::new(2, "Locked").disabled(true),
                TreeItem::new(3, "Cash"),
            ]),
            TreeItem::new(4, "Tax"),
        ])
        .item_focus(|s: &State| Some(s.0), Msg::Focus)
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
                Tree::new([TreeItem::new(1, "Bank").children([])])
                    .item_focus(|s: &State| Some(s.0), Msg::Focus)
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
        let items = [TreeItem::new(1, "Cash")];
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
        assert!(d.row(1).contains("Tax"));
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
    fn a_fold_between_press_and_release_cannot_select_another_account() {
        let mut d = Driver::new(14, 6);
        let render =
            |c: &mut DeclareCtx<'_, State, Msg>| c.component("t", tree(), Rect::new(2, 1, 11, 4));
        d.render(&(1, true), render);
        // Press the enabled Cash leaf, not the disabled row above it.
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
        assert!(d.row(0).contains("Cash"));
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 0), &(4, true));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 0), &(4, true)),
            EventResult::Emit(Msg::Pick(3))
        );
        // The app folds Bank but leaves its cursor on Cash, as it may: Bank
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
        let items = [TreeItem::new(1, "Bank").children([TreeItem::new(3, "Cash")])];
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
        assert_eq!(d.row(0).trim_end(), "▾ [-] Bank 0");
        assert_eq!(d.row(1).trim_end(), "  · - Locked 1");
        // Unstyled text inherits the row colors; explicit colors survive.
        let items = [TreeItem::new(1, "Cash")];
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

    #[test]
    fn selected_rows_resolve_exactly_like_list_rows() {
        for theme in [
            Theme::default_dark(),
            Theme::adaptive(Color::White, Color::Black, None),
            Theme::terminal(),
        ] {
            let (t, l) = (
                TreeStyle::from_theme(&theme),
                crate::ListStyle::from_theme(&theme),
            );
            assert_eq!(
                [
                    t.selected_focused_foreground,
                    t.selected_focused_background,
                    t.unselected_marker
                ],
                [
                    l.selected_focused_foreground,
                    l.selected_focused_background,
                    l.unselected_marker
                ]
            );
            assert_eq!(
                [
                    t.focused_row_background,
                    t.selected_foreground,
                    t.disabled_background
                ],
                [
                    l.focused_row_background,
                    l.selected_foreground,
                    l.disabled_background
                ]
            );
        }
        // Distinct colors show the cursor+selected row is not the plain cursor row.
        let style = TreeStyle {
            selected_focused_foreground: Color::Yellow,
            selected_focused_background: Color::Blue,
            unselected_marker: Color::Magenta,
            ..TreeStyle::fallback()
        };
        let items = [TreeItem::new(1, "Cash"), TreeItem::new(2, "Tax")];
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 2));
        TreeWidget::new(&items, |_| false)
            .focused_item(Some(&1))
            .selected_item(Some(&1))
            .focused(true)
            .style(style)
            .render(buf.area, &mut buf);
        assert_eq!(
            (buf[(2, 0)].fg, buf[(2, 0)].bg),
            (Color::Yellow, Color::Blue)
        );
        assert_eq!(buf[(0, 0)].fg, style.selected_marker);
        assert_eq!(buf[(0, 1)].fg, Color::Magenta);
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
        let items = [TreeItem::new(1, "A").children([TreeItem::new(2, "銀行")])];
        TreeWidget::new(&items, |_| true)
            .selected_item(Some(&2))
            .first_item(1)
            .render(Rect::new(1, 1, 3, 1), &mut buf);
        assert_eq!(buf[(1, 1)].symbol(), "●");
        assert_eq!(buf[(4, 1)], ratatui::buffer::Cell::default());
    }
}
