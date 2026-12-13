//! A menu button and its cascading action panel.

use std::{fmt, rc::Rc};

use crate::{
    Theme,
    geometry::fixed_height,
    linear_nav::{self, Axis, NavOutcome},
    list_core::PressedItem,
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, MouseButton, MouseKind,
        PaintCtx, PointerShape, PopupOptions, ScopeOptions,
    },
    text_width::display_width_u16,
    theme::resolve_style,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Clear, Widget},
};

/// A leaf invokes an action. A branch opens another column instead.
#[derive(Debug, Clone)]
pub struct MenuItem<T> {
    value: T,
    label: String,
    hint: String,
    children: Option<Vec<Self>>,
    disabled: bool,
}

impl<T> MenuItem<T> {
    /// Use a unique value for each action and each submenu.
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value,
            label: label.into(),
            hint: String::new(),
            children: None,
            disabled: false,
        }
    }
    /// Right-aligned shortcut text. The application handles the shortcut.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
    /// Turn the row into a submenu. An empty submenu is unavailable.
    #[must_use]
    pub fn submenu(mut self, items: impl IntoIterator<Item = Self>) -> Self {
        self.children = Some(items.into_iter().collect());
        self
    }
    /// Skip this action and its descendants.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    fn enabled(&self) -> bool {
        !self.disabled
            && self
                .children
                .as_ref()
                .is_none_or(|items| items.iter().any(Self::enabled))
    }
}

/// Styles for the trigger, panel and its actions.
#[derive(Debug, Clone, Copy)]
pub struct MenuStyle {
    /// Panel fill and normal action text.
    pub panel: Style,
    /// Closed trigger and open ancestors.
    pub trigger: Style,
    /// Focused trigger or current action.
    pub cursor: Style,
    /// Unavailable actions and shortcut hints.
    pub muted: Style,
    /// Panel outline.
    pub border: Style,
}
impl MenuStyle {
    /// Derive the panel from the theme's surface.
    #[must_use]
    pub fn from_theme(t: &Theme) -> Self {
        let panel = Style::default().fg(t.foreground).bg(t.surface);
        Self {
            panel,
            trigger: panel.bg(t.secondary).fg(t.secondary_foreground),
            cursor: panel.bg(t.primary).fg(t.primary_foreground),
            muted: panel.fg(t.muted_foreground),
            border: panel.fg(t.border),
        }
    }
}

// Each column is determined entirely by the active key. A reordered menu
// cannot silently redirect Enter to the old row number.
#[derive(Debug)]
struct Level<'a, T> {
    items: &'a [MenuItem<T>],
    current: usize,
}

fn path<'a, T: PartialEq>(items: &'a [MenuItem<T>], key: &T) -> Vec<Level<'a, T>> {
    fn find<'a, T: PartialEq>(
        items: &'a [MenuItem<T>],
        key: &T,
        out: &mut Vec<Level<'a, T>>,
    ) -> bool {
        for (current, item) in items.iter().enumerate().filter(|(_, item)| item.enabled()) {
            if &item.value == key
                || item
                    .children
                    .as_ref()
                    .is_some_and(|children| find(children, key, out))
            {
                out.push(Level { items, current });
                return true;
            }
        }
        false
    }
    let mut out = Vec::new();
    find(items, key, &mut out);
    out.reverse();
    out
}

#[derive(Debug)]
struct Column<'a, T> {
    area: Rect,
    level: &'a Level<'a, T>,
    offset: usize,
    parent: Option<&'a MenuItem<T>>,
    deepest: bool,
}

/// Paint just the open panel, without the button or popup policy. The active
/// key determines which submenus are visible. A stale key paints nothing.
#[derive(Debug)]
#[must_use]
pub struct MenuWidget<'a, T> {
    levels: Vec<Level<'a, T>>,
    style: MenuStyle,
    hover: Option<Position>,
}

