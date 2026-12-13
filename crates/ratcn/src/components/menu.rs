//! A menu button and its cascading action panel.

use std::{fmt, rc::Rc};

use crate::{
    Theme,
    color::{
        DISABLED_DIM, FIELD_FOCUS_SHIFT, FIELD_HOVER_SHIFT, ROW_FOCUS_SHIFT, away_from, blendable,
        dim,
    },
    geometry::fixed_height,
    linear_nav::{self, Axis, NavOutcome},
    list_core::{PressedItem, SCROLL_STEP},
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, MeasuredComponent,
        MouseButton, MouseKind, PaintCtx, PointerShape, PopupOptions, ScopeOptions,
    },
    text_width::display_width_u16,
    theme::resolve_style,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect, Size},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Widget},
};

/// A leaf invokes an action. A branch opens another column instead.
#[derive(Debug, Clone)]
pub struct MenuItem<T> {
    value: Option<T>,
    label: String,
    hint: String,
    children: Option<Vec<Self>>,
    disabled: bool,
    checked: Option<bool>,
    destructive: bool,
}

impl<T> MenuItem<T> {
    /// Use a unique value for each action and each submenu.
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            value: Some(value),
            label: label.into(),
            hint: String::new(),
            children: None,
            disabled: false,
            checked: None,
            destructive: false,
        }
    }
    /// A noninteractive group label. It needs no action key.
    #[must_use]
    pub fn heading(label: impl Into<String>) -> Self {
        Self {
            value: None,
            label: label.into(),
            hint: String::new(),
            children: None,
            disabled: true,
            checked: None,
            destructive: false,
        }
    }
    /// A noninteractive divider between actions.
    #[must_use]
    pub fn separator() -> Self {
        Self::heading("")
    }
    /// Show a marker for an app-owned toggle or radio choice.
    #[must_use]
    pub const fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }
    /// Use the theme's destructive action color.
    #[must_use]
    pub const fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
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
        self.value.is_some()
            && !self.disabled
            && self
                .children
                .as_ref()
                .is_none_or(|items| items.iter().any(Self::enabled))
    }
}

/// Styles for the trigger, panel and its actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuStyle {
    /// Trigger and action text.
    pub foreground: Color,
    /// Trigger and popup fill.
    pub background: Color,
    /// Trigger with keyboard focus; open ancestor rows.
    pub focused_background: Color,
    /// Trigger under the pointer.
    pub hovered_background: Color,
    /// Highlighted action fill.
    pub focused_row_background: Color,
    /// Shortcut hints and group labels.
    pub muted_foreground: Color,
    /// Unavailable action text.
    pub disabled_foreground: Color,
    /// Disabled trigger and action fill.
    pub disabled_background: Color,
    /// Destructive action text.
    pub destructive: Color,
    /// Panel outline.
    pub border: Color,
}
impl MenuStyle {
    /// Plain ANSI colors for a panel without a theme.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            foreground: Color::Reset,
            background: Color::Reset,
            focused_background: Color::DarkGray,
            hovered_background: Color::Blue,
            focused_row_background: Color::Blue,
            muted_foreground: Color::Gray,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
            destructive: Color::LightRed,
            border: Color::Gray,
        }
    }
    /// Resolve trigger and row colors from the theme's field.
    #[must_use]
    pub fn from_theme(t: &Theme) -> Self {
        let away = away_from(t.background);
        let backdrop = blendable(t.background, t.surface);
        let focused_background = dim(t.field, away, FIELD_FOCUS_SHIFT);
        Self {
            foreground: t.foreground,
            background: t.field,
            focused_background,
            hovered_background: dim(t.field, away, FIELD_HOVER_SHIFT),
            focused_row_background: dim(focused_background, away, ROW_FOCUS_SHIFT),
            muted_foreground: t.muted_foreground,
            disabled_foreground: dim(t.muted_foreground, backdrop, DISABLED_DIM),
            disabled_background: dim(t.field, backdrop, DISABLED_DIM),
            destructive: t.destructive,
            border: t.border,
        }
    }
    fn resolve_trigger(self, focused: bool, hovered: bool, disabled: bool) -> Style {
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

// Each column is determined entirely by the active key. A reordered menu
// cannot silently redirect Enter to the old row number.
#[derive(Debug)]
struct Level<'a, T> {
    items: &'a [MenuItem<T>],
    current: usize,
    parent: Option<&'a MenuItem<T>>,
}
impl<T> Level<'_, T> {
    fn width(&self) -> u16 {
        self.items
            .iter()
            .map(|item| {
                display_width_u16(&item.label)
                    .saturating_add(display_width_u16(&item.hint))
                    .saturating_add(if item.checked.is_some() { 8 } else { 6 })
            })
            .max()
            .unwrap_or(0)
            // The back link is part of the column, even when its children
            // have much shorter labels than their parent.
            .max(
                self.parent
                    .map_or(0, |p| display_width_u16(&p.label).saturating_add(6)),
            )
            .max(14)
    }
    fn height(&self) -> u16 {
        u16::try_from(self.items.len())
            .unwrap_or(u16::MAX)
            .saturating_add(2)
    }
}

