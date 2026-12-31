//! A menu button and its cascading action panel.
//!
//! This module uses four related nouns consistently:
//!
//! - An **item** is one value-keyed [`MenuItem`]: an action, a submenu, a
//!   heading or a separator. Item values provide stable identity across
//!   reordering, at every level.
//! - An **action** is an item without a submenu: the one thing
//!   [`Menu::on_select`] receives.
//! - A **submenu** is Menu's word for nested items, the ones `Tree` calls
//!   children. An item with one opens another column instead of running.
//! - A **column** is terminal geometry: one open level, painted as its own
//!   bordered panel.
//!
//! The active item determines the whole open path: its column and every
//! ancestor's are open, with the ancestors' rows marked as open.

use std::{fmt, rc::Rc, sync::Arc};

use crate::{
    BorderStyle, Theme,
    color::{
        FIELD_FOCUS_STEP, FIELD_HOVER_STEP, LINE_FLOOR, ROW_FOCUS_STEP, TEXT_FLOOR, away_from,
        blendable, dim, disabled_well, readable, step,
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
    widgets::{Block, Clear, Widget},
};

// Match Select in terminals. Ratzilla's WebGL atlas lacks both chevrons.
const INDICATOR_CLOSED: &str = if cfg!(target_arch = "wasm32") {
    "▾"
} else {
    "∨"
};
const INDICATOR_OPEN: &str = if cfg!(target_arch = "wasm32") {
    "▴"
} else {
    "∧"
};

/// One entry in a [`Menu`]: an action, a submenu, a heading or a separator.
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
    /// An action keyed by `value`. Use a unique value for each action and
    /// each submenu.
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
    /// A noninteractive group label. It needs no value.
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
    /// Paint the label in the style's destructive color.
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
    /// Nest `items` under this one, which then opens a column instead of
    /// running. Submenu is Menu's word for nested items; `Tree` calls them
    /// children. A submenu with no enabled item is unavailable.
    #[must_use]
    pub fn submenu(mut self, items: impl IntoIterator<Item = Self>) -> Self {
        self.children = Some(items.into_iter().collect());
        self
    }
    /// Dim this item and skip it, with its submenu, for keys and clicks.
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

/// Every color a menu can paint.
///
/// A menu has two parts, and the names keep them apart:
///
/// - **The trigger** — the one-row button showing the menu's label. Its fill
///   responds to the control's interaction state:
///   `focused_trigger_background` while the menu has focus (which it keeps
///   while open), `hovered_trigger_background` while it is hovered (hover
///   wins over focus), `trigger_background` at rest. In the first two states
///   its text takes the `active_*` colors.
/// - **The panel** — one column per open level, each filled with
///   `panel_background` inside a `border`. An item row is ordinary
///   (`option_foreground`), the cursor (`focused_option_*`), or the open
///   parent of a deeper column (`focused_option_foreground` on
///   `open_option_background`); the cursor wins over open. Disabled overrides
///   all of them. `destructive` colors an enabled destructive item's text at
///   rest; under the cursor or open it reads like any other item, so its
///   text always has the cursor's contrast.
///
/// The roles a select also has are derived exactly as
/// [`SelectStyle`](crate::SelectStyle)'s, so an open menu and an open select
/// share one tint ladder.
///
/// [`from_theme`](Self::from_theme) derives all of this from a [`Theme`];
/// build one by hand only for colors the theme cannot express, and pass it via
/// [`Menu::style`] or [`MenuWidget::style`].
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
    /// Trigger label color while focused or hovered.
    pub active_trigger_foreground: Color,
    /// Trigger indicator color while focused or hovered.
    pub active_indicator: Color,
    /// Panel border color.
    pub border: Color,
    /// Panel fill.
    pub panel_background: Color,
    /// Ordinary item text color.
    pub option_foreground: Color,
    /// Cursor and open item text color.
    pub focused_option_foreground: Color,
    /// Cursor item fill.
    pub focused_option_background: Color,
    /// Fill of an item whose submenu is open, between the panel and the
    /// cursor item.
    pub open_option_background: Color,
    /// Checked marker color.
    pub selected_marker: Color,
    /// Unchecked marker color.
    pub unselected_marker: Color,
    /// Shortcut hints, headings and separators.
    pub muted_foreground: Color,
    /// Destructive item text at rest.
    pub destructive: Color,
    /// Disabled text and marker color.
    pub disabled_foreground: Color,
    /// Disabled trigger and item fill.
    pub disabled_background: Color,
    /// Which line-drawing characters the panel border and the separators use.
    /// See [`BorderStyle`].
    pub border_style: BorderStyle,
}

impl MenuStyle {
    /// A neutral style using plain ANSI colors.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            trigger_foreground: Color::Reset,
            trigger_background: Color::Reset,
            focused_trigger_background: Color::Cyan,
            hovered_trigger_background: Color::Gray,
            indicator: Color::DarkGray,
            active_trigger_foreground: Color::Black,
            active_indicator: Color::Black,
            border: Color::DarkGray,
            panel_background: Color::Reset,
            option_foreground: Color::Reset,
            focused_option_foreground: Color::Black,
            focused_option_background: Color::Cyan,
            open_option_background: Color::Gray,
            selected_marker: Color::Green,
            unselected_marker: Color::DarkGray,
            muted_foreground: Color::DarkGray,
            destructive: Color::LightRed,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
            border_style: BorderStyle::Rounded,
        }
    }
    /// Derive every menu color from `theme`.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let away = away_from(theme.background);
        let (disabled_foreground, disabled_background) = disabled_well(
            theme.muted_foreground,
            theme.field,
            blendable(theme.surface, theme.background),
        );
        // The panel continues the focused trigger, as a select's does.
        let panel_background = step(theme.field, away, FIELD_FOCUS_STEP);
        let hovered_trigger_background = step(theme.field, away, FIELD_HOVER_STEP);
        let focused_option_background = step(theme.field, away, ROW_FOCUS_STEP);
        Self {
            trigger_foreground: theme.foreground,
            trigger_background: theme.field,
            focused_trigger_background: panel_background,
            hovered_trigger_background,
            indicator: theme.muted_foreground,
            active_trigger_foreground: theme.foreground,
            active_indicator: theme.muted_foreground,
            border: theme.border,
            panel_background,
            option_foreground: theme.muted_foreground,
            focused_option_foreground: theme.foreground,
            focused_option_background,
            open_option_background: dim(panel_background, focused_option_background, 50),
            selected_marker: readable(
                theme.primary,
                &[theme.field, panel_background, hovered_trigger_background],
                LINE_FLOOR,
            ),
            unselected_marker: theme.muted_foreground,
            muted_foreground: theme.muted_foreground,
            destructive: readable(theme.destructive, &[panel_background], TEXT_FLOOR),
            disabled_foreground,
            disabled_background,
            border_style: BorderStyle::Rounded,
        }
    }
    const fn resolve_surface(self, focused: bool, hovered: bool, disabled: bool) -> Color {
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
    glyphs: MarkerGlyphs<'a>,
}
impl<T> Level<'_, T> {
    /// Cells a checked item's marker takes, and the blank after it: the wider
    /// of the pair, so the label holds still as the state flips.
    fn marker_column(&self) -> u16 {
        display_width_u16(self.glyphs.selected)
            .max(display_width_u16(self.glyphs.unselected))
            .saturating_add(1)
    }
    fn width(&self) -> u16 {
        self.items
            .iter()
            .map(|item| {
                display_width_u16(&item.label)
                    .saturating_add(display_width_u16(&item.hint))
                    .saturating_add(6)
                    .saturating_add(if item.checked.is_some() {
                        self.marker_column()
                    } else {
                        0
                    })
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

fn path<'a, T: PartialEq>(
    items: &'a [MenuItem<T>],
    key: &T,
    glyphs: MarkerGlyphs<'a>,
) -> Vec<Level<'a, T>> {
    fn find<'a, T: PartialEq>(
        items: &'a [MenuItem<T>],
        key: &T,
        parent: Option<&'a MenuItem<T>>,
        glyphs: MarkerGlyphs<'a>,
        out: &mut Vec<Level<'a, T>>,
    ) -> bool {
        for (current, item) in items.iter().enumerate().filter(|(_, item)| item.enabled()) {
            if item.value.as_ref() == Some(key)
                || item
                    .children
                    .as_ref()
                    .is_some_and(|children| find(children, key, Some(item), glyphs, out))
            {
                out.push(Level {
                    items,
                    current,
                    parent,
                    glyphs,
                });
                return true;
            }
        }
        false
    }
    let mut out = Vec::new();
    find(items, key, None, glyphs, &mut out);
    out.reverse();
    out
}

