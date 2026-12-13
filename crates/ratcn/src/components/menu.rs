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
    selection_indicator::{self, MarkerColors, MarkerGlyphs},
    text_width::display_width_u16,
    theme::resolve_style,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect, Size},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Clear, Widget},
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

/// Styles for the trigger, panel and its actions. The roles and their theme
/// derivation match [`SelectStyle`](crate::SelectStyle), so an open menu and
/// an open select share one tint ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuStyle {
    /// Trigger label color.
    pub trigger_foreground: Color,
    /// Trigger fill at rest.
    pub trigger_background: Color,
    /// Trigger fill while focused, which is also while the panel is open.
    pub focused_trigger_background: Color,
    /// Trigger fill while hovered.
    pub hovered_trigger_background: Color,
    /// Trigger indicator color.
    pub indicator: Color,
    /// Panel border color.
    pub border: Color,
    /// Panel fill.
    pub panel_background: Color,
    /// Ordinary action text color.
    pub option_foreground: Color,
    /// Highlighted action and open submenu text color.
    pub focused_option_foreground: Color,
    /// Highlighted action fill.
    pub focused_option_background: Color,
    /// Fill of a row whose submenu is open, between the panel and the
    /// highlighted action.
    pub open_option_background: Color,
    /// Checked marker color.
    pub selected_marker: Color,
    /// Unchecked marker color.
    pub unselected_marker: Color,
    /// Shortcut hints, group labels and separators.
    pub muted_foreground: Color,
    /// Destructive action text.
    pub destructive: Color,
    /// Disabled text and marker color.
    pub disabled_foreground: Color,
    /// Disabled trigger and action fill.
    pub disabled_background: Color,
}
impl MenuStyle {
    /// Plain ANSI colors for a panel without a theme.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            trigger_foreground: Color::White,
            trigger_background: Color::Reset,
            focused_trigger_background: Color::Reset,
            hovered_trigger_background: Color::DarkGray,
            indicator: Color::DarkGray,
            border: Color::DarkGray,
            panel_background: Color::Reset,
            option_foreground: Color::Reset,
            focused_option_foreground: Color::Black,
            focused_option_background: Color::Cyan,
            open_option_background: Color::Gray,
            selected_marker: Color::LightGreen,
            unselected_marker: Color::DarkGray,
            muted_foreground: Color::Gray,
            destructive: Color::LightRed,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
        }
    }
    /// Derive every menu color from `theme`, on Select's tint ladder.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let away = away_from(theme.background);
        let backdrop = blendable(theme.background, theme.surface);
        // The panel continues the focused trigger, as a select's does.
        let panel_background = dim(theme.field, away, FIELD_FOCUS_SHIFT);
        let focused_option_background = dim(panel_background, away, ROW_FOCUS_SHIFT);
        Self {
            trigger_foreground: theme.foreground,
            trigger_background: theme.field,
            focused_trigger_background: panel_background,
            hovered_trigger_background: dim(theme.field, away, FIELD_HOVER_SHIFT),
            indicator: theme.muted_foreground,
            border: theme.border,
            panel_background,
            option_foreground: theme.muted_foreground,
            focused_option_foreground: theme.foreground,
            focused_option_background,
            open_option_background: dim(panel_background, focused_option_background, 50),
            selected_marker: theme.primary,
            unselected_marker: theme.muted_foreground,
            muted_foreground: theme.muted_foreground,
            destructive: theme.destructive,
            disabled_foreground: dim(theme.muted_foreground, backdrop, DISABLED_DIM),
            disabled_background: dim(theme.field, backdrop, DISABLED_DIM),
        }
    }
    const fn resolve_trigger(self, focused: bool, hovered: bool, disabled: bool) -> Color {
        if disabled {
            self.disabled_background
        } else if hovered {
            self.hovered_trigger_background
        } else if focused {
            self.focused_trigger_background
        } else {
            self.trigger_background
        }
    }
    const fn resolve_row(self, cursor: bool, open: bool, disabled: bool) -> Style {
        let (foreground, background) = if disabled {
            (self.disabled_foreground, self.disabled_background)
        } else if cursor {
            (
                self.focused_option_foreground,
                self.focused_option_background,
            )
        } else if open {
            (self.focused_option_foreground, self.open_option_background)
        } else {
            (self.option_foreground, self.panel_background)
        };
        Style::new().fg(foreground).bg(background)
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

// One open column where it paints: hit-testing and paint share this geometry.
#[derive(Debug)]
struct Column<'a, T> {
    area: Rect,
    level: &'a Level<'a, T>,
    depth: usize,
    offset: usize,
    deepest: bool,
    // Opened to the left of its parent, as every deeper column then prefers.
    leftward: bool,
    // The border column this submenu shares with its parent.
    seam: Option<u16>,
}