impl<'a, T: PartialEq> MenuWidget<'a, T> {
    /// Show the path leading to `cursor`, keeping the deepest columns when
    /// the area is too narrow for the entire path.
    pub fn new(items: &'a [MenuItem<T>], cursor: &T) -> Self {
        Self {
            levels: path(items, cursor),
            style: MenuStyle::from_theme(&Theme::default_dark()),
            hover: None,
        }
    }
    /// Override the default dark panel style.
    pub fn style(mut self, style: MenuStyle) -> Self {
        self.style = style;
        self
    }
    fn width(&self) -> u16 {
        self.levels
            .iter()
            .flat_map(|l| l.items)
            .map(|item| {
                display_width_u16(&item.label)
                    .saturating_add(display_width_u16(&item.hint))
                    .saturating_add(6)
            })
            .max()
            .unwrap_or(0)
            .max(14)
    }
    fn count(&self, available: u16) -> usize {
        self.levels
            .len()
            .min(usize::from((available / self.width()).max(1)))
    }
    fn placement(&self, trigger: Rect, bounds: Rect) -> Option<Rect> {
        let count = self.count(bounds.width);
        if count == 0 || bounds.width < 3 {
            return None;
        }
        let width = self
            .width()
            .saturating_mul(u16::try_from(count).ok()?)
            .min(bounds.width);
        let above = trigger.y.saturating_sub(bounds.y);
        let below = bounds.bottom().saturating_sub(trigger.bottom());
        let desired = self
            .levels
            .iter()
            .rev()
            .take(count)
            .map(|l| l.items.len())
            .max()?;
        let desired = u16::try_from(desired).unwrap_or(u16::MAX).saturating_add(2);
        let height = desired.min(above.max(below));
        if height < 3 {
            return None;
        }
        let y = if below >= height {
            trigger.bottom()
        } else {
            trigger.y - height
        };
        Some(Rect::new(
            trigger.x.clamp(bounds.x, bounds.right() - width),
            y,
            width,
            height,
        ))
    }
    fn columns(&self, area: Rect) -> impl Iterator<Item = Column<'_, T>> {
        let count = self.count(area.width);
        let first = self.levels.len() - count;
        let width = area.width.min(self.width());
        self.levels
            .iter()
            .enumerate()
            .skip(first)
            .zip(0_u16..)
            .map(move |((i, level), x)| {
                let parent = i
                    .checked_sub(1)
                    .map(|j| &self.levels[j].items[self.levels[j].current]);
                let offset = linear_nav::cursor_visible_offset(
                    level.items.len(),
                    usize::from(area.height.saturating_sub(2)),
                    0,
                    Some(level.current),
                );
                Column {
                    area: Rect::new(area.x + x * width, area.y, width, area.height),
                    level,
                    offset,
                    parent,
                    deepest: i + 1 == self.levels.len(),
                }
            })
    }
    fn hit(&self, area: Rect, pos: Position) -> Option<(&MenuItem<T>, bool)> {
        let col = self.columns(area).find(|c| c.area.contains(pos))?;
        if pos.y == area.y {
            return col.parent.map(|p| (p, true));
        }
        if !Block::bordered().inner(col.area).contains(pos) {
            return None;
        }
        let item = col
            .level
            .items
            .get(col.offset + usize::from(pos.y - area.y - 1))?;
        item.enabled().then_some((item, false))
    }
}

impl<T: PartialEq> Widget for MenuWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let style = self.style;
        for col in self.columns(area) {
            Clear.render(col.area, buf);
            let mut block = Block::bordered()
                .style(style.panel)
                .border_style(style.border);
            if let Some(parent) = col.parent {
                block = block.title(Span::styled(format!(" < {} ", parent.label), style.panel));
            }
            let inner = block.inner(col.area);
            block.render(col.area, buf);
            for (row, (i, item)) in inner
                .rows()
                .zip(col.level.items.iter().enumerate().skip(col.offset))
            {
                let active = i == col.level.current;
                let hovered = self.hover.is_some_and(|p| row.contains(p));
                let color = if !item.enabled() {
                    style.muted
                } else if active && col.deepest {
                    style.cursor
                } else if active || hovered {
                    style.trigger
                } else {
                    style.panel
                };
                buf.set_style(row, color);
                let hint = if item.children.is_none() {
                    item.hint.as_str()
                } else {
                    ">"
                };
                let reserve = display_width_u16(hint).saturating_add(2);
                let show = reserve < row.width
                    && (item.children.is_some()
                        || display_width_u16(&item.label).saturating_add(reserve) < row.width);
                let mut label = row;
                if show {
                    label.width -= reserve;
                    let mut right = row;
                    right.width -= 1;
                    Line::styled(
                        hint,
                        if active || hovered {
                            color
                        } else {
                            style.muted
                        },
                    )
                    .right_aligned()
                    .render(right, buf);
                }
                if label.width > 1 {
                    label.x += 1;
                    label.width -= 1;
                }
                Span::raw(&item.label).render(label, buf);
            }
        }
    }
}