// The open columns for an active key. A missing, stale or disabled key starts
// from the first enabled item, as a select's cursor does.
fn open_path<'a, T: PartialEq>(
    items: &'a [MenuItem<T>],
    key: Option<&T>,
    glyphs: MarkerGlyphs<'a>,
) -> Vec<Level<'a, T>> {
    let levels = key.map_or_else(Vec::new, |key| path(items, key, glyphs));
    if !levels.is_empty() {
        return levels;
    }
    items
        .iter()
        .position(MenuItem::enabled)
        .map(|current| Level {
            items,
            current,
            parent: None,
            glyphs,
        })
        .into_iter()
        .collect()
}

// The value of an item the path or a hit reached, which is always enabled.
fn value_of<T: Clone>(item: &MenuItem<T>) -> T {
    item.value.clone().expect("only enabled items are reached")
}

fn trigger_width(label: &str) -> u16 {
    display_width_u16(label).saturating_add(4)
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
        col
    }

    /// The item under `pos`, or the parent when the title row is the back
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
        Clear.render(self.area, buf);
        let set = style.border_style.to_border_set();
        let mut block = Block::bordered()
            .border_set(set)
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
                    Line::styled(set.horizontal_top.repeat(usize::from(row.width)), muted)
                        .render(row, buf);
                } else {
                    Line::styled(format!(" {}", item.label), muted).render(row, buf);
                }
                continue;
            }
            let enabled = item.enabled();
            let active = i == self.level.current;
            let mut color = style.resolve_row(active && self.deepest, active, !enabled);
            // Like the cursor row's, a destructive row's text under the
            // cursor or open is the focused text: no red reads on every fill.
            if item.destructive && enabled && !active {
                color = color.fg(style.destructive);
            }
            buf.set_style(row, color);
            let hint = if item.children.is_none() {
                item.hint.as_str()
            } else {
                ">"
            };
            let reserve = display_width_u16(hint).saturating_add(2);
            let marker = item.checked.map_or(0, |_| self.level.marker_column());
            let show = reserve < row.width
                && (item.children.is_some()
                    || display_width_u16(&item.label)
                        .saturating_add(marker)
                        .saturating_add(reserve)
                        < row.width);
            let mut label = row;
            if show {
                label.width -= reserve;
                let mut right = row;
                right.width -= 1;
                // Style the hint alone: a styled line would recolor the label.
                Line::from(Span::styled(
                    hint,
                    if active || !enabled { color } else { muted },
                ))
                .right_aligned()
                .render(right, buf);
            }
            if label.width > 1 {
                label.x += 1;
                label.width -= 1;
            }
            if let Some(checked) = item.checked {
                let mut colors = MarkerColors {
                    disabled: style.disabled_foreground,
                    selected: style.selected_marker,
                    unselected: style.unselected_marker,
                };
                if active {
                    colors = colors.on_cursor_row(style.focused_option_foreground);
                }
                let ink = selection_indicator::color(!enabled, checked, colors);
                Span::styled(self.level.glyphs.marker(checked), Style::new().fg(ink))
                    .render(label, buf);
                let skip = label.width.min(marker);
                label.x += skip;
                label.width -= skip;
            }
            Span::raw(&item.label).render(label, buf);
        }
    }
}

// The open columns of a menu, placed against an anchor: what the standalone
// widget paints below its trigger and the interactive Menu puts in popups.
#[derive(Debug)]
struct MenuPanel<'a, T> {
    levels: Vec<Level<'a, T>>,
}

impl<'a, T: PartialEq> MenuPanel<'a, T> {
    fn new(items: &'a [MenuItem<T>], key: Option<&T>, glyphs: MarkerGlyphs<'a>) -> Self {
        Self {
            levels: open_path(items, key, glyphs),
        }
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
    // has room.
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

/// A menu that only draws, with no focus, events, or app state.
///
/// **Usable in any ratatui app.** Nothing here depends on
/// [`Ratcn`](crate::runtime::Ratcn) or the component layer: render it directly
/// and keep driving the open state and the active item however you already
/// do.
///
/// It paints a one-row trigger, as wide as its label, at the top of the
/// supplied area and, when opened, the open columns below it (or above, when
/// only that side has room) within the area. The interactive [`Menu`] paints
/// the same parts separately so each column can live in a popup layer.
///
/// The active item, set with [`focused_item`](Self::focused_item), determines
/// which submenus show. A missing or stale key shows the first column with its
/// first enabled item active. When the area is too narrow for every column,
/// the deepest ones are kept.
#[expect(clippy::struct_excessive_bools, reason = "independent paint states")]
#[derive(Debug)]
#[must_use]
pub struct MenuWidget<'a, T> {
    label: &'a str,
    items: &'a [MenuItem<T>],
    focused_item: Option<&'a T>,
    open: bool,
    focused: bool,
    hovered: bool,
    disabled: bool,
    glyphs: MarkerGlyphs<'a>,
    style: MenuStyle,
}

impl<'a, T: PartialEq> MenuWidget<'a, T> {
    /// Construct a closed menu with a `label` trigger over `items`.
    pub const fn new(label: &'a str, items: &'a [MenuItem<T>]) -> Self {
        Self {
            label,
            items,
            focused_item: None,
            open: false,
            focused: false,
            hovered: false,
            disabled: false,
            glyphs: MarkerGlyphs::radio(),
            style: MenuStyle::fallback(),
        }
    }
    /// Whether the panel is open. An open panel paints below the trigger and
    /// flips the trigger's indicator.
    pub const fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    /// Set the active item by value. Its column and every ancestor's show.
    pub const fn focused_item(mut self, focused: Option<&'a T>) -> Self {
        self.focused_item = focused;
        self
    }
    /// Paint the focused trigger state.
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
    /// Paint the hovered trigger state.
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }
    /// The marker shown on a [`checked(true)`](MenuItem::checked) item.
    ///
    /// Any string works, including multi-character pairs like `[x]`; checked
    /// items indent the label by the wider marker plus one space.
    pub const fn selected_marker(mut self, marker: &'a str) -> Self {
        self.glyphs.selected = marker;
        self
    }
    /// The marker shown on a [`checked(false)`](MenuItem::checked) item.
    pub const fn unselected_marker(mut self, marker: &'a str) -> Self {
        self.glyphs.unselected = marker;
        self
    }
    /// Paint the disabled state. A disabled menu never shows its panel.
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Take colors from `theme`.
    pub fn themed(self, theme: &Theme) -> Self {
        self.style(MenuStyle::from_theme(theme))
    }
    /// Use these exact colors.
    pub const fn style(mut self, style: MenuStyle) -> Self {
        self.style = style;
        self
    }
}

impl<T: PartialEq> Widget for MenuWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let trigger = Rect {
            width: trigger_width(self.label).min(area.width),
            height: 1,
            ..area
        };
        paint_trigger(&self, trigger, buf);
        if !self.open || self.disabled {
            return;
        }
        let panel = MenuPanel::new(self.items, self.focused_item, self.glyphs);
        for col in panel.columns(trigger, area) {
            col.render(self.style, buf);
        }
    }
}

fn paint_trigger<T>(widget: &MenuWidget<'_, T>, area: Rect, buf: &mut Buffer) {
    let area = Rect { height: 1, ..area }.intersection(buf.area);
    let style = widget.style;
    let background = style.resolve_surface(widget.focused, widget.hovered, widget.disabled);
    let (label, indicator) = if widget.disabled {
        (style.disabled_foreground, style.disabled_foreground)
    } else if widget.focused || widget.hovered {
        (style.active_trigger_foreground, style.active_indicator)
    } else {
        (style.trigger_foreground, style.indicator)
    };
    buf.set_style(area, Style::new().bg(background));
    buf.set_stringn(
        area.x.saturating_add(1),
        area.y,
        widget.label,
        usize::from(area.width.saturating_sub(4)),
        Style::new().fg(label),
    );
    if area.width >= 2 {
        let glyph = if widget.open && !widget.disabled {
            INDICATOR_OPEN
        } else {
            INDICATOR_CLOSED
        };
        buf.set_string(area.right() - 2, area.y, glyph, Style::new().fg(indicator));
    }
}

/// The trigger half of a [`MenuWidget`], painted across its whole area: what
/// the interactive [`Menu`] paints in its own row.
struct MenuTriggerWidget<'a, T>(MenuWidget<'a, T>);