fn path<'a, T: PartialEq>(items: &'a [MenuItem<T>], key: &T) -> Vec<Level<'a, T>> {
    fn find<'a, T: PartialEq>(
        items: &'a [MenuItem<T>],
        key: &T,
        parent: Option<&'a MenuItem<T>>,
        out: &mut Vec<Level<'a, T>>,
    ) -> bool {
        for (current, item) in items.iter().enumerate().filter(|(_, item)| item.enabled()) {
            if item.value.as_ref() == Some(key)
                || item
                    .children
                    .as_ref()
                    .is_some_and(|children| find(children, key, Some(item), out))
            {
                out.push(Level {
                    items,
                    current,
                    parent,
                });
                return true;
            }
        }
        false
    }
    let mut out = Vec::new();
    find(items, key, None, &mut out);
    out.reverse();
    out
}

#[derive(Debug)]
struct Column<'a, T> {
    area: Rect,
    level: &'a Level<'a, T>,
    offset: usize,
    deepest: bool,
}

/// Paint just the open panel, without the button or popup policy. The active
/// key determines which submenus are visible. A stale key paints nothing.
#[derive(Debug)]
#[must_use]
pub struct MenuWidget<'a, T> {
    levels: Vec<Level<'a, T>>,
    style: MenuStyle,
    offsets: &'a [usize],
}