type ReadFn<S, T> = Rc<dyn Fn(&S) -> Option<T>>;
type ChangeFn<T, M> = Rc<dyn Fn(Option<T>) -> M>;
type StyleFn = Box<dyn Fn(&Theme) -> MenuStyle>;

/// A one-row menu button. `None` closes the menu; `Some(key)` highlights
/// that entry and opens its ancestors. Committing a leaf emits only the
/// action: clear the cursor in the same update. Keys must be unique.
///
/// ```
/// use ratcn::{Menu, MenuItem};
/// # enum Msg { Cursor(Option<u8>), Run(u8) }
/// let menu = Menu::new("File", [
///     MenuItem::new(1, "Export").submenu([MenuItem::new(2, "CSV")]),
/// ]).item_focus(|s: &Option<u8>| *s, Msg::Cursor).on_select(Msg::Run);
/// ```
pub struct Menu<T, S, M> {
    label: String,
    items: Rc<[MenuItem<T>]>,
    binding: Option<(ReadFn<S, T>, ChangeFn<T, M>)>,
    select: Option<Rc<dyn Fn(T) -> M>>,
    style: Option<StyleFn>,
    disabled: bool,
    page_size: usize,
}
impl<T: fmt::Debug, S, M> fmt::Debug for Menu<T, S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Menu")
            .field("label", &self.label)
            .field("items", &self.items)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}
impl<T, S, M> Menu<T, S, M> {
    /// Both bindings are required for interaction.
    pub fn new(label: impl Into<String>, items: impl IntoIterator<Item = MenuItem<T>>) -> Self {
        Self {
            label: label.into(),
            items: items.into_iter().collect(),
            binding: None,
            select: None,
            style: None,
            disabled: false,
            page_size: 1,
        }
    }
    /// Bind the active row and open path as a single optional value.
    #[must_use]
    pub fn item_focus(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_change: impl Fn(Option<T>) -> M + 'static,
    ) -> Self {
        self.binding = Some((Rc::new(read), Rc::new(on_change)));
        self
    }
    /// Invoke an enabled leaf, never its parent.
    #[must_use]
    pub fn on_select(mut self, on_select: impl Fn(T) -> M + 'static) -> Self {
        self.select = Some(Rc::new(on_select));
        self
    }
    /// Disable the trigger and suppress any open panel.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Override trigger and panel colors together.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> MenuStyle + 'static) -> Self {
        self.style = Some(Box::new(style));
        self
    }
    fn active(&self) -> bool {
        !self.disabled
            && self.binding.is_some()
            && self.select.is_some()
            && self.items.iter().any(MenuItem::enabled)
    }
}

fn activate<T: Clone, M>(
    item: &MenuItem<T>,
    change: &dyn Fn(Option<T>) -> M,
    select: &dyn Fn(T) -> M,
) -> M {
    if let Some(child) = item
        .children
        .as_ref()
        .and_then(|items| items.iter().find(|c| c.enabled()))
    {
        change(Some(child.value.clone()))
    } else {
        select(item.value.clone())
    }
}

#[cfg(debug_assertions)]
fn assert_unique<T: PartialEq>(items: &[MenuItem<T>]) {
    fn keys<'a, T>(items: &'a [MenuItem<T>], out: &mut Vec<&'a T>) {
        for item in items {
            out.push(&item.value);
            if let Some(children) = &item.children {
                keys(children, out);
            }
        }
    }
    let mut all = Vec::new();
    keys(items, &mut all);
    crate::list_core::assert_unique_values(all, "Menu");
}