impl<T> Widget for MenuTriggerWidget<'_, T> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        paint_trigger(&self.0, area, buf);
    }
}

type ReadFn<S, T> = Rc<dyn Fn(&S) -> Option<T>>;
type ReadOpenFn<S> = Rc<dyn Fn(&S) -> bool>;
type OnOpenChangeFn<M> = Rc<dyn Fn(bool) -> M>;
type OpenBinding<S, M> = (ReadOpenFn<S>, OnOpenChangeFn<M>);
type OnChangeFn<T, M> = Rc<dyn Fn(T) -> M>;
type ItemBinding<S, T, M> = (ReadFn<S, T>, OnChangeFn<T, M>);
type StyleFn = Box<dyn Fn(&Theme) -> MenuStyle>;

// The app's markers, shared by every open column.
#[derive(Clone)]
struct Markers {
    selected: Rc<str>,
    unselected: Rc<str>,
}
impl Markers {
    fn glyphs(&self) -> MarkerGlyphs<'_> {
        MarkerGlyphs {
            selected: &self.selected,
            unselected: &self.unselected,
        }
    }
}

/// A one-row menu button with cascading columns declared as popup layers.
///
/// The first column opens below the trigger, or above it when only that side
/// has room. Each submenu opens level with the row that opened it, its border
/// over its parent's, and to the left when the right has no room. When the
/// frame is too narrow for every column, the deepest ones stay and a column's
/// title links back to its parent.
///
/// Vocabulary: the menu *closes* on Esc, Tab-out, or Left at the first
/// column, and is *dismissed* by a press of any button outside its columns
/// (the popup layer's dismiss gesture, which emits the close message without
/// consuming the press). All of these arrive through the [`open`](Self::open)
/// binding as `on_open_change(false)`.
///
/// Open state and item focus (the active item) are app-owned controlled
/// bindings. The active item determines the open path: its column and every
/// ancestor's show. The update handling [`on_select`](Self::on_select) should
/// run the action and close the menu; clearing item focus on close as well
/// makes the menu reopen at its first item.
///
/// Interaction requires [`open`](Self::open), [`item_focus`](Self::item_focus),
/// and [`on_select`](Self::on_select). Without all three the Menu paints its
/// trigger only and is not a focus stop.
///
/// Item values must be unique across every level. Enter, Space, or a vertical
/// step key (Up/Down, `k`/`j`, Ctrl+P/N) opens a closed Menu. While open,
/// navigation moves item focus within a column, Right or `l` enters a
/// submenu, Left or `h` returns to the parent, Enter or Space enters a
/// submenu or selects an action, Esc closes, and the first Tab or `BackTab`
/// closes and consumes that traversal key. The wheel scrolls the column under
/// the pointer and leaves item focus where it is. Other keys and pastes bubble
/// so app shortcuts can handle them; `hint` only prints a shortcut.
///
/// ```
/// use ratcn::{Menu, MenuItem};
/// # struct AppState { open: bool, cursor: Option<u8> }
/// # enum Msg { Open(bool), Focused(u8), Run(u8) }
/// let menu = Menu::new("File", [
///     MenuItem::new(1, "Export").submenu([MenuItem::new(2, "CSV")]),
/// ])
/// .open(|s: &AppState| s.open, Msg::Open)
/// .item_focus(|s: &AppState| s.cursor, Msg::Focused)
/// .on_select(Msg::Run);
/// ```
pub struct Menu<T, S, M> {
    label: String,
    items: Arc<[MenuItem<T>]>,
    open: Option<OpenBinding<S, M>>,
    focused_item: Option<ItemBinding<S, T, M>>,
    select: Option<OnChangeFn<T, M>>,
    markers: Markers,
    style: Option<StyleFn>,
    disabled: bool,
    bounds: Rect,
}
impl<T: fmt::Debug, S, M> fmt::Debug for Menu<T, S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Menu")
            .field("label", &self.label)
            .field("items", &self.items)
            .field("open", &self.open.is_some())
            .field("item_focus", &self.focused_item.is_some())
            .field("on_select", &self.select.is_some())
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}
impl<T, S, M> Menu<T, S, M> {
    /// Construct a Menu with a `label` trigger over `items`.
    ///
    /// Values must be unique across every level; a debug build panics on
    /// duplicates.
    pub fn new(label: impl Into<String>, items: impl IntoIterator<Item = MenuItem<T>>) -> Self {
        Self::from_shared(label, items.into_iter().collect())
    }
    /// Construct a Menu over items the app already holds.
    ///
    /// A Menu is declared again every frame, and [`new`](Self::new) builds its
    /// items again every time. Keep a large menu in app state as an
    /// `Arc<[MenuItem<T>]>` and hand a clone of the pointer here instead.
    pub fn from_shared(label: impl Into<String>, items: Arc<[MenuItem<T>]>) -> Self {
        let radio = MarkerGlyphs::radio();
        Self {
            label: label.into(),
            items,
            open: None,
            focused_item: None,
            select: None,
            markers: Markers {
                selected: radio.selected.into(),
                unselected: radio.unselected.into(),
            },
            style: None,
            disabled: false,
            bounds: Rect::ZERO,
        }
    }
    /// Natural trigger width, including padding and the indicator.
    #[must_use]
    pub fn width(&self) -> u16 {
        trigger_width(&self.label)
    }
    /// Bind the menu's open state and the message that changes it.
    ///
    /// `read` runs against current app state during rendering and event
    /// handling. `on_open_change` receives each requested state: `true` when
    /// the user opens the trigger, `false` when the menu should close.
    ///
    /// This binding is also the component's dismiss channel: Esc, Tab-out,
    /// Left at the first column, and a press outside the columns all arrive
    /// as `on_open_change(false)`, so one message closes the menu no matter
    /// which gesture asked for it.
    #[must_use]
    pub fn open(
        mut self,
        read: impl Fn(&S) -> bool + 'static,
        on_open_change: impl Fn(bool) -> M + 'static,
    ) -> Self {
        self.open = Some((Rc::new(read), Rc::new(on_open_change)));
        self
    }
    /// Bind the active item and the message that moves it.
    ///
    /// `read` returns the active item's value; its ancestors' submenus are
    /// the open path. When it returns `None`, or a value no enabled item
    /// has, an open menu starts from its first enabled item. `on_change`
    /// receives each value reached by keyboard or pointer movement, including
    /// the first item of a submenu being entered; moving never runs an
    /// action.
    #[must_use]
    pub fn item_focus(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_change: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.focused_item = Some((Rc::new(read), Rc::new(on_change)));
        self
    }
    /// The message that runs an action: an enabled item without a submenu,
    /// chosen by Enter, Space, or a primary-button click. Its update should
    /// also close the menu so the complete change is atomic.
    #[must_use]
    pub fn on_select(mut self, on_select: impl Fn(T) -> M + 'static) -> Self {
        self.select = Some(Rc::new(on_select));
        self
    }
    /// The marker shown on a [`checked(true)`](MenuItem::checked) item, instead
    /// of `●`.
    ///
    /// Any string works, including multi-character pairs like `[x]`; checked
    /// items indent the label by the wider marker plus one space.
    #[must_use]
    pub fn selected_marker(mut self, marker: impl Into<String>) -> Self {
        self.markers.selected = marker.into().into();
        self
    }
    /// The marker shown on a [`checked(false)`](MenuItem::checked) item, instead
    /// of `○`.
    #[must_use]
    pub fn unselected_marker(mut self, marker: impl Into<String>) -> Self {
        self.markers.unselected = marker.into().into();
        self
    }
    /// Dim the whole Menu and disable all interaction.
    ///
    /// A disabled Menu, an empty one, or one whose items are all disabled is
    /// excluded from focus traversal and never shows its panel. Disable one
    /// item with [`MenuItem::disabled`].
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Replace the theme-derived style.
    ///
    /// The closure receives the active theme each render, so its result
    /// follows runtime theme changes.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> MenuStyle + 'static) -> Self {
        self.style = Some(Box::new(style));
        self
    }
    fn active(&self) -> bool {
        !self.disabled
            && self.open.is_some()
            && self.focused_item.is_some()
            && self.select.is_some()
            && self.items.iter().any(MenuItem::enabled)
    }
    /// Whether the panel shows: an inactive Menu stays closed whatever its
    /// binding reads.
    fn is_open(&self, state: &S) -> bool {
        self.active() && self.open.as_ref().is_some_and(|(read, _)| read(state))
    }
}
impl<T: Clone + PartialEq + 'static, S: 'static, M: 'static> MeasuredComponent<S, M>
    for Menu<T, S, M>
{
    fn measure(&self) -> Size {
        Size::new(self.width(), 1)
    }
}