impl<'a, T: PartialEq> MenuWidget<'a, T> {
    /// Show the path leading to `cursor`, keeping the deepest columns when
    /// the area is too narrow for the entire path.
    pub fn new(items: &'a [MenuItem<T>], cursor: &T) -> Self {
        Self {
            levels: path(items, cursor),
            style: MenuStyle::fallback(),
            offsets: &[],
        }
    }
    /// Take panel colors from a theme.
    pub fn themed(self, theme: &Theme) -> Self {
        self.style(MenuStyle::from_theme(theme))
    }
    /// Override the panel colors.
    pub fn style(mut self, style: MenuStyle) -> Self {
        self.style = style;
        self
    }
    // Fit whole columns, clipping only if the deepest cannot fit on its own.
    fn fit(&self, available: u16) -> (usize, u16) {
        let mut width = 0;
        let mut first = self.levels.len();
        for (i, level) in self.levels.iter().enumerate().rev() {
            let next = level.width();
            if width > 0 && next > available - width {
                break;
            }
            first = i;
            width += next.min(available - width);
        }
        (first, width)
    }
    fn placement(&self, trigger: Rect, bounds: Rect) -> Option<Rect> {
        let (first, width) = self.fit(bounds.width);
        if width < 3 {
            return None;
        }
        let above = trigger.y.saturating_sub(bounds.y);
        let below = bounds.bottom().saturating_sub(trigger.bottom());
        let desired = self.levels.iter().skip(first).map(Level::height).max()?;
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
        let (first, _) = self.fit(area.width);
        let mut x = area.x;
        self.levels
            .iter()
            .enumerate()
            .skip(first)
            .map(move |(i, level)| {
                let width = level.width().min(area.width);
                let rect = Rect::new(x, area.y, width, area.height.min(level.height()));
                x = x.saturating_add(width);
                let offset = self.offsets.get(i).copied().unwrap_or_else(|| {
                    linear_nav::cursor_visible_offset(
                        level.items.len(),
                        usize::from(area.height.saturating_sub(2)),
                        0,
                        Some(level.current),
                    )
                });
                Column {
                    area: rect,
                    level,
                    offset,
                    deepest: i + 1 == self.levels.len(),
                }
            })
    }
    fn hit(&self, area: Rect, pos: Position) -> Option<(&MenuItem<T>, bool)> {
        let col = self.columns(area).find(|c| c.area.contains(pos))?;
        if pos.y == area.y {
            return col.level.parent.map(|p| (p, true));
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
        let panel = style.resolve_trigger(false, false, false);
        let muted = panel.fg(style.muted_foreground);
        for col in self.columns(area) {
            Clear.render(col.area, buf);
            let mut block = Block::bordered()
                .style(panel)
                .border_style(panel.fg(style.border));
            if let Some(parent) = col.level.parent {
                block = block.title(Span::styled(format!(" < {} ", parent.label), panel));
            }
            let inner = block.inner(col.area);
            block.render(col.area, buf);
            for (row, (i, item)) in inner
                .rows()
                .zip(col.level.items.iter().enumerate().skip(col.offset))
            {
                if item.value.is_none() {
                    if item.label.is_empty() {
                        Line::styled("─".repeat(usize::from(row.width)), muted).render(row, buf);
                    } else {
                        Line::styled(format!(" {}", item.label), muted).render(row, buf);
                    }
                    continue;
                }
                let active = i == col.level.current;
                let mut color = style.resolve_trigger(active, false, !item.enabled());
                if active && col.deepest {
                    color = color.bg(style.focused_row_background);
                }
                if item.destructive && item.enabled() {
                    color = color.fg(style.destructive);
                }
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
                        if active || !item.enabled() {
                            color
                        } else {
                            muted
                        },
                    )
                    .right_aligned()
                    .render(right, buf);
                }
                if label.width > 1 {
                    label.x += 1;
                    label.width -= 1;
                }
                if let Some(checked) = item.checked {
                    Span::raw(if checked { "● " } else { "○ " }).render(label, buf);
                    let skip = label.width.min(2);
                    label.x += skip;
                    label.width -= skip;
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
    capacity: usize,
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
            capacity: 0,
        }
    }
    /// Natural trigger width, including padding and the disclosure marker.
    #[must_use]
    pub fn width(&self) -> u16 {
        display_width_u16(&self.label).saturating_add(4)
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
impl<T: Clone + PartialEq + 'static, S: 'static, M: 'static> MeasuredComponent<S, M>
    for Menu<T, S, M>
{
    fn measure(&self) -> Size {
        Size::new(self.width(), 1)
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
        change(child.value.clone())
    } else {
        select(item.value.clone().expect("only enabled actions activate"))
    }
}

#[cfg(debug_assertions)]
fn assert_unique<T: PartialEq>(items: &[MenuItem<T>]) {
    fn keys<'a, T>(items: &'a [MenuItem<T>], out: &mut Vec<&'a T>) {
        for item in items {
            if let Some(key) = &item.value {
                out.push(key);
            }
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
            self.capacity = 0;
            return;
        }
        self.capacity = usize::from(room - 2);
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
        let dismiss = Rc::clone(change);
        let panel = Panel {
            items: Rc::clone(&self.items),
            offsets: Vec::new(),
            parents: Vec::new(),
            trigger,
            bounds,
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
        let color = style.resolve_trigger(ctx.focused(), ctx.hovered(), self.disabled);
        if self.active() && ctx.hovered() {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        let area = fixed_height(ctx.area(), 1);
        ctx.widget(Block::default().style(color), area);
        ctx.widget(Line::styled(format!(" {} ▾ ", self.label), color), area);
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        if !self.active() {
            return EventResult::Ignored;
        }
        let (Some((read, change)), Some(select)) = (&self.binding, &self.select) else {
            return EventResult::Ignored;
        };
        if self.capacity == 0 {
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
                .and_then(|i| i.value.clone())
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
            self.capacity.min(level.items.len()),
            |i| !level.items[i].enabled(),
        ) {
            return match nav {
                NavOutcome::Stay => EventResult::Consumed,
                NavOutcome::Move(i) => set(level.items[i].value.clone()),
            };
        }
        if key.modifiers.any() {
            return EventResult::Ignored;
        }
        match key.code {
            KeyCode::Esc => set(None),
            KeyCode::Left | KeyCode::Char('h') => set(levels
                .iter()
                .rev()
                .nth(1)
                .and_then(|l| l.items[l.current].value.clone())),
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
    trigger: Rect,
    bounds: Rect,
    offsets: Vec<usize>,
    parents: Vec<Option<T>>,
    change: ChangeFn<T, M>,
    select: Rc<dyn Fn(T) -> M>,
    style: MenuStyle,
}
// One hold per column: the wheel can move a viewport independently of the
// cursor. A new highlighted item or changed list releases that column's hold.
#[derive(Clone)]
struct View<T> {
    cursor: Option<T>,
    len: usize,
    offset: usize,
    held: bool,
}

impl<T: Clone + PartialEq + 'static, S, M> Panel<T, S, M> {
    fn hover(&self, item: &MenuItem<T>, panel: &MenuWidget<'_, T>, area: Rect) -> EventResult<M> {
        if self.parents.contains(&item.value) {
            return EventResult::Consumed;
        }
        // Never replace the hovered column under a stationary pointer on a
        // narrow terminal. There a click or Right enters the child instead.
        if let Some(key) = item
            .children
            .as_ref()
            .and_then(|items| items.iter().find(|c| c.enabled()))
            .and_then(|child| child.value.as_ref())
        {
            let next = MenuWidget::new(&self.items, key);
            if let Some(rect) = next.placement(self.trigger, self.bounds)
                && rect.x == area.x
                && rect.y == area.y
                && next.fit(rect.width).0 == panel.fit(area.width).0
            {
                return EventResult::Emit((self.change)(Some(key.clone())));
            }
        }
        if panel
            .levels
            .last()
            .is_some_and(|l| l.items[l.current].value == item.value)
        {
            EventResult::Consumed
        } else {
            EventResult::Emit((self.change)(item.value.clone()))
        }
    }
}
impl<T: Clone + PartialEq + 'static, S, M> Component<S, M> for Panel<T, S, M> {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        let Some(key) = (self.read)(ctx.state()) else {
            return;
        };
        let levels = path(&self.items, &key);
        let capacity = usize::from(ctx.area().height.saturating_sub(2));
        let views = ctx.transient::<Vec<View<T>>>();
        views.truncate(levels.len());
        for (i, level) in levels.iter().enumerate() {
            let len = level.items.len();
            let current = &level.items[level.current].value;
            let previous = views.get(i);
            let held = previous.is_some_and(|v| v.held && v.cursor == *current && v.len == len);
            let offset = linear_nav::cursor_visible_offset(
                len,
                capacity,
                previous.map_or(0, |v| v.offset),
                (!held).then_some(level.current),
            );
            let view = View {
                cursor: current.clone(),
                len,
                offset,
                held,
            };
            if i == views.len() {
                views.push(view);
            } else {
                views[i] = view;
            }
            self.offsets.push(offset);
        }
        self.parents = levels
            .iter()
            .take(levels.len().saturating_sub(1))
            .map(|l| l.items[l.current].value.clone())
            .collect();
    }
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let Some(key) = (self.read)(ctx.state()) else {
            return;
        };
        let mut panel = MenuWidget::new(&self.items, &key).style(self.style);
        panel.offsets = &self.offsets;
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
        let Some(key) = (self.read)(state) else {
            return EventResult::Consumed;
        };
        let mut panel = MenuWidget::new(&self.items, &key);
        // A live path change may have replaced a column in the same rect.
        // Do not run an action from either path until it has been declared.
        if panel.levels.len() != self.offsets.len()
            || panel
                .levels
                .iter()
                .zip(&self.parents)
                .any(|(l, parent)| l.items[l.current].value != *parent)
        {
            return EventResult::Consumed;
        }
        panel.offsets = &self.offsets;
        let area = ctx.area();
        let pos = Position::new(m.column, m.row);
        if let MouseKind::Scroll(dir) = m.kind {
            let first = panel.fit(area.width).0;
            if let Some((index, col)) = panel
                .columns(area)
                .enumerate()
                .find(|(_, col)| col.area.contains(pos))
            {
                let view = &mut ctx.transient::<Vec<View<T>>>()[first + index];
                if let Some(next) = linear_nav::wheel_offset(
                    view.len,
                    usize::from(col.area.height.saturating_sub(2)),
                    view.offset,
                    dir,
                    SCROLL_STEP,
                ) {
                    view.offset = next;
                    view.held = true;
                }
            }
            return EventResult::Consumed;
        }
        let hit = panel.hit(area, pos);
        let target = hit.map(|(i, back)| (i.value.clone(), back));
        match m.kind {
            MouseKind::Moved => {
                if let Some((item, false)) = hit {
                    return self.hover(item, &panel, area);
                }
            }
            MouseKind::Down(MouseButton::Left) => PressedItem::press(ctx, target),
            MouseKind::Click(MouseButton::Left)
                if PressedItem::releases_on(ctx, target.as_ref()) =>
            {
                if let Some((item, back)) = hit {
                    return EventResult::Emit(if back {
                        (self.change)(item.value.clone())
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
    fn resting_trigger_and_ansi_panel_do_not_require_bindings() {
        let mut d: Driver<(), ()> = Driver::new(20, 5);
        let colors = MenuStyle::fallback();
        d.render(&(), |c| {
            c.component(
                "menu",
                Menu::new("More", entries()).style(move |_| colors),
                c.area(),
            );
        });
        assert_eq!(d.cell(1, 0).fg, colors.foreground);
        assert_eq!(d.event(key(KeyCode::Enter), &()), EventResult::Ignored);
        let items = entries();
        assert_eq!(MenuWidget::new(&items, &1).style, colors);
        let theme = Theme::nord();
        assert_eq!(
            MenuWidget::new(&items, &1).themed(&theme).style,
            MenuStyle::from_theme(&theme)
        );
    }

    #[test]
    fn paging_after_open_and_wheel_hits_use_the_actual_window() {
        let mut d = Driver::new(30, 7);
        let draw = |c: &mut DeclareCtx<'_, Option<u8>, Msg>| {
            c.component(
                "menu",
                Menu::new(
                    "More",
                    (0..10).map(|id| MenuItem::new(id, format!("Run {id}"))),
                )
                .item_focus(|s: &Option<u8>| *s, Msg::Focus)
                .on_select(Msg::Run),
                Rect::new(2, 1, 10, 1),
            );
        };
        d.render(&None, draw);
        assert_eq!(
            d.event(key(KeyCode::Enter), &None),
            EventResult::Emit(Msg::Focus(Some(0)))
        );
        assert_eq!(
            d.event(key(KeyCode::PageDown), &Some(0)),
            EventResult::Emit(Msg::Focus(Some(3)))
        );
        d.render(&Some(0), draw);
        d.event(
            mouse(
                MouseKind::Scroll(crate::runtime::ScrollDirection::Down),
                5,
                3,
            ),
            &Some(0),
        );
        d.render(&Some(0), draw);
        assert!(d.row(3).contains("Run 3"));
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 3), &Some(0));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 3), &Some(0)),
            EventResult::Emit(Msg::Run(3))
        );
    }

    #[test]
    fn hover_opens_a_submenu_but_a_stale_column_cannot_commit() {
        let mut d = Driver::new(48, 9);
        d.render(&Some(6), draw);
        assert_eq!(
            d.event(mouse(MouseKind::Moved, 5, 3), &Some(6)),
            EventResult::Emit(Msg::Focus(Some(3)))
        );
        d.render(&Some(4), draw);
        d.event(mouse(MouseKind::Down(MouseButton::Left), 33, 3), &Some(4));
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 33, 3), &Some(6)),
            EventResult::Emit(_)
        ));
    }

    #[test]
    fn menu_measures_cells_and_decorations_never_receive_focus() {
        let mut d = Driver::new(40, 8);
        d.render(&None, |c| {
            let menu = Menu::new(
                "工具",
                [
                    MenuItem::heading("Tasks"),
                    MenuItem::separator(),
                    MenuItem::new(1, "Go").checked(true),
                ],
            )
            .item_focus(|s: &Option<u8>| *s, Msg::Focus)
            .on_select(Msg::Run);
            assert_eq!(menu.measure(), Size::new(8, 1));
            c.component("menu", menu, Rect::new(0, 0, 8, 1));
        });
        assert_eq!(
            d.event(key(KeyCode::Enter), &None),
            EventResult::Emit(Msg::Focus(Some(1)))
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
            (Some(4), KeyCode::Esc, None),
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
                assert_eq!(widget.hit(panel, pos).and_then(|(i, _)| i.value), Some(4));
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
    fn a_long_back_link_fits_without_resizing_the_parent() {
        let items = [MenuItem::new(1, "Engineering").submenu([MenuItem::new(2, "Sam")])];
        let bounds = Rect::new(0, 0, 50, 6);
        let top = MenuWidget::new(&items, &1);
        let nested = MenuWidget::new(&items, &2);
        assert_eq!(
            top.columns(bounds).next().unwrap().area,
            nested.columns(bounds).next().unwrap().area
        );
        let mut buf = Buffer::empty(bounds);
        nested.render(bounds, &mut buf);
        let titles: String = buf.content[..50]
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        assert!(titles.contains("< Engineering "));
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