// Box-drawing glyphs by the directions they connect: up, down, left, right.
const JOINS: [(&str, u8); 11] = [
    ("│", 0b0011),
    ("─", 0b1100),
    ("╭", 0b1010),
    ("╮", 0b0110),
    ("╰", 0b1001),
    ("╯", 0b0101),
    ("├", 0b1011),
    ("┤", 0b0111),
    ("┬", 0b1110),
    ("┴", 0b1101),
    ("┼", 0b1111),
];
fn join_bits(symbol: &str) -> u8 {
    JOINS
        .iter()
        .find(|(g, _)| *g == symbol)
        .map_or(0, |(_, b)| *b)
}

impl<'a, T> Column<'a, T> {
    fn new(area: Rect, level: &'a Level<'a, T>, depth: usize, deepest: bool) -> Self {
        Self {
            area,
            level,
            depth,
            offset: linear_nav::cursor_visible_offset(
                level.items.len(),
                usize::from(area.height.saturating_sub(2)),
                0,
                Some(level.current),
            ),
            deepest,
            leftward: false,
            seam: None,
        }
    }

    // The submenu of this column's current row: its first row level with
    // that row and its border over this column's, shifted up to stay in
    // `bounds` and opened leftward when the right has no room.
    fn submenu(&self, level: &'a Level<'a, T>, depth: usize, bounds: Rect, deepest: bool) -> Self {
        let width = level.width().min(bounds.width);
        let height = level.height().min(bounds.height);
        let row = u16::try_from(self.level.current.saturating_sub(self.offset))
            .unwrap_or(u16::MAX)
            .min(self.area.height.saturating_sub(3));
        let y = (self.area.y + row)
            .min(bounds.bottom() - height)
            .max(bounds.y);
        let right = self.area.right() - 1;
        let left = (self.area.x + 1).saturating_sub(width);
        let fits_right = right.saturating_add(width) <= bounds.right();
        let fits_left = self.area.x + 1 >= bounds.x.saturating_add(width);
        let leftward = fits_left && (self.leftward || !fits_right);
        let x = if leftward { left } else { right }.clamp(bounds.x, bounds.right() - width);
        let mut col = Self::new(Rect::new(x, y, width, height), level, depth, deepest);
        col.leftward = leftward;
        col.seam = Some(if leftward { x + width - 1 } else { x });
        col
    }

    /// The action under `pos`, or the parent when the title row is the back
    /// link (`true`).
    fn hit(&self, pos: Position) -> Option<(&'a MenuItem<T>, bool)> {
        if !self.area.contains(pos) {
            return None;
        }
        if pos.y == self.area.y {
            return self.level.parent.map(|p| (p, true));
        }
        if !Block::bordered().inner(self.area).contains(pos) {
            return None;
        }
        let item = self
            .level
            .items
            .get(self.offset + usize::from(pos.y - self.area.y - 1))?;
        item.enabled().then_some((item, false))
    }