// Enter a submenu at its first enabled item, or select an action.
fn activate<T: Clone, M>(item: &MenuItem<T>, focus: &dyn Fn(T) -> M, select: &dyn Fn(T) -> M) -> M {
    if let Some(child) = item
        .children
        .as_ref()
        .and_then(|items| items.iter().find(|c| c.enabled()))
    {
        focus(value_of(child))
    } else {
        select(value_of(item))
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
            self.bounds = Rect::ZERO;
            return;
        }
        self.bounds = bounds;
        if !self.is_open(ctx.state()) {
            return;
        }
        let (Some((open, on_open_change)), Some((read, change)), Some(select)) =
            (&self.open, &self.focused_item, &self.select)
        else {
            return;
        };
        let key = read(ctx.state());
        let panel = MenuPanel::new(&self.items, key.as_ref(), self.markers.glyphs());
        let Some(first) = panel.root(trigger, bounds) else {
            return;
        };
        let style = resolve_style(self.style.as_deref(), ctx.theme, MenuStyle::from_theme);
        let column = PanelColumn {
            items: Arc::clone(&self.items),
            open: Rc::clone(open),
            read: Rc::clone(read),
            bounds,
            area: first.area,
            leftward: false,
            depth: first.depth,
            offset: first.offset,
            parents: Vec::new(),
            change: Rc::clone(change),
            select: Rc::clone(select),
            markers: self.markers.clone(),
            style,
        };
        let dismiss = Rc::clone(on_open_change);
        column.open(
            ctx,
            PopupOptions::default().on_dismiss(move || dismiss(false)),
        );
    }
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let area = fixed_height(ctx.area(), 1);
        let style = resolve_style(self.style.as_deref(), ctx.theme, MenuStyle::from_theme);
        // Hover fill and hand only where a click opens the menu.
        let toggles = self.active();
        let trigger = MenuWidget::new(&self.label, &self.items)
            .open(self.is_open(ctx.state()))
            .focused(ctx.focused())
            .hovered(ctx.hovered() && toggles)
            .disabled(self.disabled)
            .style(style);
        ctx.widget(MenuTriggerWidget(trigger), area);
        if toggles {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        if matches!(event, Event::Mouse(m) if m.kind == MouseKind::Down(MouseButton::Left)) {
            // An outside press can dismiss the popup before Click arrives.
            // Only a press on a live, closed trigger may open it on release.
            let can_open = !self.bounds.is_empty() && self.active() && !self.is_open(state);
            PressedItem::press(ctx, Some(can_open));
            return EventResult::Ignored;
        }
        if !self.active() {
            return EventResult::Ignored;
        }
        let (Some((_, toggle)), Some((read, change)), Some(select)) =
            (&self.open, &self.focused_item, &self.select)
        else {
            return EventResult::Ignored;
        };
        let open = self.is_open(state);
        if self.bounds.is_empty() {
            return if matches!(event, Event::Key(key) if key.code == KeyCode::Esc && !key.modifiers.any())
                && open
            {
                EventResult::Emit(toggle(false))
            } else {
                EventResult::Ignored
            };
        }
        let key = match event {
            Event::Mouse(m) if m.kind == MouseKind::Click(MouseButton::Left) => {
                return if PressedItem::releases_on(ctx, Some(&true)) {
                    EventResult::Emit(toggle(true))
                } else {
                    EventResult::Consumed
                };
            }
            Event::Key(key) => *key,
            _ => return EventResult::Ignored,
        };
        if !open {
            return if linear_nav::is_step_key(key, Axis::Vertical)
                || (!key.modifiers.any() && matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')))
            {
                EventResult::Emit(toggle(true))
            } else {
                EventResult::Ignored
            };
        }
        if key.traversal_step().is_some() {
            return EventResult::Emit(toggle(false));
        }
        let panel = MenuPanel::new(&self.items, read(state).as_ref(), self.markers.glyphs());
        let levels = &panel.levels;
        let Some(level) = levels.last() else {
            return EventResult::Ignored;
        };
        let current = &level.items[level.current];
        // A submenu can use the full frame height, unless the frame is so
        // narrow that it replaces the root. Use the same layout as paint,
        // including when a key entered a new column since the last redraw.
        let page = if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) || key.modifiers.ctrl
        {
            panel
                .columns(ctx.area(), self.bounds)
                .last()
                .map_or(1, |col| usize::from(col.area.height.saturating_sub(2)))
        } else {
            1
        };
        if let Some(nav) = linear_nav::nav_key_target(
            key,
            Axis::Vertical,
            level.items.len(),
            Some(level.current),
            page,
            |i| !level.items[i].enabled(),
        ) {
            return match nav {
                NavOutcome::Stay => EventResult::Consumed,
                NavOutcome::Move(i) => EventResult::Emit(change(value_of(&level.items[i]))),
            };
        }
        if key.modifiers.any() {
            return EventResult::Ignored;
        }
        match key.code {
            KeyCode::Esc => EventResult::Emit(toggle(false)),
            KeyCode::Left | KeyCode::Char('h') => EventResult::Emit(
                levels
                    .iter()
                    .rev()
                    .nth(1)
                    .map_or_else(|| toggle(false), |l| change(value_of(&l.items[l.current]))),
            ),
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
    items: Arc<[MenuItem<T>]>,
    open: ReadOpenFn<S>,
    read: ReadFn<S, T>,
    bounds: Rect,
    area: Rect,
    leftward: bool,
    depth: usize,
    offset: usize,
    // The open submenus as declared: the active key of every level but the
    // deepest.
    parents: Vec<Option<T>>,
    change: OnChangeFn<T, M>,
    select: OnChangeFn<T, M>,
    markers: Markers,
    style: MenuStyle,
}
// The wheel can move a column's viewport independently of its cursor. A new
// active item or changed list releases the hold. Not `WheelHold`: that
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
    // The open columns for the live state.
    fn panel(&self, state: &S) -> MenuPanel<'_, T> {
        MenuPanel::new(
            &self.items,
            (self.read)(state).as_ref(),
            self.markers.glyphs(),
        )
    }
    // This column as declared, or `None` once the live path no longer matches
    // the declared one: a column in the same rect may now show other items.
    fn column<'w>(&self, panel: &'w MenuPanel<'_, T>) -> Option<Column<'w, T>> {
        if panel.levels.len() != self.parents.len() + 1
            || panel
                .levels
                .iter()
                .zip(&self.parents)
                .any(|(l, key)| l.items[l.current].value != *key)
        {
            return None;
        }
        Some(Column {
            area: self.area,
            level: panel.levels.get(self.depth)?,
            depth: self.depth,
            offset: self.offset,
            deepest: self.depth + 1 == panel.levels.len(),
            leftward: self.leftward,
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
    // Whether the submenu `open` adds to this column would show under `pos`.
    fn submenu_covers(&self, open: &MenuPanel<'_, T>, pos: Position) -> bool {
        let depth = self.depth + 1;
        let (Some(level), Some(next)) = (open.levels.get(self.depth), open.levels.get(depth))
        else {
            return false;
        };
        let mut here = Column::new(self.area, level, self.depth, false);
        here.offset = self.offset;
        here.leftward = self.leftward;
        here.submenu(next, depth, self.bounds, true)
            .area
            .contains(pos)
    }
    fn hover(&self, item: &MenuItem<T>, panel: &MenuPanel<'_, T>, pos: Position) -> EventResult<M> {
        let current = |l: &Level<'_, T>| l.items[l.current].value == item.value;
        if panel.levels[..panel.levels.len() - 1].iter().any(current) {
            return EventResult::Consumed;
        }
        // Never replace or cover the hovered row under a stationary pointer:
        // the next click would run a child. There a click or Right enters the
        // child instead.
        if let Some(child) = item
            .children
            .as_ref()
            .and_then(|items| items.iter().find(|c| c.enabled()))
        {
            // Open only if the shown columns, and so this one, stay put and
            // the submenu leaves the pointer on the hovered row.
            let first = |p: &MenuPanel<'_, T>| p.fit(self.bounds.width).0;
            let child_key = value_of(child);
            let open = MenuPanel::new(&self.items, Some(&child_key), self.markers.glyphs());
            if first(&open) == first(panel) && !self.submenu_covers(&open, pos) {
                return EventResult::Emit((self.change)(child_key));
            }
        }
        if panel.levels.last().is_some_and(current) {
            EventResult::Consumed
        } else {
            EventResult::Emit((self.change)(value_of(item)))
        }
    }
}
impl<T: Clone + PartialEq + 'static, S: 'static, M: 'static> Component<S, M>
    for PanelColumn<T, S, M>
{
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        // The popup declares in screen coordinates; the area it was laid out
        // with may be in a scrolled viewport's.
        self.area = ctx.area();
        self.bounds = ctx.frame_area();
        let items = Arc::clone(&self.items);
        let markers = self.markers.clone();
        let panel = MenuPanel::new(&items, (self.read)(ctx.state()).as_ref(), markers.glyphs());
        let levels = &panel.levels;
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
            items: Arc::clone(&self.items),
            open: Rc::clone(&self.open),
            read: Rc::clone(&self.read),
            bounds: self.bounds,
            area: col.area,
            leftward: col.leftward,
            depth,
            offset: col.offset,
            parents: Vec::new(),
            change: Rc::clone(&self.change),
            select: Rc::clone(&self.select),
            markers: self.markers.clone(),
            style: self.style,
        }
        .open(ctx, PopupOptions::default());
    }
    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let panel = self.panel(ctx.state());
        let Some(col) = self.column(&panel) else {
            return;
        };
        if ctx.hover_position().is_some_and(|p| col.hit(p).is_some()) {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
        let style = self.style;
        ctx.with_buffer(col.area, |_, buf| col.render(style, buf));
    }
    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        if !(self.open)(state) {
            return EventResult::Ignored;
        }
        let Event::Mouse(m) = event else {
            return EventResult::Ignored;
        };
        let panel = self.panel(state);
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
        let pos = Position::new(m.column, m.row);
        let hit = col.hit(pos);
        let target = hit.map(|(i, back)| (i.value.clone(), back));
        match m.kind {
            MouseKind::Moved => {
                if let Some((item, false)) = hit {
                    return self.hover(item, &panel, pos);
                }
            }
            MouseKind::Down(MouseButton::Left) => PressedItem::press(ctx, target),
            MouseKind::Click(MouseButton::Left)
                if PressedItem::releases_on(ctx, target.as_ref()) =>
            {
                if let Some((item, back)) = hit {
                    return EventResult::Emit(if back {
                        (self.change)(value_of(item))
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
    use crate::test_support::{Driver, assert_border, key, mouse};

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Open(bool),
        Focus(u8),
        Run(u8),
    }
    // Whether the menu is open, and its active item.
    type State = (bool, Option<u8>);
    const fn open(key: u8) -> State {
        (true, Some(key))
    }
    fn bind(menu: Menu<u8, State, Msg>) -> Menu<u8, State, Msg> {
        menu.open(|s: &State| s.0, Msg::Open)
            .item_focus(|s: &State| s.1, Msg::Focus)
            .on_select(Msg::Run)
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
    fn draw(c: &mut DeclareCtx<'_, State, Msg>) {
        c.component(
            "menu",
            bind(Menu::new("More", entries())),
            Rect::new(2, 1, 10, 1),
        );
    }
    // The columns for `key` painted from the top of `bounds`, as a submenu
    // test wants to read them.
    fn columns(items: &[MenuItem<u8>], key: u8, bounds: Rect) -> Buffer {
        let mut buf = Buffer::empty(bounds);
        let anchor = Rect::new(bounds.x, bounds.y, 0, 0);
        for col in MenuPanel::new(items, Some(&key), MarkerGlyphs::radio()).columns(anchor, bounds)
        {
            col.render(MenuStyle::fallback(), &mut buf);
        }
        buf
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
        assert_eq!(d.cell(18, 0).symbol(), INDICATOR_CLOSED);
        assert_eq!(d.event(key(KeyCode::Enter), &()), EventResult::Ignored);
        let items = entries();
        assert_eq!(MenuWidget::new("More", &items).style, colors);
        let theme = Theme::nord();
        assert_eq!(
            MenuWidget::new("More", &items).themed(&theme).style,
            MenuStyle::from_theme(&theme)
        );
    }

    #[test]
    fn every_binding_is_needed_to_open() {
        // Without `open`, nothing can say the menu is open, so it takes no
        // keys and is no focus stop, however the other bindings read.
        let mut d = Driver::new(20, 5);
        d.render(&open(1), |c| {
            let menu = Menu::new("More", entries())
                .item_focus(|s: &State| s.1, Msg::Focus)
                .on_select(Msg::Run);
            assert!(!menu.scope_options(&open(1)).focusable);
            c.component("menu", menu, Rect::new(0, 0, 8, 1));
        });
        assert_eq!(d.event(key(KeyCode::Enter), &open(1)), EventResult::Ignored);
        assert!(!d.row(1).contains("File"), "{:?}", d.row(1));
    }

    #[test]
    fn a_closed_menu_opens_through_its_binding_and_bubbles_other_keys() {
        let mut d = Driver::new(40, 8);
        d.render(&(false, Some(4)), draw);
        assert!(!d.row(2).contains("File"), "closed: no panel");
        assert_eq!(d.cell(10, 1).symbol(), INDICATOR_CLOSED);
        for code in [
            KeyCode::Enter,
            KeyCode::Char(' '),
            KeyCode::Down,
            KeyCode::Char('k'),
        ] {
            assert_eq!(
                d.event(key(code), &(false, Some(4))),
                EventResult::Emit(Msg::Open(true))
            );
        }
        for code in [
            KeyCode::Esc,
            KeyCode::Tab,
            KeyCode::Right,
            KeyCode::Char('x'),
        ] {
            assert_eq!(d.event(key(code), &(false, Some(4))), EventResult::Ignored);
        }
        d.event(
            mouse(MouseKind::Down(MouseButton::Left), 4, 1),
            &(false, None),
        );
        assert_eq!(
            d.event(
                mouse(MouseKind::Up(MouseButton::Left), 4, 1),
                &(false, None)
            ),
            EventResult::Emit(Msg::Open(true))
        );
        // Opened without an active item, the menu starts at its first one.
        d.render(&(true, None), draw);
        assert_eq!(d.cell(10, 1).symbol(), INDICATOR_OPEN);
        assert!(d.row(3).contains("File"), "{:?}", d.row(3));
        assert!(!d.row(3).contains("Share"), "only the first column opens");
    }

    #[test]
    fn a_disabled_menu_never_shows_its_panel() {
        let mut d = Driver::new(40, 8);
        d.render(&open(4), |c| {
            c.component(
                "menu",
                bind(Menu::new("More", entries())).disabled(true),
                Rect::new(2, 1, 10, 1),
            );
        });
        assert!(!d.row(2).contains("File"), "{:?}", d.row(2));
        assert_eq!(d.cell(10, 1).symbol(), INDICATOR_CLOSED);
        assert_eq!(d.event(key(KeyCode::Esc), &open(4)), EventResult::Ignored);
    }

    #[test]
    fn a_disabled_trigger_cannot_start_an_opening_click() {
        let mut d = Driver::new(30, 8);
        let closed = (false, None);
        d.render(&closed, |c| {
            c.component(
                "menu",
                bind(Menu::new("More", entries())).disabled(true),
                Rect::new(2, 1, 10, 1),
            );
        });
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 1), &closed);
        d.render(&closed, draw);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 1), &closed),
            EventResult::Emit(_)
        ));
    }

    #[test]
    fn paging_a_submenu_uses_its_own_height_even_before_redraw() {
        // The trigger leaves room for three rows below. A second column
        // alongside the first can use all five interior rows of the frame.
        for (width, page) in [(40, 5), (18, 3)] {
            let mut d = Driver::new(width, 7);
            d.render(&open(20), |c| {
                let children = (0..10).map(|id| MenuItem::new(id, format!("Run {id}")));
                let menu = bind(Menu::new(
                    "More",
                    [MenuItem::new(20, "Run").submenu(children)],
                ));
                c.component("menu", menu, Rect::new(2, 1, 10, 1));
            });
            assert_eq!(
                d.event(key(KeyCode::Right), &open(20)),
                EventResult::Emit(Msg::Focus(0))
            );
            assert_eq!(
                d.event(key(KeyCode::PageDown), &open(0)),
                EventResult::Emit(Msg::Focus(page))
            );
        }
    }

    #[test]
    fn paging_after_open_and_wheel_hits_use_the_actual_window() {
        let mut d = Driver::new(30, 7);
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            c.component(
                "menu",
                bind(Menu::new(
                    "More",
                    (0..10).map(|id| MenuItem::new(id, format!("Run {id}"))),
                )),
                Rect::new(2, 1, 10, 1),
            );
        };
        d.render(&(false, None), draw);
        assert_eq!(
            d.event(key(KeyCode::Enter), &(false, None)),
            EventResult::Emit(Msg::Open(true))
        );
        // Two events without a redraw: the open state has not been declared.
        assert_eq!(
            d.event(key(KeyCode::PageDown), &(true, None)),
            EventResult::Emit(Msg::Focus(3))
        );
        d.render(&open(0), draw);
        d.event(
            mouse(
                MouseKind::Scroll(crate::runtime::ScrollDirection::Down),
                5,
                3,
            ),
            &open(0),
        );
        d.render(&open(0), draw);
        assert!(d.row(3).contains("Run 3"));
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 3), &open(0));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 3), &open(0)),
            EventResult::Emit(Msg::Run(3))
        );
    }

    #[test]
    fn hover_opens_a_submenu_but_a_stale_column_cannot_commit() {
        let mut d = Driver::new(48, 9);
        d.render(&open(6), draw);
        assert_eq!(
            d.event(mouse(MouseKind::Moved, 5, 3), &open(6)),
            EventResult::Emit(Msg::Focus(3))
        );
        d.render(&open(4), draw);
        d.event(mouse(MouseKind::Down(MouseButton::Left), 33, 3), &open(4));
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 33, 3), &open(6)),
            EventResult::Emit(_)
        ));
    }

    // App content under the menu that answers hover with its own message.
    struct Probe;
    impl Component<State, Msg> for Probe {
        fn declare(&mut self, _: &mut DeclareCtx<'_, State, Msg>) {}
        fn handle_event(&mut self, e: &Event, _: &State, _: &mut EventCtx<'_>) -> EventResult<Msg> {
            match e {
                Event::Mouse(m) if m.kind == MouseKind::Moved => EventResult::Emit(Msg::Run(99)),
                _ => EventResult::Ignored,
            }
        }
    }

    // A scrolled viewport lays its content out in coordinates of its own,
    // while a popup paints and takes the pointer in the screen's.
    #[test]
    fn a_menu_in_a_scrolled_viewport_opens_at_its_trigger_and_takes_clicks() {
        let mut d = Driver::new(60, 14);
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            let content = crate::ScrollArea::new(60)
                .scroll(|_: &State| 10, |_| Msg::Open(false))
                .content(|c| {
                    let trigger = Rect::new(2, c.area().y + 12, 10, 1);
                    c.component("menu", bind(Menu::new("More", entries())), trigger);
                });
            c.component("scroll", content, c.area());
        };
        let left = MouseButton::Left;
        // The trigger shows on row 2, so its first item belongs on row 4.
        for (state, column, row, label, run) in
            [(open(6), 4, 6, "Print", 6), (open(4), 31, 5, "Email", 4)]
        {
            d.render(&state, draw);
            assert!(d.row(2).contains("More"));
            assert!(d.row(4).contains("File"), "{:?}", d.row(4));
            assert!(d.row(row).contains(label), "{:?}", d.row(row));
            d.event(mouse(MouseKind::Down(left), column, row), &state);
            assert_eq!(
                d.event(mouse(MouseKind::Up(left), column, row), &state),
                EventResult::Emit(Msg::Run(run))
            );
        }
    }

    // A submenu that fits on neither side is pushed over its parent. Opening
    // it under the pointer would turn a click on the parent into a click on
    // whatever child landed there.
    #[test]
    fn hover_does_not_open_a_submenu_over_the_pointer() {
        let mut d = Driver::new(60, 8);
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            let long = MenuItem::new(3, "a long name ".repeat(2));
            let menu = Menu::new(
                "File",
                [
                    MenuItem::new(1, "New"),
                    MenuItem::new(2, "Recent").submenu([long]),
                ],
            );
            c.component("menu", bind(menu), Rect::new(22, 0, 8, 1));
        };
        let left = MouseButton::Left;
        // Open, the submenu starts at column 30, over the end of its parent.
        d.render(&open(3), draw);
        assert_eq!(d.cell(30, 2).symbol(), "╭");
        d.render(&open(1), draw);
        // Left of that, hovering opens it; under it, only the cursor moves.
        for (column, to) in [(24, 3), (32, 2)] {
            assert_eq!(
                d.event(mouse(MouseKind::Moved, column, 3), &open(1)),
                EventResult::Emit(Msg::Focus(to))
            );
        }
        // A click there then enters the submenu rather than running its child.
        d.render(&open(2), draw);
        d.event(mouse(MouseKind::Down(left), 32, 3), &open(2));
        assert_eq!(
            d.event(mouse(MouseKind::Up(left), 32, 3), &open(2)),
            EventResult::Emit(Msg::Focus(3))
        );
    }

    #[test]
    fn cells_around_a_column_belong_to_the_app() {
        // Each column covers only its own rows. Email's opens level with
        // Share, so the app shows through above and beneath it and must act
        // like it.
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            c.component("app", Probe, c.area());
            draw(c);
        };
        let mut d = Driver::new(48, 9);
        d.render(&open(4), draw);
        assert!(d.row(5).contains("Print    P ╰"), "{:?}", d.row(5));
        for (x, y) in [(35, 2), (35, 6)] {
            assert_eq!(d.cell(x, y).symbol(), " ");
            assert_eq!(
                d.event(mouse(MouseKind::Moved, x, y), &open(4)),
                EventResult::Emit(Msg::Run(99)),
                "hover reaches what is visibly there"
            );
            assert_eq!(
                d.event(mouse(MouseKind::Down(MouseButton::Left), x, y), &open(4)),
                EventResult::Emit(Msg::Open(false)),
                "a press there is outside the menu"
            );
            d.event(
                mouse(MouseKind::Up(MouseButton::Left), x, y),
                &(false, Some(4)),
            );
            d.render(&open(4), draw);
        }
        // A press in a nested column is still inside the menu.
        assert_eq!(
            d.event(mouse(MouseKind::Down(MouseButton::Left), 35, 4), &open(4)),
            EventResult::Consumed
        );
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 35, 4), &open(4)),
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
            d.render(&open(3), |c| {
                let style = MenuStyle::from_theme(&theme);
                let menu = bind(Menu::new("More", items.clone())).style(move |_| style);
                c.component("menu", menu, Rect::new(1, 1, 8, 1));
            });
            let name = theme.name;
            // Focus stays on the trigger while open: it and the panel read as
            // one surface, exactly as an open select does.
            assert_eq!(d.cell(2, 1).bg, select.panel_background, "{name} trigger");
            assert_eq!(d.cell(7, 1).symbol(), INDICATOR_OPEN, "{name} indicator");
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
        d.render(&(true, None), |c| {
            let menu = bind(Menu::new(
                "工具",
                [
                    MenuItem::heading("Tasks"),
                    MenuItem::separator(),
                    MenuItem::new(1, "Go").checked(true),
                ],
            ));
            assert_eq!(menu.measure(), Size::new(8, 1));
            c.component("menu", menu, Rect::new(0, 0, 8, 1));
        });
        assert_eq!(
            d.event(key(KeyCode::Enter), &(true, None)),
            EventResult::Emit(Msg::Run(1)),
            "the active item starts past the heading and separator"
        );
    }

    #[test]
    fn rapid_keys_follow_the_live_path_and_never_run_a_branch() {
        let mut d = Driver::new(46, 8);
        d.render(&(false, None), draw);
        for (start, code, end) in [
            (open(1), KeyCode::Down, Msg::Focus(6)),
            (open(1), KeyCode::Right, Msg::Focus(3)),
            (open(3), KeyCode::Enter, Msg::Focus(4)),
            (open(4), KeyCode::Esc, Msg::Open(false)),
            (open(3), KeyCode::Left, Msg::Focus(1)),
            (open(1), KeyCode::Left, Msg::Open(false)),
            (open(1), KeyCode::Esc, Msg::Open(false)),
            (open(4), KeyCode::Tab, Msg::Open(false)),
            (open(4), KeyCode::Enter, Msg::Run(4)),
            // No active item: the first enabled one, File, takes the key.
            ((true, None), KeyCode::Right, Msg::Focus(3)),
            // A disabled one is stale in the same way.
            (open(2), KeyCode::Enter, Msg::Focus(3)),
        ] {
            assert_eq!(
                d.event(key(code), &start),
                EventResult::Emit(end),
                "{start:?} {code:?}"
            );
        }
        assert_eq!(
            d.event(key(KeyCode::Right), &open(6)),
            EventResult::Consumed
        );
        assert_eq!(
            d.event(key(KeyCode::Char('x')), &open(6)),
            EventResult::Ignored
        );
    }

    #[test]
    fn narrow_popup_shows_deepest_panel_and_clickable_way_back() {
        let mut d = Driver::new(16, 7);
        d.render(&open(4), draw);
        assert!(d.row(2).contains("Share"));
        assert!(d.row(3).contains("Email"));
        for (row, msg) in [(2, Msg::Focus(3)), (3, Msg::Run(4))] {
            d.event(mouse(MouseKind::Down(MouseButton::Left), 5, row), &open(4));
            assert_eq!(
                d.event(mouse(MouseKind::Up(MouseButton::Left), 5, row), &open(4)),
                EventResult::Emit(msg)
            );
        }
    }

    #[test]
    fn outside_press_dismisses_and_a_closed_panel_cannot_commit() {
        let mut d = Driver::new(44, 8);
        d.render(&open(1), draw);
        assert_eq!(
            d.event(mouse(MouseKind::Down(MouseButton::Left), 30, 4), &open(1)),
            EventResult::Emit(Msg::Open(false))
        );
        let closed = (false, Some(1));
        d.event(mouse(MouseKind::Down(MouseButton::Left), 4, 5), &closed);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 4, 5), &closed),
            EventResult::Emit(_)
        ));
    }

    #[test]
    fn press_cannot_slide_to_another_action() {
        let mut d = Driver::new(44, 8);
        d.render(&open(1), draw);
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 3), &open(1));
        d.render(&open(6), draw);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 5), &open(6)),
            EventResult::Emit(_)
        ));
    }

    #[test]
    fn clicking_the_open_trigger_dismisses_without_reopening_on_release() {
        let mut d = Driver::new(42, 8);
        d.render(&open(3), draw);
        assert_eq!(
            d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 1), &open(3)),
            EventResult::Emit(Msg::Open(false))
        );
        d.render(&(false, Some(3)), draw);
        assert!(!matches!(
            d.event(
                mouse(MouseKind::Up(MouseButton::Left), 5, 1),
                &(false, Some(3))
            ),
            EventResult::Emit(_)
        ));
    }

    #[test]
    fn overflow_and_offsets_keep_every_painted_action_on_its_own_hit_target() {
        let entries = entries();
        let panel = MenuPanel::new(&entries, Some(&4), MarkerGlyphs::radio());
        for width in 3..=48 {
            for height in 4..=9 {
                let bounds = Rect::new(4, 2, width, height);
                let trigger = Rect::new(bounds.right() - 2, bounds.bottom() - 1, 2, 1);
                let columns = panel.columns(trigger, bounds);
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
        d.render(&open(6), draw);
        assert_eq!(d.event(key(KeyCode::Enter), &open(6)), EventResult::Ignored);
        assert_eq!(
            d.event(key(KeyCode::Esc), &open(6)),
            EventResult::Emit(Msg::Open(false))
        );
    }

    #[test]
    fn a_long_back_link_fits_without_resizing_the_parent() {
        let items = [MenuItem::new(1, "Engineering").submenu([MenuItem::new(2, "Sam")])];
        let bounds = Rect::new(0, 0, 50, 7);
        let anchor = Rect::new(0, 0, 0, 0);
        let top = MenuPanel::new(&items, Some(&1), MarkerGlyphs::radio());
        let nested = MenuPanel::new(&items, Some(&2), MarkerGlyphs::radio());
        assert_eq!(
            top.columns(anchor, bounds)[0].area,
            nested.columns(anchor, bounds)[0].area
        );
        // The standalone widget paints its trigger, then the columns below.
        let mut buf = Buffer::empty(bounds);
        MenuWidget::new("Team", &items)
            .open(true)
            .focused_item(Some(&2))
            .render(bounds, &mut buf);
        let row = |y: u16| -> String { (0..50u16).map(|x| buf[(x, y)].symbol()).collect() };
        assert!(row(0).starts_with(" Team ∧ "), "{:?}", row(0));
        assert!(row(1).contains("< Engineering "), "{:?}", row(1));
    }

    #[test]
    fn standalone_widget_paints_its_trigger_states_and_no_panel_when_closed() {
        let items = entries();
        let style = MenuStyle::fallback();
        let paint = |widget: MenuWidget<'_, u8>| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 40, 6));
            widget.render(buf.area, &mut buf);
            buf
        };
        let closed = paint(MenuWidget::new("More", &items).focused_item(Some(&4)));
        assert_eq!(closed[(6, 0)].symbol(), INDICATOR_CLOSED);
        assert_eq!(closed[(8, 0)].symbol(), " ", "as wide as its label");
        assert!((0..40).all(|x| closed[(x, 1)].symbol() == " "), "no panel");
        let hovered = paint(MenuWidget::new("More", &items).hovered(true).focused(true));
        assert_eq!(hovered[(0, 0)].bg, style.hovered_trigger_background);
        let disabled = paint(MenuWidget::new("More", &items).open(true).disabled(true));
        assert_eq!(disabled[(1, 0)].fg, style.disabled_foreground);
        assert_eq!(disabled[(6, 0)].symbol(), INDICATOR_CLOSED);
        assert!((0..40).all(|x| disabled[(x, 1)].symbol() == " "));
    }

    #[test]
    fn standalone_panel_fits_above_trigger_and_opens_leftward_at_the_edge() {
        let items = entries();
        let panel = MenuPanel::new(&items, Some(&4), MarkerGlyphs::radio());
        let bounds = Rect::new(5, 2, 43, 9);
        let columns = panel.columns(Rect::new(35, 10, 10, 1), bounds);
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
        // The submenu paints its own corner over the root's.
        assert_eq!(buf[(file.x, file.y)].symbol(), "╮");
    }

    /// Every color on a filled row or trigger is that fill's own: the marker
    /// and the arrow of a resting one can vanish there.
    #[test]
    fn markers_and_the_arrow_follow_the_fill_under_them() {
        let style = MenuStyle {
            focused_option_foreground: Color::Rgb(1, 0, 0),
            active_indicator: Color::Rgb(2, 0, 0),
            ..MenuStyle::from_theme(&Theme::default_dark())
        };
        let items = [
            MenuItem::new(1, "On").checked(true),
            MenuItem::new(2, "Off").checked(true),
        ];
        let area = Rect::new(0, 0, 20, 6);
        let mut buf = Buffer::empty(area);
        MenuWidget::new("Go", &items)
            .open(true)
            .focused(true)
            .focused_item(Some(&1))
            .style(style)
            .render(area, &mut buf);
        let color = |symbol: &str| -> Vec<Color> {
            let cells = buf.content().iter();
            cells
                .filter(|cell| cell.symbol() == symbol)
                .map(|cell| cell.fg)
                .collect()
        };
        assert_eq!(
            color(MarkerGlyphs::radio().marker(true)),
            [style.focused_option_foreground, style.selected_marker]
        );
        assert_eq!(color(INDICATOR_OPEN), [style.active_indicator]);
    }

    #[test]
    fn fallback_title_and_open_row_stay_readable() {
        let items = entries();
        let buf = columns(&items, 4, Rect::new(0, 0, 60, 6));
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
    fn a_destructive_item_is_red_at_rest_and_reads_like_any_other_under_the_cursor() {
        // No red reads on cyan, the fallback cursor, nor on every theme's
        // cursor and open fills.
        let items = [
            MenuItem::new(1, "Delete").destructive(true),
            MenuItem::new(2, "Purge")
                .destructive(true)
                .submenu([MenuItem::new(3, "All")]),
        ];
        for style in [
            MenuStyle::fallback(),
            MenuStyle::from_theme(&Theme::default_dark()),
        ] {
            let paint = |key| {
                let mut buf = Buffer::empty(Rect::new(0, 0, 40, 4));
                let anchor = Rect::new(0, 0, 0, 0);
                for col in MenuPanel::new(&items, Some(&key), MarkerGlyphs::radio())
                    .columns(anchor, buf.area)
                {
                    col.render(style, &mut buf);
                }
                buf
            };
            let cursor = paint(1);
            assert_eq!(cursor[(2, 1)].fg, style.focused_option_foreground);
            assert_eq!(cursor[(2, 2)].fg, style.destructive, "at rest");
            let open = paint(3);
            assert_eq!(open[(2, 2)].bg, style.open_option_background);
            assert_eq!(open[(2, 2)].fg, style.focused_option_foreground);
        }
    }

    #[test]
    fn upward_panel_keeps_the_root_on_the_trigger_and_hover_opens_a_taller_submenu() {
        let items = [
            MenuItem::new(1, "Edit"),
            MenuItem::new(2, "More")
                .submenu((10..16).map(|id| MenuItem::new(id, format!("Item {id}")))),
        ];
        let trigger = Rect::new(2, 11, 10, 1);
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            c.component("menu", bind(Menu::new("More", items.clone())), trigger);
        };
        let mut d = Driver::new(48, 12);
        // Open the submenu: the root column's bottom border sits on row 10.
        d.render(&open(10), draw);
        assert!(d.row(10).starts_with("  ╰"), "{:?}", d.row(10));
        assert!(d.row(9).contains("More"));
        assert!(d.row(8).contains("Edit"));
        // With only the root open, hovering More opens the taller submenu
        // because the root column does not move.
        d.render(&open(1), draw);
        assert!(d.row(9).contains("More"));
        assert_eq!(
            d.event(mouse(MouseKind::Moved, 5, 9), &open(1)),
            EventResult::Emit(Msg::Focus(10))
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
            let panel = MenuPanel::new(items, Some(key), MarkerGlyphs::radio());
            let columns = panel.columns(anchor, bounds);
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
        let columns_at = areas(&items, &10);
        assert_eq!(columns_at[1].y + 1, columns_at[0].y + 3);
        // The submenu paints its own border over the shared column.
        let buf = columns(&items, 10, bounds);
        let row = |y| -> String { (0..30u16).map(|x| buf[(x, y)].symbol()).collect() };
        assert!(row(3).starts_with("│ Move     > │ Item 10"), "{:?}", row(3));
        assert!(row(2).starts_with("│ More       ╭ < Move"), "{:?}", row(2));
        assert!(row(4).starts_with("╰────────────│"), "{:?}", row(4));
        assert!(row(5).starts_with("             │"), "{:?}", row(5));
    }

    #[test]
    fn a_submenu_shifts_up_to_stay_on_screen_but_never_above_it() {
        let items = third();
        let panel = MenuPanel::new(&items, Some(&10), MarkerGlyphs::radio());
        let anchor = Rect::new(2, 1, 10, 1);
        // Move's row is 5; its 8-row column would end at 12.
        let bounds = Rect::new(0, 0, 40, 10);
        let columns = panel.columns(anchor, bounds);
        assert_eq!(columns[1].area, Rect::new(15, 2, 14, 8));
        // Shorter than the column: it fills the area from the top, scrolled
        // to its cursor.
        let bounds = Rect::new(0, 0, 40, 7);
        let columns = panel.columns(anchor, bounds);
        assert_eq!(columns[1].area, Rect::new(15, 0, 14, 7));
        assert_eq!(columns[1].offset, 0);
    }

    #[test]
    fn hover_opens_a_submenu_from_a_lower_row_and_its_overlap_cell_is_on_top() {
        let items = third();
        let draw = |c: &mut DeclareCtx<'_, State, Msg>| {
            c.component(
                "menu",
                bind(Menu::new("More", items.clone())),
                Rect::new(2, 1, 10, 1),
            );
        };
        let mut d = Driver::new(40, 12);
        d.render(&open(1), draw);
        assert_eq!(
            d.event(mouse(MouseKind::Moved, 5, 5), &open(1)),
            EventResult::Emit(Msg::Focus(10))
        );
        d.render(&open(10), draw);
        assert!(d.row(5).contains("Move     > │ Item 10"), "{:?}", d.row(5));
        // (15, 4) is the root's right border under the submenu's back link: the
        // press belongs to the submenu.
        assert_eq!(d.cell(15, 4).symbol(), "╭");
        d.event(mouse(MouseKind::Down(MouseButton::Left), 15, 4), &open(10));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 15, 4), &open(10)),
            EventResult::Emit(Msg::Focus(2))
        );
        // Beside the overlap, the parent still answers.
        d.event(mouse(MouseKind::Down(MouseButton::Left), 5, 3), &open(10));
        assert_eq!(
            d.event(mouse(MouseKind::Up(MouseButton::Left), 5, 3), &open(10)),
            EventResult::Emit(Msg::Run(1))
        );
    }

    /// The style picks the glyphs of every column's border and of the
    /// separators, which meet it at both ends: a heavy box crossed by a thin
    /// line would look broken. Left alone the box stays rounded.
    #[test]
    fn the_style_picks_the_border_and_separator_glyphs() {
        // The first column is 14 by 5, below the trigger. The submenu opens
        // level with its first row, over its right border.
        fn assert_glyphs(buffer: &Buffer, style: BorderStyle) {
            let set = style.to_border_set();
            assert_eq!(buffer[(0, 1)].symbol(), set.top_left);
            assert_eq!(buffer[(0, 5)].symbol(), set.bottom_left);
            for x in 1..13 {
                assert_eq!(buffer[(x, 3)].symbol(), set.horizontal_top, "{style:?}");
            }
            assert_border(buffer, Rect::new(13, 1, 20, 3), style);
        }
        let theme = Theme::default_dark();
        let items = [
            MenuItem::new(1, "Share").submenu([MenuItem::new(2, "Email the team")]),
            MenuItem::separator(),
            MenuItem::new(3, "Print"),
        ];
        let area = Rect::new(0, 0, 40, 6);
        for (style, border) in [
            (MenuStyle::fallback(), BorderStyle::Rounded),
            (MenuStyle::from_theme(&theme), BorderStyle::Rounded),
            (
                MenuStyle {
                    border_style: BorderStyle::Single,
                    ..MenuStyle::fallback()
                },
                BorderStyle::Single,
            ),
        ] {
            let mut buf = Buffer::empty(area);
            MenuWidget::new("More", &items)
                .open(true)
                .focused_item(Some(&2))
                .style(style)
                .render(area, &mut buf);
            assert_glyphs(&buf, border);
        }

        let mut d = Driver::new(area.width, area.height);
        d.render(&open(2), |c| {
            let menu = bind(Menu::new("More", items.clone())).style(|theme| MenuStyle {
                border_style: BorderStyle::Heavy,
                ..MenuStyle::from_theme(theme)
            });
            c.component("menu", menu, Rect::new(0, 0, 10, 1));
        });
        assert_glyphs(d.buffer(), BorderStyle::Heavy);
    }

    /// Custom markers show in every column, the root and a submenu alike, and
    /// widen the column rather than cut a label.
    #[test]
    fn custom_markers_reach_every_column() {
        let mut driver = Driver::new(60, 8);
        driver.render(&3, |ctx| {
            let menu = Menu::new(
                "View",
                [
                    MenuItem::new(1, "A long enough label").checked(true),
                    MenuItem::new(2, "Sort")
                        .submenu([MenuItem::new(3, "By most recent name").checked(false)]),
                ],
            )
            .selected_marker("[x]")
            .unselected_marker("[ ]")
            .open(|_: &u8| true, |_| ())
            .item_focus(|key| Some(*key), |_| ())
            .on_select(|_| ());
            ctx.component("menu", menu, ctx.area());
        });
        let screen: String = (0..8).map(|y| driver.row(y) + "\n").collect();
        assert!(screen.contains("[x] A long enough label "), "{screen}");
        assert!(screen.contains("[ ] By most recent name "), "{screen}");
    }

    /// A large menu is held once and shared, not rebuilt per frame.
    #[test]
    fn from_shared_keeps_the_apps_own_items() {
        let shared: Arc<[MenuItem<u8>]> = [MenuItem::new(1, "Open")].into();
        let menu = Menu::<u8, (), ()>::from_shared("File", Arc::clone(&shared));
        assert!(Arc::ptr_eq(&menu.items, &shared));
    }

    /// Short of room a hint gives way, never the label, and the marker counts
    /// toward the room a checked item needs.
    #[test]
    fn a_hint_never_cuts_a_checked_label() {
        let items = [MenuItem::new(1, "Autosave").checked(true).hint("Ctrl+S")];
        for width in 15..32 {
            let mut buf = Buffer::empty(Rect::new(0, 0, width, 6));
            MenuWidget::new("File", &items)
                .open(true)
                .focused_item(Some(&1))
                .selected_marker("[x]")
                .render(buf.area, &mut buf);
            let text: String = buf
                .content
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect();
            assert!(text.contains("[x] Autosave"), "width {width}: {text}");
        }
    }
}
