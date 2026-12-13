//! A hierarchy with independent expansion, cursor and selection.

use std::sync::Arc;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Span,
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

/// Row styles. The selected marker is visible even on the cursor row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TreeStyle {
    /// Ordinary label.
    pub foreground: Color,
    /// Resting well.
    pub background: Color,
    /// Focused well.
    pub focused_background: Color,
    /// Hovered well.
    pub hovered_background: Color,
    /// Cursor text.
    pub focused_foreground: Color,
    /// Cursor fill.
    pub focused_row_background: Color,
    /// Selected label.
    pub selected_foreground: Color,
    /// Selected marker.
    pub selected_marker: Color,
    /// Unavailable label.
    pub disabled_foreground: Color,
    /// Unavailable row fill.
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
            focused_foreground: Color::Black,
            focused_row_background: Color::Cyan,
            selected_foreground: Color::Reset,
            selected_marker: Color::LightGreen,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
        }
    }

    /// Use the same well and row contrasts as a list.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let away = away_from(theme.background);
        let backdrop = blendable(theme.background, theme.surface);
        let focused_background = dim(theme.field, away, FIELD_FOCUS_SHIFT);
        Self {
            foreground: theme.muted_foreground,
            background: theme.field,
            focused_background,
            hovered_background: dim(theme.field, away, FIELD_HOVER_SHIFT),
            focused_foreground: theme.foreground,
            focused_row_background: dim(focused_background, away, ROW_FOCUS_SHIFT),
            selected_foreground: theme.foreground,
            selected_marker: theme.primary,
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

/// Standalone Ratatui tree. Pass the same expansion predicate as the app uses
/// to navigate. One visible node occupies one terminal row.
#[must_use]
#[derive(Debug)]
pub struct TreeWidget<'a, T> {
    rows: Arc<[Row<T>]>,
    cursor: Option<&'a T>,
    selected: Option<&'a T>,
    offset: usize,
    focused: bool,
    hovered: bool,
    disabled: bool,
    style: TreeStyle,
}

impl<'a, T> TreeWidget<'a, T> {
    /// Project the expanded branches, in display order.
    pub fn new(items: &'a [TreeItem<T>], expanded: impl Fn(&T) -> bool) -> Self {
        Self::from_rows(rows(items, &expanded).into())
    }
    fn from_rows(rows: Arc<[Row<T>]>) -> Self {
        Self {
            rows,
            cursor: None,
            selected: None,
            offset: 0,
            focused: false,
            hovered: false,
            disabled: false,
            style: TreeStyle::fallback(),
        }
    }
    /// Highlight a visible key.
    pub fn focused_item(mut self, value: Option<&'a T>) -> Self {
        self.cursor = value;
        self
    }
    /// Show keyboard focus on the tree.
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
    /// Show pointer hover on the tree.
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }
    /// Mark a committed row independently of focus.
    pub fn selected_item(mut self, value: Option<&'a T>) -> Self {
        self.selected = value;
        self
    }
    /// Skip this many visible nodes.
    pub fn offset(mut self, offset: usize) -> Self {
        self.offset = offset;
        self
    }
    /// Dim the entire tree.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Derive the tree colors from a theme.
    pub fn themed(self, theme: &Theme) -> Self {
        self.style(TreeStyle::from_theme(theme))
    }
    /// Override the tree colors.
    pub fn style(mut self, style: TreeStyle) -> Self {
        self.style = style;
        self
    }
}

impl<T: PartialEq> Widget for TreeWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let s = self.style;
        let background = s.resolve_surface(self.focused, self.hovered, self.disabled);
        let base = Style::default().fg(s.foreground).bg(background);
        buf.set_style(area, base);
        for (mut line, row) in area.rows().zip(self.rows.iter().skip(self.offset)) {
            let selected = self.selected == Some(&row.value);
            let disabled = self.disabled || row.disabled;
            let style = if disabled {
                base.fg(s.disabled_foreground).bg(s.disabled_background)
            } else if (self.focused || self.hovered) && self.cursor == Some(&row.value) {
                base.fg(s.focused_foreground).bg(s.focused_row_background)
            } else if selected {
                base.fg(s.selected_foreground)
            } else {
                base
            };
            buf.set_style(
                line,
                if selected && !disabled {
                    style.add_modifier(Modifier::BOLD)
                } else {
                    style
                },
            );
            let indent = indent(row.depth, line.width);
            line.x += indent;
            line.width -= indent;
            let marker = if row.open {
                "▾"
            } else if row.branch {
                "▸"
            } else if selected {
                "●"
            } else {
                "·"
            };
            let marker_style = if selected && !disabled {
                style.fg(s.selected_marker)
            } else {
                style
            };
            Span::styled(marker, marker_style).render(line, buf);
            if line.width > 2 {
                line.x += 2;
                line.width -= 2;
                Span::raw(row.label.as_ref()).render(line, buf);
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

/// Browse a forest by value. Up and Down visit visible rows. Right expands or
/// descends; Left folds or returns to the parent. Enter, Space and click toggle
/// a branch or commit a leaf. With [`select_branches`](Self::select_branches),
/// Enter and label clicks select branches too. Store the affected key as the cursor too, so a
/// pointer action never leaves the cursor hidden below a folded branch.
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
        let index =
            cursor.and_then(|v| self.declared.iter().position(|row| row.value.as_ref() == v));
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
            .and_then(|v| self.declared.iter().position(|row| *row.value == v));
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
        let widget = TreeWidget::from_rows(Arc::clone(&self.declared))
            .focused_item(cursor.as_ref())
            .focused(ctx.focused())
            .hovered(ctx.hovered())
            .selected_item(selected.as_ref())
            .offset(self.viewport.painted_offset())
            .disabled(self.disabled)
            .style(resolve_style(
                self.style.as_deref(),
                ctx.theme,
                TreeStyle::from_theme,
            ));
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
                let current = rows
                    .iter()
                    .position(|r| Some(r.value.as_ref()) == cursor.as_ref() && !r.disabled);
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
    fn scrolled_click_uses_the_visible_key_and_hidden_cursor_cannot_commit() {
        let mut d = Driver::new(16, 2);
        d.render(&(4, true), |c| c.component("t", tree(), c.area()));
        assert!(d.row(0).contains("Cash"));
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 0), &(4, true));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 0), &(4, true)),
            EventResult::Emit(Msg::Pick(3))
        );
        assert_eq!(
            d.event(key(KeyCode::Enter), &(3, false)),
            EventResult::Ignored
        );
        assert_eq!(
            d.event(key(KeyCode::Down), &(3, false)),
            EventResult::Emit(Msg::Focus(1))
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
        let items = [TreeItem::new(1, "A").children([TreeItem::new(2, "銀行")])];
        TreeWidget::new(&items, |_| true)
            .selected_item(Some(&2))
            .offset(1)
            .render(Rect::new(1, 1, 3, 1), &mut buf);
        assert_eq!(buf[(1, 1)].symbol(), "●");
        assert_eq!(buf[(4, 1)], ratatui::buffer::Cell::default());
    }
}
