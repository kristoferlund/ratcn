//! A hierarchy with independent expansion, cursor and selection.

use std::sync::Arc;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::Span,
    widgets::Widget,
};

use crate::{
    ListItem, Theme,
    linear_nav::{self, Axis, NavOutcome},
    list_core::{self, PressedItem, RowViewport, WheelHold},
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, MouseButton, MouseKind,
        PaintCtx, PointerShape, ScopeOptions,
    },
    theme::resolve_style,
};

/// One keyed row. A nonempty set of children turns a leaf into a branch.
#[derive(Clone, Debug)]
pub struct TreeItem<T> {
    item: ListItem<T>,
    children: Vec<Self>,
}

impl<T> TreeItem<T> {
    /// Values must be unique across the whole tree, even in different branches.
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            item: ListItem::new(value, label),
            children: Vec::new(),
        }
    }

    /// The rows to show immediately below this one when expanded.
    #[must_use]
    pub fn children(mut self, children: impl IntoIterator<Item = Self>) -> Self {
        self.children = children.into_iter().collect();
        self
    }

    /// Dim and skip this row. A disabled branch hides its descendants.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.item = self.item.disabled(disabled);
        self
    }
}

/// Row styles. The selected marker is visible even on the cursor row.
#[derive(Clone, Copy, Debug)]
pub struct TreeStyle {
    /// Ordinary row.
    pub row: Style,
    /// Cursor while focused or hovered.
    pub cursor: Style,
    /// Committed leaf.
    pub selected: Style,
    /// Unavailable row.
    pub disabled: Style,
}

impl TreeStyle {
    /// Use the theme's surface and primary highlight.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let row = Style::default().fg(theme.foreground).bg(theme.surface);
        Self {
            row,
            cursor: row.fg(theme.primary_foreground).bg(theme.primary),
            selected: row.fg(theme.primary).add_modifier(Modifier::BOLD),
            disabled: row.fg(theme.muted_foreground),
        }
    }
}

#[derive(Debug)]
struct Row<'a, T> {
    node: &'a TreeItem<T>,
    parent: Option<usize>,
    depth: u16,
    open: bool,
}

fn rows<'a, T>(items: &'a [TreeItem<T>], expanded: &dyn Fn(&T) -> bool) -> Vec<Row<'a, T>> {
    fn visit<'a, T>(
        items: &'a [TreeItem<T>],
        expanded: &dyn Fn(&T) -> bool,
        parent: Option<usize>,
        depth: u16,
        out: &mut Vec<Row<'a, T>>,
    ) {
        for node in items {
            let open = !node.children.is_empty()
                && !node.item.is_disabled()
                && expanded(node.item.value());
            let index = out.len();
            out.push(Row {
                node,
                parent,
                depth,
                open,
            });
            if open {
                visit(
                    &node.children,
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
    rows: Vec<Row<'a, T>>,
    cursor: Option<&'a T>,
    selected: Option<&'a T>,
    offset: usize,
    disabled: bool,
    style: TreeStyle,
}

impl<'a, T> TreeWidget<'a, T> {
    /// Project the expanded branches, in display order.
    pub fn new(items: &'a [TreeItem<T>], expanded: impl Fn(&T) -> bool) -> Self {
        Self {
            rows: rows(items, &expanded),
            cursor: None,
            selected: None,
            offset: 0,
            disabled: false,
            style: TreeStyle::from_theme(&Theme::default_dark()),
        }
    }
    /// Highlight a visible key.
    pub fn focused_item(mut self, value: Option<&'a T>) -> Self {
        self.cursor = value;
        self
    }
    /// Mark a committed leaf independently of focus.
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
    /// Override the default dark style.
    pub fn style(mut self, style: TreeStyle) -> Self {
        self.style = style;
        self
    }
}

impl<T: PartialEq> Widget for TreeWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        buf.set_style(area, self.style.row);
        for (mut line, row) in area.rows().zip(self.rows.iter().skip(self.offset)) {
            let item = &row.node.item;
            let selected = self.selected == Some(item.value());
            let style = if self.disabled || item.is_disabled() {
                self.style.disabled
            } else if self.cursor == Some(item.value()) {
                self.style.cursor
            } else if selected {
                self.style.selected
            } else {
                self.style.row
            };
            buf.set_style(line, style);
            let indent = row
                .depth
                .saturating_mul(2)
                .min(line.width.saturating_sub(3));
            line.x += indent;
            line.width -= indent;
            let marker = if row.open {
                "▾"
            } else if !row.node.children.is_empty() {
                "▸"
            } else if selected {
                "●"
            } else {
                "·"
            };
            Span::raw(marker).render(line, buf);
            if line.width > 2 {
                line.x += 2;
                line.width -= 2;
                Span::raw(item.label()).render(line, buf);
            }
        }
    }
}

type Binding<S, T, M> = (Box<dyn Fn(&S) -> Option<T>>, Box<dyn Fn(T) -> M>);
type Expansion<S, T, M> = (Box<dyn Fn(&S, &T) -> bool>, Box<dyn Fn(T, bool) -> M>);
type StyleFn = Box<dyn Fn(&Theme) -> TreeStyle>;

/// Browse a forest by value. Up and Down visit visible rows. Right expands or
/// descends; Left folds or returns to the parent. Enter, Space and click toggle
/// a branch or commit a leaf. Store the affected key as the cursor too, so a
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
    disabled: bool,
    style: Option<StyleFn>,
    // Pointer targets belong to the declaration, not a later keyboard edit.
    visible: Vec<ListItem<T>>,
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
    pub fn from_shared(items: Arc<[TreeItem<T>]>) -> Self {
        Self {
            items,
            cursor: None,
            selection: None,
            expansion: None,
            disabled: false,
            style: None,
            visible: Vec::new(),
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
    /// Read and commit a leaf by key.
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
        !self.disabled && self.items.iter().any(|node| !node.item.is_disabled())
    }
}

impl<T: Clone + PartialEq + 'static, S, M> Tree<T, S, M> {
    fn scroll_view(
        &mut self,
        dir: crate::runtime::ScrollDirection,
        cursor: Option<&T>,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        let index = cursor.and_then(|v| list_core::index_of(&self.visible, v));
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
            keys.push(node.item.value());
            collect(&node.children, keys);
        }
    }
    let mut keys = Vec::new();
    collect(items, &mut keys);
    list_core::assert_unique_values(keys, "Tree");
}