    fn render(&self, style: MenuStyle, buf: &mut Buffer) {
        let panel = Style::new()
            .fg(style.option_foreground)
            .bg(style.panel_background);
        let muted = panel.fg(style.muted_foreground);
        // Where this border covers its parent's, keep both lines joined.
        let seam = self
            .seam
            .into_iter()
            .flat_map(|x| self.area.rows().map(move |r| (x, r.y)));
        let under: Vec<_> = seam
            .filter_map(|(x, y)| Some((x, y, join_bits(buf.cell((x, y))?.symbol()))))
            .filter(|&(.., bits)| bits != 0)
            .collect();
        Clear.render(self.area, buf);
        let mut block = Block::bordered()
            .border_type(BorderType::Rounded)
            .style(panel)
            .border_style(panel.fg(style.border));
        if let Some(parent) = self.level.parent {
            block = block.title(Span::styled(format!(" < {} ", parent.label), panel));
        }
        let inner = block.inner(self.area);
        block.render(self.area, buf);
        for (row, (i, item)) in inner
            .rows()
            .zip(self.level.items.iter().enumerate().skip(self.offset))
        {
            if item.value.is_none() {
                if item.label.is_empty() {
                    Line::styled("─".repeat(usize::from(row.width)), muted).render(row, buf);
                } else {
                    Line::styled(format!(" {}", item.label), muted).render(row, buf);
                }
                continue;
            }
            let enabled = item.enabled();
            let active = i == self.level.current;
            let mut color = style.resolve_row(active && self.deepest, active, !enabled);
            if item.destructive && enabled {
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
                Line::styled(hint, if active || !enabled { color } else { muted })
                    .right_aligned()
                    .render(right, buf);
            }
            if label.width > 1 {
                label.x += 1;
                label.width -= 1;
            }
            if let Some(checked) = item.checked {
                let marker = selection_indicator::color(
                    !enabled,
                    checked,
                    MarkerColors {
                        disabled: style.disabled_foreground,
                        selected: style.selected_marker,
                        unselected: style.unselected_marker,
                    },
                );
                Span::styled(
                    MarkerGlyphs::radio().marker(checked),
                    Style::new().fg(marker),
                )
                .render(label, buf);
                let skip = label.width.min(2);
                label.x += skip;
                label.width -= skip;
            }
            Span::raw(&item.label).render(label, buf);
        }
        for (x, y, bits) in under {
            if let Some(cell) = buf.cell_mut((x, y))
                && let Some((glyph, _)) = JOINS
                    .iter()
                    .find(|(_, b)| *b == bits | join_bits(cell.symbol()))
            {
                cell.set_symbol(glyph);
            }
        }
    }
}

/// Paint just the open panel, without the button or popup policy. The active
/// key determines which submenus are visible. A stale key paints nothing.
#[derive(Debug)]
#[must_use]
pub struct MenuWidget<'a, T> {
    levels: Vec<Level<'a, T>>,
    style: MenuStyle,
}

impl<'a, T: PartialEq> MenuWidget<'a, T> {
    /// Show the path leading to `cursor`, keeping the deepest columns when
    /// the area is too narrow for the entire path.
    pub fn new(items: &'a [MenuItem<T>], cursor: &T) -> Self {
        Self {
            levels: path(items, cursor),
            style: MenuStyle::fallback(),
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
    // Fit whole columns, each overlapping the one before by its border, and
    // clip only if the deepest cannot fit on its own. Returns the first
    // shown level.
    fn fit(&self, available: u16) -> (usize, u16) {
        let mut width = 0;
        let mut first = self.levels.len();
        for (i, level) in self.levels.iter().enumerate().rev() {
            let next = level.width() - u16::from(width > 0);
            if width > 0 && next > available - width {
                break;
            }
            first = i;
            width += next.min(available - width);
        }
        (first, width)
    }
    // The first shown column, below `anchor` or above it when only that side
    // has room. Placement needs only an anchor rect, not the trigger.
    fn root(&self, anchor: Rect, bounds: Rect) -> Option<Column<'_, T>> {
        let (first, width) = self.fit(bounds.width);
        let level = self.levels.get(first)?;
        let above = anchor.y.saturating_sub(bounds.y);
        let below = bounds.bottom().saturating_sub(anchor.bottom());
        let height = level.height().min(above.max(below));
        if width < 3 || height < 3 {
            return None;
        }
        let y = if below >= height {
            anchor.bottom()
        } else {
            anchor.y - height
        };
        let width = level.width().min(bounds.width);
        let x = anchor.x.clamp(bounds.x, bounds.right() - width);
        let deepest = first + 1 == self.levels.len();
        Some(Column::new(
            Rect::new(x, y, width, height),
            level,
            first,
            deepest,
        ))
    }
    // Every shown column, each submenu level with the row that opened it.
    fn columns(&self, anchor: Rect, bounds: Rect) -> Vec<Column<'_, T>> {
        let mut out: Vec<Column<'_, T>> = self.root(anchor, bounds).into_iter().collect();
        while let Some(parent) = out.last()
            && let Some(level) = self.levels.get(parent.depth + 1)
        {
            let depth = parent.depth + 1;
            let next = parent.submenu(level, depth, bounds, depth + 1 == self.levels.len());
            out.push(next);
        }
        out
    }
}