impl<T: Clone + PartialEq + 'static, S: 'static, M: 'static> Component<S, M> for Menu<T, S, M> {
    fn scope_options(&self, _: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(self.active())
    }
    fn interaction_area(&self, area: Rect, _: &S) -> Rect {
        fixed_height(area, 1)
    }
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        #[cfg(debug_assertions)]
        assert_unique(&self.items);
        let trigger = fixed_height(ctx.area(), 1);
        let bounds = ctx.frame_area();
        let room = trigger
            .y
            .saturating_sub(bounds.y)
            .max(bounds.bottom().saturating_sub(trigger.bottom()));
        // Never allow an invisible action if the terminal shrinks mid-menu.
        if trigger.is_empty() || room < 3 || bounds.width < 3 {
            self.page_size = 0;
            return;
        }
        if !self.active() {
            return;
        }
        let (Some((read, change)), Some(select)) = (&self.binding, &self.select) else {
            return;
        };
        let Some(key) = read(ctx.state()) else {
            return;
        };
        let widget = MenuWidget::new(&self.items, &key);
        let Some(area) = widget.placement(trigger, bounds) else {
            return;
        };
        self.page_size = usize::from(area.height - 2);
        let dismiss = Rc::clone(change);
        let panel = Panel {
            items: Rc::clone(&self.items),
            key,
            read: Rc::clone(read),
            change: Rc::clone(change),
            select: Rc::clone(select),
            style: resolve_style(self.style.as_deref(), ctx.theme, MenuStyle::from_theme),
        };
        ctx.popup(
            "panel",
            area,
            PopupOptions::default().on_dismiss(move || dismiss(None)),
            move |ctx| {
                ctx.component("actions", panel, ctx.area());
            },
        );
    }
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let style = resolve_style(self.style.as_deref(), ctx.theme, MenuStyle::from_theme);
        let color = if !self.active() {
            style.muted
        } else if ctx.focused() || ctx.hovered() {
            style.cursor
        } else {
            style.trigger
        };
        if self.active() && ctx.hovered() {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        ctx.widget(
            Block::default()
                .style(color)
                .title(format!(" {} ▾ ", self.label)),
            fixed_height(ctx.area(), 1),
        );
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        if !self.active() {
            return EventResult::Ignored;
        }
        let (Some((read, change)), Some(select)) = (&self.binding, &self.select) else {
            return EventResult::Ignored;
        };
        if self.page_size == 0 {
            return if matches!(event, Event::Key(key) if key.code == KeyCode::Esc && !key.modifiers.any())
                && read(state).is_some()
            {
                EventResult::Emit(change(None))
            } else {
                EventResult::Ignored
            };
        }
        let levels = read(state).map_or_else(Vec::new, |v| path(&self.items, &v));
        let open = || {
            self.items
                .iter()
                .find(|i| i.enabled())
                .map(|i| i.value.clone())
        };
        let set = |v| EventResult::Emit(change(v));
        let key = match event {
            Event::Mouse(m) if m.kind == MouseKind::Down(MouseButton::Left) => {
                // The outside press dismisses the popup before Click arrives.
                PressedItem::press(ctx, Some(levels.is_empty()));
                return EventResult::Ignored;
            }
            Event::Mouse(m) if m.kind == MouseKind::Click(MouseButton::Left) => {
                return if PressedItem::releases_on(ctx, Some(&true)) {
                    set(open())
                } else {
                    EventResult::Consumed
                };
            }
            Event::Key(key) => *key,
            _ => return EventResult::Ignored,
        };
        let Some(level) = levels.last() else {
            return if linear_nav::is_step_key(key, Axis::Vertical)
                || (!key.modifiers.any() && matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')))
            {
                set(open())
            } else {
                EventResult::Ignored
            };
        };
        if key.traversal_step().is_some() {
            return set(None);
        }
        let current = &level.items[level.current];
        if let Some(nav) = linear_nav::nav_key_target(
            key,
            Axis::Vertical,
            level.items.len(),
            Some(level.current),
            self.page_size,
            |i| !level.items[i].enabled(),
        ) {
            return match nav {
                NavOutcome::Stay => EventResult::Consumed,
                NavOutcome::Move(i) => set(Some(level.items[i].value.clone())),
            };
        }
        if key.modifiers.any() {
            return EventResult::Ignored;
        }
        match key.code {
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc => set(levels
                .iter()
                .rev()
                .nth(1)
                .map(|l| l.items[l.current].value.clone())),
            KeyCode::Right | KeyCode::Char('l') if current.children.is_none() => {
                EventResult::Consumed
            }
            KeyCode::Right | KeyCode::Char('l' | ' ') | KeyCode::Enter => {
                EventResult::Emit(activate(current, &**change, &**select))
            }
            _ => EventResult::Ignored,
        }
    }
}