impl<T: Clone + PartialEq + 'static, S, M> Component<S, M> for Tree<T, S, M> {
    fn scope_options(&self, _: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(self.active() && self.cursor.is_some())
    }
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        #[cfg(debug_assertions)]
        assert_unique(&self.items);
        let state = ctx.state();
        self.visible = rows(&self.items, &|v| self.open(state, v))
            .into_iter()
            .map(|r| {
                ListItem::new(r.node.item.value().clone(), "").disabled(r.node.item.is_disabled())
            })
            .collect();
        let cursor = self
            .cursor
            .as_ref()
            .and_then(|(read, _)| read(state))
            .and_then(|v| list_core::index_of(&self.visible, &v));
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
        let widget = TreeWidget::new(&self.items, |v| self.open(state, v))
            .focused_item(cursor.as_ref().filter(|_| ctx.focused() || ctx.hovered()))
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
                    !self.visible[i].is_disabled()
                        && if widget
                            .rows
                            .get(i)
                            .is_some_and(|row| row.node.children.is_empty())
                        {
                            self.selection.is_some()
                        } else {
                            self.expansion.is_some()
                        }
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
        let toggle = |v: &T| match &self.expansion {
            Some((_, emit)) => EventResult::Emit(emit(v.clone(), !self.open(state, v))),
            None => focus(v),
        };
        let activate = |node: &TreeItem<T>| {
            let v = node.item.value();
            if !node.children.is_empty() {
                toggle(v)
            } else if let Some((_, emit)) = &self.selection {
                EventResult::Emit(emit(v.clone()))
            } else {
                focus(v)
            }
        };
        let area = ctx.area();
        match event {
            Event::Mouse(mouse) => {
                if let MouseKind::Scroll(dir) = mouse.kind {
                    return self.scroll_view(dir, cursor.as_ref(), ctx);
                }
                let hit = self
                    .viewport
                    .row_at(area, self.visible.len(), mouse.column, mouse.row)
                    .map(|i| &self.visible[i]);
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
                    MouseKind::Moved => value.map_or(EventResult::Ignored, focus),
                    MouseKind::Click(MouseButton::Left) if PressedItem::releases_on(ctx, value) => {
                        rows(&self.items, &|v| self.open(state, v))
                            .iter()
                            .find(|r| Some(r.node.item.value()) == value)
                            .map_or(EventResult::Consumed, |r| activate(r.node))
                    }
                    _ => EventResult::Ignored,
                }
            }
            Event::Key(key) if self.cursor.is_some() => {
                let rows = rows(&self.items, &|v| self.open(state, v));
                let disabled = |i: usize| rows[i].node.item.is_disabled();
                let current = rows.iter().position(|r| {
                    Some(r.node.item.value()) == cursor.as_ref() && !r.node.item.is_disabled()
                });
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
                        NavOutcome::Move(i) => focus(rows[i].node.item.value()),
                    };
                }
                if key.modifiers.any() {
                    return EventResult::Ignored;
                }
                let Some(i) = current else {
                    return EventResult::Ignored;
                };
                let row = &rows[i];
                let v = row.node.item.value();
                match key.code {
                    KeyCode::Enter | KeyCode::Char(' ') => activate(row.node),
                    KeyCode::Left | KeyCode::Char('h') if row.open => toggle(v),
                    KeyCode::Left | KeyCode::Char('h') => row
                        .parent
                        .map_or(EventResult::Consumed, |p| focus(rows[p].node.item.value())),
                    KeyCode::Right | KeyCode::Char('l') if row.open => row
                        .node
                        .children
                        .iter()
                        .find(|c| !c.item.is_disabled())
                        .map_or(EventResult::Consumed, |c| focus(c.item.value())),
                    KeyCode::Right | KeyCode::Char('l') if !row.node.children.is_empty() => {
                        toggle(v)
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