impl<T: PartialEq> Widget for MenuWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        for col in self.columns(Rect::new(area.x, area.y, 0, 0), area) {
            col.render(self.style, buf);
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
        let Some(first) = widget.root(trigger, bounds) else {
            return;
        };
        let style = resolve_style(self.style.as_deref(), ctx.theme, MenuStyle::from_theme);
        let column = PanelColumn {
            items: Rc::clone(&self.items),
            read: Rc::clone(read),
            bounds,
            area: first.area,
            leftward: false,
            seam: None,
            depth: first.depth,
            offset: first.offset,
            parents: Vec::new(),
            change: Rc::clone(change),
            select: Rc::clone(select),
            style,
        };
        let dismiss = Rc::clone(change);
        column.open(
            ctx,
            PopupOptions::default().on_dismiss(move || dismiss(None)),
        );
    }
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let style = resolve_style(self.style.as_deref(), ctx.theme, MenuStyle::from_theme);
        let background = style.resolve_trigger(ctx.focused(), ctx.hovered(), self.disabled);
        let (label, indicator) = if self.disabled {
            (style.disabled_foreground, style.disabled_foreground)
        } else {
            (style.trigger_foreground, style.indicator)
        };
        if self.active() && ctx.hovered() {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        let area = fixed_height(ctx.area(), 1);
        ctx.widget(Block::default().style(Style::new().bg(background)), area);
        ctx.widget(
            Line::from(vec![
                Span::styled(format!(" {} ", self.label), Style::new().fg(label)),
                Span::styled("▾", Style::new().fg(indicator)),
            ]),
            area,
        );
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

// One column of the open panel. It takes pointer events only; keyboard focus
// stays with the button.
struct PanelColumn<T, S, M> {
    items: Rc<[MenuItem<T>]>,
    read: ReadFn<S, T>,
    bounds: Rect,
    area: Rect,
    leftward: bool,
    seam: Option<u16>,
    depth: usize,
    offset: usize,
    // The open submenus as declared: the highlighted key of every level but
    // the deepest.
    parents: Vec<Option<T>>,
    change: ChangeFn<T, M>,
    select: Rc<dyn Fn(T) -> M>,
    style: MenuStyle,
}
// The wheel can move a column's viewport independently of its cursor. A new
// highlighted item or changed list releases the hold. Not `WheelHold`: that
// anchors on `ListItem` rows and settles through a `RowViewport` with an
// app-bound offset, while a column has keyless rows and no bound offset.
#[derive(Clone)]
struct View<T> {
    cursor: Option<T>,
    len: usize,
    offset: usize,
    held: bool,
}
impl<T> Default for View<T> {
    fn default() -> Self {
        Self {
            cursor: None,
            len: 0,
            offset: 0,
            held: false,
        }
    }
}

impl<T: Clone + PartialEq + 'static, S: 'static, M: 'static> PanelColumn<T, S, M> {
    // This column as declared, or `None` once the live path no longer matches
    // the declared one: a column in the same rect may now show other actions.
    fn column<'w>(&self, widget: &'w MenuWidget<'_, T>) -> Option<Column<'w, T>> {
        if widget.levels.len() != self.parents.len() + 1
            || widget
                .levels
                .iter()
                .zip(&self.parents)
                .any(|(l, key)| l.items[l.current].value != *key)
        {
            return None;
        }
        Some(Column {
            area: self.area,
            level: widget.levels.get(self.depth)?,
            depth: self.depth,
            offset: self.offset,
            deepest: self.depth + 1 == widget.levels.len(),
            leftward: self.leftward,
            seam: self.seam,
        })
    }
    // Each column is its own popup, nested in the one that opened it. A press
    // inside any column stays inside the outermost popup, so it does not
    // dismiss; the cells around a column belong to whatever shows there.
    fn open(self, ctx: &mut DeclareCtx<'_, S, M>, options: PopupOptions<M>) {
        ctx.popup("panel", self.area, options, move |ctx| {
            ctx.component("actions", self, ctx.area());
        });
    }
    fn hover(&self, item: &MenuItem<T>, panel: &MenuWidget<'_, T>) -> EventResult<M> {
        let current = |l: &Level<'_, T>| l.items[l.current].value == item.value;
        if panel.levels[..panel.levels.len() - 1].iter().any(current) {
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
            // Open only if the shown columns, and so this one, stay put.
            let first = |w: &MenuWidget<'_, T>| w.fit(self.bounds.width).0;
            if first(&MenuWidget::new(&self.items, key)) == first(panel) {
                return EventResult::Emit((self.change)(Some(key.clone())));
            }
        }
        if panel.levels.last().is_some_and(current) {
            EventResult::Consumed
        } else {
            EventResult::Emit((self.change)(item.value.clone()))
        }
    }
}
impl<T: Clone + PartialEq + 'static, S: 'static, M: 'static> Component<S, M>
    for PanelColumn<T, S, M>
{
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        let Some(key) = (self.read)(ctx.state()) else {
            return;
        };
        let levels = path(&self.items, &key);
        let Some(level) = levels.get(self.depth) else {
            return;
        };
        let len = level.items.len();
        let current = &level.items[level.current].value;
        let capacity = usize::from(ctx.area().height.saturating_sub(2));
        let view = ctx.transient::<View<T>>();
        let held = view.held && view.cursor == *current && view.len == len;
        self.offset = linear_nav::cursor_visible_offset(
            len,
            capacity,
            view.offset,
            (!held).then_some(level.current),
        );
        *view = View {
            cursor: current.clone(),
            len,
            offset: self.offset,
            held,
        };
        self.parents = levels[..levels.len() - 1]
            .iter()
            .map(|l| l.items[l.current].value.clone())
            .collect();
        // The submenu opens level with this column's row as it now scrolls.
        let depth = self.depth + 1;
        let Some(next) = levels.get(depth) else {
            return;
        };
        let mut here = Column::new(self.area, level, self.depth, false);
        here.offset = self.offset;
        here.leftward = self.leftward;
        let col = here.submenu(next, depth, self.bounds, depth + 1 == levels.len());
        PanelColumn {
            items: Rc::clone(&self.items),
            read: Rc::clone(&self.read),
            bounds: self.bounds,
            area: col.area,
            leftward: col.leftward,
            seam: col.seam,
            depth,
            offset: col.offset,
            parents: Vec::new(),
            change: Rc::clone(&self.change),
            select: Rc::clone(&self.select),
            style: self.style,
        }
        .open(ctx, PopupOptions::default());
    }
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let Some(key) = (self.read)(ctx.state()) else {
            return;
        };
        let widget = MenuWidget::new(&self.items, &key);
        let Some(col) = self.column(&widget) else {
            return;
        };
        if ctx.hover_position().is_some_and(|p| col.hit(p).is_some()) {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        let style = self.style;
        ctx.with_buffer(col.area, |_, buf| col.render(style, buf));
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        let Event::Mouse(m) = event else {
            return EventResult::Ignored;
        };
        let Some(key) = (self.read)(state) else {
            return EventResult::Consumed;
        };
        let panel = MenuWidget::new(&self.items, &key);
        // Do not run an action from either path until it has been declared.
        let Some(col) = self.column(&panel) else {
            return EventResult::Consumed;
        };
        if let MouseKind::Scroll(dir) = m.kind {
            let view = ctx.transient::<View<T>>();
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
            return EventResult::Consumed;
        }
        let hit = col.hit(Position::new(m.column, m.row));
        let target = hit.map(|(i, back)| (i.value.clone(), back));
        match m.kind {
            MouseKind::Moved => {
                if let Some((item, false)) = hit {
                    return self.hover(item, &panel);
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
        assert_eq!(d.cell(1, 0).fg, colors.trigger_foreground);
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

    // App content under the menu that answers hover with its own message.
    struct Probe;
    impl Component<Option<u8>, Msg> for Probe {
        fn declare(&mut self, _: &mut DeclareCtx<'_, Option<u8>, Msg>) {}
        fn handle_event(
            &mut self,
            e: &Event,
            _: &Option<u8>,
            _: &mut EventCtx<'_>,
        ) -> EventResult<Msg> {
            match e {
                Event::Mouse(m) if m.kind == MouseKind::Moved => EventResult::Emit(Msg::Run(99)),
                _ => EventResult::Ignored,
            }
        }
    }

    #[test]
    fn cells_around_a_column_belong_to_the_app() {
        // Each column covers only its own rows. Email's opens level with
        // Share, so the app shows through above and beneath it and must act
        // like it.
        let draw = |c: &mut DeclareCtx<'_, Option<u8>, Msg>| {
            c.component("app", Probe, c.area());
            draw(c);
        };
        let mut d = Driver::new(48, 9);
        d.render(&Some(4), draw);
        assert!(d.row(5).contains("Print    P ├"), "{:?}", d.row(5));
        for (x, y) in [(35, 2), (35, 6)] {
            assert_eq!(d.cell(x, y).symbol(), " ");
            assert_eq!(
                d.event(mouse(MouseKind::Moved, x, y), &Some(4)),
                EventResult::Emit(Msg::Run(99)),
                "hover reaches what is visibly there"
            );
            assert_eq!(
                d.event(mouse(MouseKind::Down(MouseButton::Left), x, y), &Some(4)),
                EventResult::Emit(Msg::Focus(None)),
                "a press there is outside the menu"
            );
            d.event(mouse(MouseKind::Up(MouseButton::Left), x, y), &None);
            d.render(&Some(4), draw);
        }
        // A press in a nested column is still inside the menu.
        assert_eq!(
            d.event(mouse(MouseKind::Down(MouseButton::Left), 35, 4), &Some(4)),
            EventResult::Consumed
        );
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 35, 4), &Some(4)),
            EventResult::Emit(Msg::Run(4))
        );
    }

    #[test]
    fn open_trigger_and_panel_share_selects_tint_ladder() {
        let items = [
            MenuItem::new(1, "File").submenu([
                MenuItem::new(3, "Share"),
                MenuItem::new(4, "Mail").checked(true),
            ]),
            MenuItem::new(2, "Print"),
        ];
        let light = Theme::adaptive(Color::White, Color::Black, None);
        for theme in [Theme::default_dark(), light, Theme::terminal()] {
            let select = crate::SelectStyle::from_theme(&theme);
            let mut d = Driver::new(40, 8);
            d.render(&Some(3), |c| {
                let style = MenuStyle::from_theme(&theme);
                let menu = Menu::new("More", items.clone())
                    .item_focus(|s: &Option<u8>| *s, Msg::Focus)
                    .on_select(Msg::Run)
                    .style(move |_| style);
                c.component("menu", menu, Rect::new(1, 1, 8, 1));
            });
            let name = theme.name;
            // Focus stays on the trigger while open: it and the panel read as
            // one surface, exactly as an open select does.
            assert_eq!(d.cell(2, 1).bg, select.panel_background, "{name} trigger");
            assert_eq!(d.cell(1, 2).bg, select.panel_background, "{name} border");
            let print = d.cell(3, 4);
            assert_eq!(print.bg, select.panel_background, "{name} option");
            assert_eq!(print.fg, select.option_foreground, "{name} option text");
            let share = d.cell(16, 3);
            assert_eq!(share.bg, select.focused_option_background, "{name} cursor");
            assert_eq!(
                share.fg, select.focused_option_foreground,
                "{name} cursor text"
            );
            let file = d.cell(3, 3);
            assert_eq!(
                file.fg, select.focused_option_foreground,
                "{name} open text"
            );
            let rungs = [print.bg, file.bg, share.bg].map(|c| crate::color::luminance(c).unwrap());
            assert!(
                (rungs[0] < rungs[1] && rungs[1] < rungs[2])
                    || (rungs[0] > rungs[1] && rungs[1] > rungs[2]),
                "{name}: an open parent sits between the panel and the cursor row"
            );
            assert_eq!(d.cell(16, 4).symbol(), "●");
            assert_eq!(d.cell(16, 4).fg, select.selected_marker, "{name} marker");
        }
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
                let columns = widget.columns(trigger, bounds);
                assert!(!columns.is_empty(), "space above");
                for col in &columns {
                    assert_eq!(bounds.intersection(col.area), col.area);
                }
                // The deepest column paints on top, so it takes its cells.
                let hit = |pos| {
                    columns
                        .iter()
                        .rev()
                        .find(|c| c.area.contains(pos))
                        .and_then(|c| c.hit(pos))
                };
                let email = columns.last().unwrap().area;
                let pos = Position::new(email.right() - 2, email.y + 1);
                assert_eq!(hit(pos).and_then(|(i, _)| i.value), Some(4));
                assert!(hit(Position::new(email.right() - 1, email.y + 1)).is_none());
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
        let anchor = Rect::new(0, 0, 0, 0);
        let top = MenuWidget::new(&items, &1);
        let nested = MenuWidget::new(&items, &2);
        assert_eq!(
            top.columns(anchor, bounds)[0].area,
            nested.columns(anchor, bounds)[0].area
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
    fn standalone_panel_fits_above_trigger_and_opens_leftward_at_the_edge() {
        let items = entries();
        let widget = MenuWidget::new(&items, &4);
        let bounds = Rect::new(5, 2, 43, 9);
        let columns = widget.columns(Rect::new(35, 10, 10, 1), bounds);
        let [file, share, email] = [0, 1, 2].map(|i| columns[i].area);
        assert_eq!(file.bottom(), 10);
        assert_eq!(file.right(), bounds.right());
        // No room on the right: each submenu opens leftward, its right border
        // over its parent's left border.
        assert_eq!(share.right() - 1, file.x);
        assert_eq!(email.right() - 1, share.x);
        assert!(columns[1].leftward && columns[2].leftward);
        let mut buf = Buffer::empty(bounds);
        for col in &columns {
            col.render(MenuStyle::fallback(), &mut buf);
        }
        assert_eq!(buf[(file.x + 2, file.y + 1)].symbol(), "F");
        assert_eq!(buf[(email.x + 2, email.y + 1)].symbol(), "E");
        // Share opens level with File, the first row.
        assert_eq!(share.y, file.y);
        assert_eq!(buf[(file.x, file.y)].symbol(), "┬");
    }

    #[test]
    fn fallback_title_and_open_row_stay_readable() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 60, 6));
        let items = entries();
        MenuWidget::new(&items, &4).render(buf.area, &mut buf);
        let unreadable = |c: &ratatui::buffer::Cell| {
            c.fg == Color::Black && matches!(c.bg, Color::Reset | Color::Black | Color::DarkGray)
        };
        // Row 2 of the root column is the open "File" parent; row 0 of the
        // second column carries the " < File " back link.
        let open = &buf[(2, 1)];
        assert_eq!(open.symbol(), "F");
        assert!(!unreadable(open), "open row: {open:?}");
        let title = (14..60)
            .map(|x| &buf[(x, 0)])
            .find(|c| c.symbol() == "<")
            .expect("back link");
        assert!(!unreadable(title), "title: {title:?}");
    }

    #[test]
    fn upward_panel_keeps_the_root_on_the_trigger_and_hover_opens_a_taller_submenu() {
        let items = [
            MenuItem::new(1, "Edit"),
            MenuItem::new(2, "More")
                .submenu((10..16).map(|id| MenuItem::new(id, format!("Item {id}")))),
        ];
        let trigger = Rect::new(2, 11, 10, 1);
        let draw = |c: &mut DeclareCtx<'_, Option<u8>, Msg>| {
            c.component(
                "menu",
                Menu::new("More", items.clone())
                    .item_focus(|s: &Option<u8>| *s, Msg::Focus)
                    .on_select(Msg::Run),
                trigger,
            );
        };
        let mut d = Driver::new(48, 12);
        // Open the submenu: the root column's bottom border sits on row 10.
        d.render(&Some(10), draw);
        assert!(d.row(10).starts_with("  ╰"), "{:?}", d.row(10));
        assert!(d.row(9).contains("More"));
        assert!(d.row(8).contains("Edit"));
        // With only the root open, hovering More opens the taller submenu
        // because the root column does not move.
        d.render(&Some(1), draw);
        assert!(d.row(9).contains("More"));
        assert_eq!(
            d.event(mouse(MouseKind::Moved, 5, 9), &Some(1)),
            EventResult::Emit(Msg::Focus(Some(10)))
        );
    }

    // A submenu that opens from the third row, with one long enough to clamp.
    fn third() -> [MenuItem<u8>; 3] {
        [
            MenuItem::new(1, "Edit"),
            MenuItem::heading("More"),
            MenuItem::new(2, "Move")
                .submenu((10..16).map(|id| MenuItem::new(id, format!("Item {id}")))),
        ]
    }

    #[test]
    fn a_submenu_opens_level_with_its_row_over_the_parent_border() {
        let items = entries();
        let bounds = Rect::new(0, 0, 60, 12);
        let anchor = Rect::new(2, 1, 10, 1);
        // Email opens from Share, the second row of File's submenu.
        let areas = |items, key| {
            let widget = MenuWidget::new(items, key);
            let columns = widget.columns(anchor, bounds);
            columns.iter().map(|c| c.area).collect::<Vec<_>>()
        };
        let [file, share, email] = [0, 1, 2].map(|i| areas(&items, &4)[i]);
        assert_eq!(file.y, anchor.bottom());
        assert_eq!(share.y + 1, file.y + 1, "level with File, the first row");
        assert_eq!(email.y + 1, share.y + 2, "level with Share, the second row");
        assert_eq!(share.x, file.right() - 1, "one shared border column");
        assert_eq!(email.x, share.right() - 1);
        // Move is the third row, below a heading.
        let items = third();
        let columns = areas(&items, &10);
        assert_eq!(columns[1].y + 1, columns[0].y + 3);
        // The submenu paints over the shared border and joins the lines.
        let mut buf = Buffer::empty(bounds);
        MenuWidget::new(&items, &10).render(bounds, &mut buf);
        let row = |y| -> String { (0..30u16).map(|x| buf[(x, y)].symbol()).collect() };
        assert!(row(3).starts_with("│ Move     > │ Item 10"), "{:?}", row(3));
        assert!(row(2).starts_with("│ More       ├ < Move"), "{:?}", row(2));
        assert!(row(4).starts_with("╰────────────┤"), "{:?}", row(4));
        assert!(row(5).starts_with("             │"), "{:?}", row(5));
    }

    #[test]
    fn a_submenu_shifts_up_to_stay_on_screen_but_never_above_it() {
        let items = third();
        let widget = MenuWidget::new(&items, &10);
        let anchor = Rect::new(2, 1, 10, 1);
        // Move's row is 5; its 8-row column would end at 12.
        let bounds = Rect::new(0, 0, 40, 10);
        let columns = widget.columns(anchor, bounds);
        assert_eq!(columns[1].area, Rect::new(15, 2, 14, 8));
        // Shorter than the column: it fills the area from the top, scrolled
        // to its cursor.
        let bounds = Rect::new(0, 0, 40, 7);
        let columns = widget.columns(anchor, bounds);
        assert_eq!(columns[1].area, Rect::new(15, 0, 14, 7));
        assert_eq!(columns[1].offset, 0);
    }

    #[test]
    fn hover_opens_a_submenu_from_a_lower_row_and_its_overlap_cell_is_on_top() {
        let items = third();
        let draw = |c: &mut DeclareCtx<'_, Option<u8>, Msg>| {
            c.component(
                "menu",
                Menu::new("More", items.clone())
                    .item_focus(|s: &Option<u8>| *s, Msg::Focus)
                    .on_select(Msg::Run),
                Rect::new(2, 1, 10, 1),
            );
        };
        let mut d = Driver::new(40, 12);
        d.render(&Some(1), draw);
        assert_eq!(
            d.event(mouse(MouseKind::Moved, 5, 5), &Some(1)),
            EventResult::Emit(Msg::Focus(Some(10)))
        );
        d.render(&Some(10), draw);
        assert!(d.row(5).contains("Move     > │ Item 10"), "{:?}", d.row(5));
        // (15, 4) is the root's right border under the submenu's back link: the
        // press belongs to the submenu.
        assert_eq!(d.cell(15, 4).symbol(), "├");
        d.event(mouse(MouseKind::Down(MouseButton::Left), 15, 4), &Some(10));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 15, 4), &Some(10)),
            EventResult::Emit(Msg::Focus(Some(2)))
        );
        // Beside the overlap, the parent still answers.
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 3), &Some(10));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 3), &Some(10)),
            EventResult::Emit(Msg::Run(1))
        );
    }
}