// The popup takes pointer events only. Keyboard focus stays with the button.
struct Panel<T, S, M> {
    items: Rc<[MenuItem<T>]>,
    read: ReadFn<S, T>,
    key: T,
    change: ChangeFn<T, M>,
    select: Rc<dyn Fn(T) -> M>,
    style: MenuStyle,
}
impl<T: Clone + PartialEq + 'static, S, M> Component<S, M> for Panel<T, S, M> {
    fn declare(&mut self, _: &mut DeclareCtx<'_, S, M>) {}
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let mut panel = MenuWidget::new(&self.items, &self.key).style(self.style);
        panel.hover = ctx.hover_position();
        if ctx
            .hover_position()
            .is_some_and(|p| panel.hit(ctx.area(), p).is_some())
        {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        ctx.widget(panel, ctx.area());
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        let Event::Mouse(m) = event else {
            return EventResult::Ignored;
        };
        if (self.read)(state).is_none() {
            return EventResult::Consumed;
        }
        let panel = MenuWidget::new(&self.items, &self.key);
        let hit = panel.hit(ctx.area(), Position::new(m.column, m.row));
        let target = hit.map(|(i, back)| (i.value.clone(), back));
        match m.kind {
            MouseKind::Down(MouseButton::Left) => PressedItem::press(ctx, target),
            MouseKind::Click(MouseButton::Left)
                if PressedItem::releases_on(ctx, target.as_ref()) =>
            {
                if let Some((item, back)) = hit {
                    return EventResult::Emit(if back {
                        (self.change)(Some(item.value.clone()))
                    } else {
                        activate(item, &*self.change, &*self.select)
                    });
                }
            }
            _ => {}
        }
        EventResult::Consumed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Driver, key, mouse};

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Focus(Option<u8>),
        Run(u8),
    }
    fn entries() -> [MenuItem<u8>; 3] {
        [
            MenuItem::new(1, "File").submenu([
                MenuItem::new(2, "Locked").disabled(true),
                MenuItem::new(3, "Share").submenu([MenuItem::new(4, "Email")]),
            ]),
            MenuItem::new(5, "Empty").submenu([]),
            MenuItem::new(6, "Print").hint("P"),
        ]
    }
    fn draw(c: &mut DeclareCtx<'_, Option<u8>, Msg>) {
        c.component(
            "menu",
            Menu::new("More", entries())
                .item_focus(|s: &Option<u8>| *s, Msg::Focus)
                .on_select(Msg::Run),
            Rect::new(2, 1, 10, 1),
        );
    }
    #[test]
    fn rapid_keys_follow_the_live_path_and_never_run_a_branch() {
        let mut d = Driver::new(46, 8);
        d.render(&None, draw);
        for (start, code, end) in [
            (None, KeyCode::Enter, Some(1)),
            (Some(1), KeyCode::Down, Some(6)),
            (Some(1), KeyCode::Right, Some(3)),
            (Some(3), KeyCode::Enter, Some(4)),
            (Some(4), KeyCode::Esc, Some(3)),
            (Some(3), KeyCode::Left, Some(1)),
            (Some(1), KeyCode::Esc, None),
            (Some(4), KeyCode::Tab, None),
        ] {
            assert_eq!(
                d.event(key(code), &start),
                EventResult::Emit(Msg::Focus(end))
            );
        }
        assert_eq!(
            d.event(key(KeyCode::Enter), &Some(4)),
            EventResult::Emit(Msg::Run(4))
        );
        assert_eq!(
            d.event(key(KeyCode::Enter), &Some(2)),
            EventResult::Emit(Msg::Focus(Some(1)))
        );
    }
    #[test]
    fn narrow_popup_shows_deepest_panel_and_clickable_way_back() {
        let mut d = Driver::new(16, 7);
        d.render(&Some(4), draw);
        assert!(d.row(2).contains("Share"));
        assert!(d.row(3).contains("Email"));
        for (row, msg) in [(2, Msg::Focus(Some(3))), (3, Msg::Run(4))] {
            d.event(mouse(MouseKind::Down(MouseButton::Left), 5, row), &Some(4));
            assert_eq!(
                d.event(mouse(MouseKind::Up(MouseButton::Left), 5, row), &Some(4)),
                EventResult::Emit(msg)
            );
        }
    }
    #[test]
    fn outside_press_dismisses_and_a_stale_panel_cannot_commit() {
        let mut d = Driver::new(44, 8);
        d.render(&Some(1), draw);
        assert_eq!(
            d.event(mouse(MouseKind::Down(MouseButton::Left), 30, 4), &Some(1)),
            EventResult::Emit(Msg::Focus(None))
        );
        d.event(mouse(MouseKind::Down(MouseButton::Left), 4, 5), &None);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 4, 5), &None),
            EventResult::Emit(_)
        ));
    }
    #[test]
    fn press_cannot_slide_to_another_action() {
        let mut d = Driver::new(44, 8);
        d.render(&Some(1), draw);
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 3), &Some(1));
        d.render(&Some(6), draw);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 5), &Some(6)),
            EventResult::Emit(_)
        ));
    }
    #[test]
    fn clicking_the_open_trigger_dismisses_without_reopening_on_release() {
        let mut d = Driver::new(42, 8);
        d.render(&Some(3), draw);
        assert_eq!(
            d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 1), &Some(3)),
            EventResult::Emit(Msg::Focus(None))
        );
        d.render(&None, draw);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 1), &None),
            EventResult::Emit(_)
        ));
    }

    #[test]
    fn overflow_and_offsets_keep_every_painted_action_on_its_own_hit_target() {
        let entries = entries();
        let widget = MenuWidget::new(&entries, &4);
        for width in 3..=48 {
            for height in 4..=9 {
                let bounds = Rect::new(4, 2, width, height);
                let trigger = Rect::new(bounds.right() - 2, bounds.bottom() - 1, 2, 1);
                let panel = widget.placement(trigger, bounds).expect("space above");
                assert_eq!(bounds.intersection(panel), panel);
                let mut buf = Buffer::empty(bounds);
                MenuWidget::new(&entries, &4).render(panel, &mut buf);
                let pos = Position::new(panel.right() - 2, panel.y + 1);
                assert_eq!(widget.hit(panel, pos).map(|(i, _)| i.value), Some(4));
                assert!(
                    widget
                        .hit(panel, Position::new(panel.right() - 1, panel.y + 1))
                        .is_none()
                );
            }
        }
    }

    #[test]
    fn no_invisible_activation_after_resize() {
        let mut d = Driver::new(16, 3);
        d.render(&Some(6), draw);
        assert_eq!(d.event(key(KeyCode::Enter), &Some(6)), EventResult::Ignored);
        assert_eq!(
            d.event(key(KeyCode::Esc), &Some(6)),
            EventResult::Emit(Msg::Focus(None))
        );
    }

    #[test]
    fn standalone_panel_keeps_ancestors_and_fits_above_trigger() {
        let items = entries();
        let widget = MenuWidget::new(&items, &4);
        let bounds = Rect::new(5, 2, 43, 9);
        let area = widget.placement(Rect::new(35, 10, 10, 1), bounds).unwrap();
        assert_eq!(area.bottom(), 10);
        assert_eq!(area.right(), bounds.right());
        let mut buf = Buffer::empty(bounds);
        widget.render(area, &mut buf);
        assert_eq!(buf[(area.x + 2, area.y + 1)].symbol(), "F");
        assert_eq!(buf[(area.x + 30, area.y + 1)].symbol(), "E");
    }
}
