//! A trigger and popup panel for choosing one value.
//!
//! This module uses three related nouns consistently:
//!
//! - An **item** is the value-keyed [`ListItem`] shared with [`List`](crate::List),
//!   and what every index-addressed builder names. Item values provide stable
//!   identity across filtering and reordering.
//! - An **option** is one item as the user meets it: a choice in the panel.
//! - A **row** is terminal geometry: the one or more screen rows used to paint
//!   an option.
//!
//! For example, [`SelectWidget::visible_item_rows`] accepts the screen rows for
//! the items on screen, while [`Select::paint_item`] receives the shared item
//! state used by List.

use std::{fmt, rc::Rc, sync::Arc};

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Text},
    widgets::{Block, Borders, Clear, Widget},
};

use crate::color::{
    FIELD_FOCUS_STEP, FIELD_HOVER_STEP, LINE_FLOOR, ROW_FOCUS_STEP, TEXT_FLOOR, away_from,
    blendable, disabled_well, readable, step,
};
use crate::geometry::fixed_height;
use crate::linear_nav::{self, Axis};
use crate::list_core::{
    self, KeyIntent, ListItem, ListItemState, PressedItem, RowIntent, RowViewport, WheelHold,
};
use crate::runtime::{
    Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, KeyEvent, MouseButton,
    MouseEvent, MouseKind, PaintCtx, PointerShape, PopupOptions, ScopeOptions,
};
use crate::selection_indicator;
use crate::theme::resolve_style;
use crate::{BorderStyle, Theme};

/// The trigger height in terminal rows: one, or three with a titled border.
const fn trigger_height(titled: bool) -> u16 {
    if titled { 3 } else { 1 }
}

/// How many options a Select shows before the panel scrolls.
const DEFAULT_MAX_VISIBLE_ITEMS: u16 = 8;

const INDICATOR_CLOSED: &str = "∨";
const INDICATOR_OPEN: &str = "∧";

/// Every color a select can paint.
///
/// A select has two parts, and the names keep them apart:
///
/// - **The trigger** — the one-row control showing the chosen value (or the
///   placeholder). Its fill responds to the control's interaction state:
///   `focused_trigger_background` while the select has focus,
///   `hovered_trigger_background` while it is hovered (hover wins over
///   focus), `trigger_background` at rest. In the first two states its text
///   takes the `active_*` colors. Invalid recolors its value,
///   border, and title whatever the interaction, as an
///   [`InputStyle`](crate::InputStyle) does; only disabled wins over it.
/// - **The panel** — the popup listing the options, filled with
///   `panel_background` inside a `border`. Option rows are then colored by
///   two independent facts, whether the cursor is on the option and whether
///   it is the chosen one, giving four combinations
///   (`option_foreground` → `focused_option_*` → `selected_*` →
///   `selected_focused_*`). Disabled overrides all of them.
///
/// There is one cursor: keys and pointer hover move the same focused option,
/// and Enter commits it.
///
/// [`from_theme`](Self::from_theme) derives all of this from a [`Theme`];
/// build one by hand only for colors the theme cannot express, and pass it via
/// [`Select::style`] or [`SelectWidget::style`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectStyle {
    /// Text color of the chosen value on the trigger, and of the title.
    pub value_foreground: Color,
    /// Text color of the placeholder shown while nothing is chosen.
    pub placeholder_foreground: Color,
    /// Trigger fill at rest.
    pub trigger_background: Color,
    /// Trigger fill while focused.
    pub focused_trigger_background: Color,
    /// Trigger fill while hovered.
    pub hovered_trigger_background: Color,
    /// Trigger indicator color.
    pub indicator: Color,
    /// Text color of the chosen value while the trigger is focused or hovered.
    pub active_value_foreground: Color,
    /// Color of the placeholder and the indicator while the trigger is focused
    /// or hovered.
    pub active_placeholder_foreground: Color,
    /// Value, border, and title color of the trigger while invalid.
    pub invalid_foreground: Color,
    /// Value color of an invalid trigger while it is focused or hovered.
    pub active_invalid_foreground: Color,
    /// Which line-drawing characters the border around a trigger with a
    /// [`title`](Select::title) uses. See [`BorderStyle`].
    pub trigger_border_style: BorderStyle,
    /// Border color of the panel, and of the trigger with a
    /// [`title`](Select::title).
    pub border: Color,
    /// Panel fill.
    pub panel_background: Color,
    /// Ordinary option text color.
    pub option_foreground: Color,
    /// Cursor option text color.
    pub focused_option_foreground: Color,
    /// Cursor option fill.
    pub focused_option_background: Color,
    /// Chosen option text color.
    pub selected_foreground: Color,
    /// Chosen option text color while it is also the cursor option.
    pub selected_focused_foreground: Color,
    /// Chosen option fill while it is also the cursor option.
    pub selected_focused_background: Color,
    /// Chosen option marker color.
    pub selected_marker: Color,
    /// Unchosen option marker color.
    pub unselected_marker: Color,
    /// Disabled text and marker color.
    pub disabled_foreground: Color,
    /// Disabled trigger and option fill.
    pub disabled_background: Color,
    /// Which line-drawing characters the panel border uses. See
    /// [`BorderStyle`].
    pub border_style: BorderStyle,
}

impl SelectStyle {
    /// A neutral style using plain ANSI colors.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            value_foreground: Color::Reset,
            placeholder_foreground: Color::DarkGray,
            trigger_background: Color::Reset,
            focused_trigger_background: Color::Cyan,
            hovered_trigger_background: Color::Gray,
            indicator: Color::DarkGray,
            active_value_foreground: Color::Black,
            active_placeholder_foreground: Color::Black,
            invalid_foreground: Color::Red,
            // Red does not read on either fill; a titled trigger keeps its red
            // border.
            active_invalid_foreground: Color::Black,
            trigger_border_style: BorderStyle::Single,
            border: Color::DarkGray,
            panel_background: Color::Reset,
            option_foreground: Color::Reset,
            focused_option_foreground: Color::Black,
            focused_option_background: Color::Cyan,
            selected_foreground: Color::Reset,
            selected_focused_foreground: Color::Black,
            selected_focused_background: Color::Cyan,
            selected_marker: Color::Green,
            unselected_marker: Color::DarkGray,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
            border_style: BorderStyle::Rounded,
        }
    }

    /// Derive every select color from `theme`.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let (disabled_foreground, disabled_background) = disabled_well(
            theme.muted_foreground,
            theme.field,
            blendable(theme.surface, theme.background),
        );
        let away = away_from(theme.background);
        let hovered_background = step(theme.field, away, FIELD_HOVER_STEP);
        let panel_background = step(theme.field, away, FIELD_FOCUS_STEP);
        // The title and the border are drawn on the surface, not the well.
        let invalid_foreground = readable(
            theme.destructive,
            &[
                theme.surface,
                theme.field,
                panel_background,
                hovered_background,
            ],
            TEXT_FLOOR,
        );
        Self {
            value_foreground: theme.foreground,
            placeholder_foreground: theme.muted_foreground,
            trigger_background: theme.field,
            focused_trigger_background: panel_background,
            hovered_trigger_background: hovered_background,
            indicator: theme.muted_foreground,
            active_value_foreground: theme.foreground,
            active_placeholder_foreground: theme.muted_foreground,
            invalid_foreground,
            active_invalid_foreground: invalid_foreground,
            trigger_border_style: BorderStyle::Single,
            border: theme.border,
            panel_background,
            option_foreground: theme.muted_foreground,
            focused_option_foreground: theme.foreground,
            focused_option_background: step(theme.field, away, ROW_FOCUS_STEP),
            selected_foreground: theme.foreground,
            selected_focused_foreground: theme.foreground,
            selected_focused_background: step(theme.field, away, ROW_FOCUS_STEP),
            selected_marker: readable(
                theme.primary,
                &[theme.field, panel_background, hovered_background],
                LINE_FLOOR,
            ),
            unselected_marker: theme.muted_foreground,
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

    const fn resolve_row(self, focused: bool, selected: bool, disabled: bool) -> Style {
        let (foreground, background) = if disabled {
            (self.disabled_foreground, self.disabled_background)
        } else if selected && focused {
            (
                self.selected_focused_foreground,
                self.selected_focused_background,
            )
        } else if focused {
            (
                self.focused_option_foreground,
                self.focused_option_background,
            )
        } else if selected {
            (self.selected_foreground, self.panel_background)
        } else {
            (self.option_foreground, self.panel_background)
        };
        Style::new().fg(foreground).bg(background)
    }
}

/// A select that only draws, with no focus, events, or app state.
///
/// **Usable in any ratatui app.** Nothing here depends on
/// [`Ratcn`](crate::runtime::Ratcn) or the component layer: render it directly
/// and keep driving the open state, cursor, and selection however you already
/// do.
///
/// It paints the trigger and, when opened, a bordered panel immediately
/// below it within the supplied area. The interactive [`Select`] paints the
/// same parts separately so its panel can live in a popup layer.
#[expect(clippy::struct_excessive_bools, reason = "independent paint states")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectWidget<'a> {
    value: Option<&'a str>,
    placeholder: &'a str,
    open: bool,
    options: &'a [&'a str],
    item_rows: Option<&'a [Text<'static>]>,
    row_height: u16,
    focused_item: Option<usize>,
    selected_item: Option<usize>,
    disabled_items: &'a [bool],
    first_item: usize,
    focused: bool,
    hovered: bool,
    disabled: bool,
    invalid: bool,
    title: Option<&'a str>,
    /// The marker shown on a selected option, when the panel paints its own
    /// rows.
    selected_marker: &'a str,
    /// The marker shown on an unselected option.
    unselected_marker: &'a str,
    style: SelectStyle,
}

impl<'a> SelectWidget<'a> {
    /// Construct a closed select showing `value`, or an empty placeholder.
    #[must_use]
    pub const fn new(value: Option<&'a str>) -> Self {
        let radio = selection_indicator::MarkerGlyphs::radio();
        Self {
            value,
            placeholder: "",
            open: false,
            options: &[],
            item_rows: None,
            row_height: 1,
            focused_item: None,
            selected_item: None,
            disabled_items: &[],
            first_item: 0,
            focused: false,
            hovered: false,
            disabled: false,
            invalid: false,
            title: None,
            selected_marker: radio.selected,
            unselected_marker: radio.unselected,
            style: SelectStyle::fallback(),
        }
    }

    /// The marker shown on a selected option.
    ///
    /// Any string works, including multi-character pairs like `[x]`; the row
    /// indents the label by the marker's width plus one space.
    #[must_use]
    pub const fn selected_marker(mut self, marker: &'a str) -> Self {
        self.selected_marker = marker;
        self
    }

    /// The marker shown on an unselected option.
    #[must_use]
    pub const fn unselected_marker(mut self, marker: &'a str) -> Self {
        self.unselected_marker = marker;
        self
    }

    /// Take colors from `theme`.
    #[must_use]
    pub fn themed(mut self, theme: &Theme) -> Self {
        self.style = SelectStyle::from_theme(theme);
        self
    }

    /// Use these exact colors.
    #[must_use]
    pub const fn style(mut self, style: SelectStyle) -> Self {
        self.style = style;
        self
    }

    /// Set the text shown while no value is chosen.
    #[must_use]
    pub const fn placeholder(mut self, placeholder: &'a str) -> Self {
        self.placeholder = placeholder;
        self
    }

    /// Whether the panel is open. An open panel paints the [`options`](Self::options)
    /// below the trigger and flips the trigger's indicator.
    #[must_use]
    pub const fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// The labels of every option, painted in the panel while
    /// [`open`](Self::open).
    #[must_use]
    pub const fn options(mut self, options: &'a [&'a str]) -> Self {
        self.options = options;
        self
    }

    /// Pre-rendered screen rows to paint instead of the default
    /// marker-and-label line — one per *painted* option, in paint order,
    /// starting at [`first_item`](Self::first_item).
    ///
    /// [`options`](Self::options) still takes every option, because the
    /// panel's height is measured from their count; these are only the rows
    /// that appear, so a long option list costs a long list's worth of
    /// [`Text`] only if you build one.
    ///
    /// Each `Text` may span several lines; pair this with
    /// [`row_height`](Self::row_height) so every option occupies the same
    /// number of rows. The [`SelectStyle`] option-state colors are painted
    /// beneath the supplied text, so unstyled text inherits them while
    /// explicit colors remain intact.
    #[must_use]
    pub const fn visible_item_rows(mut self, item_rows: &'a [Text<'static>]) -> Self {
        self.item_rows = Some(item_rows);
        self
    }

    /// How many terminal rows each option occupies. Defaults to 1; 0 is
    /// treated as 1.
    ///
    /// Every option gets the same height, which is what keeps the panel's
    /// height math and a caller's hit-testing exact.
    #[must_use]
    pub const fn row_height(mut self, rows: u16) -> Self {
        self.row_height = if rows == 0 { 1 } else { rows };
        self
    }

    /// Set the cursor option by index.
    #[must_use]
    pub const fn focused_item(mut self, focused: Option<usize>) -> Self {
        self.focused_item = focused;
        self
    }

    /// Set the chosen option by index.
    #[must_use]
    pub const fn selected_item(mut self, selected: Option<usize>) -> Self {
        self.selected_item = selected;
        self
    }

    /// Set the disabled mask, positionally matched to the options.
    #[must_use]
    pub const fn disabled_items(mut self, disabled: &'a [bool]) -> Self {
        self.disabled_items = disabled;
        self
    }

    /// Set the index of the first visible item.
    #[must_use]
    pub const fn first_item(mut self, first: usize) -> Self {
        self.first_item = first;
        self
    }

    /// Paint the focused trigger state.
    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Paint the hovered trigger state.
    #[must_use]
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// Paint the disabled state.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Paint the value, border, and title in the invalid color.
    #[must_use]
    pub const fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// Draw a border around the trigger with `title` on it. The trigger then
    /// takes three rows instead of one, and an open panel paints below them.
    #[must_use]
    pub const fn title(mut self, title: &'a str) -> Self {
        self.title = Some(title);
        self
    }

    /// Rows the trigger occupies: 1, or 3 with a [`title`](Self::title).
    #[must_use]
    pub const fn height(&self) -> u16 {
        trigger_height(self.title.is_some())
    }
}

/// How many whole options a panel shows: every option, capped at `max_visible`
/// and at what fits in `available_rows` at `row_height` rows each.
fn visible_count(len: usize, max_visible: u16, available_rows: u16, row_height: u16) -> u16 {
    u16::try_from(len)
        .unwrap_or(u16::MAX)
        .min(max_visible)
        .min(available_rows / row_height.max(1))
}

impl Widget for SelectWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        paint_trigger(&self, area, buf);
        if !self.open || self.disabled {
            return;
        }
        // The standalone widget reserves the trigger and two border rows.
        let trigger = self.height();
        let visible = visible_count(
            self.options.len(),
            u16::MAX,
            area.height.saturating_sub(trigger + 2),
            self.row_height,
        );
        if visible > 0 {
            let panel = Rect::new(
                area.x,
                area.y + trigger,
                area.width,
                visible * self.row_height + 2,
            );
            SelectPanelWidget(self).render(panel, buf);
        }
    }
}

fn paint_trigger(widget: &SelectWidget<'_>, area: Rect, buf: &mut Buffer) {
    let style = widget.style;
    // The title sits on the border, not on the trigger's fill.
    let title_foreground = if widget.disabled {
        style.disabled_foreground
    } else if widget.invalid {
        style.invalid_foreground
    } else {
        style.value_foreground
    };
    if let Some(title) = widget.title {
        let border = if widget.invalid && !widget.disabled {
            style.invalid_foreground
        } else {
            style.border
        };
        Block::bordered()
            .border_set(style.trigger_border_style.to_border_set())
            .border_style(Style::new().fg(border))
            .title(Line::styled(title, Style::new().fg(title_foreground)))
            .render(trigger_area(area, true), buf);
    }
    let area = trigger_row(area, widget.title.is_some()).intersection(buf.area);
    if area.is_empty() {
        return;
    }
    let background = style.resolve_surface(widget.focused, widget.hovered, widget.disabled);
    let (value_foreground, placeholder_foreground, indicator_foreground) = if widget.disabled {
        let disabled = style.disabled_foreground;
        (disabled, disabled, disabled)
    } else if widget.focused || widget.hovered {
        let value = if widget.invalid {
            style.active_invalid_foreground
        } else {
            style.active_value_foreground
        };
        let placeholder = style.active_placeholder_foreground;
        (value, placeholder, placeholder)
    } else {
        (
            title_foreground,
            style.placeholder_foreground,
            style.indicator,
        )
    };
    let (text, foreground) = match widget.value {
        Some(value) => (value, value_foreground),
        None => (widget.placeholder, placeholder_foreground),
    };
    buf.set_style(area, Style::new().bg(background));
    buf.set_stringn(
        area.x.saturating_add(1),
        area.y,
        text,
        usize::from(area.width.saturating_sub(4)),
        Style::new().fg(foreground),
    );
    if area.width >= 2 {
        let indicator = if widget.open && !widget.disabled {
            INDICATOR_OPEN
        } else {
            INDICATOR_CLOSED
        };
        buf.set_string(
            area.right() - 2,
            area.y,
            indicator,
            Style::new().fg(indicator_foreground),
        );
    }
}

/// The panel half of a [`SelectWidget`], painted on its own: what the
/// interactive [`Select`] puts in its popup layer.
struct SelectPanelWidget<'a>(SelectWidget<'a>);

impl Widget for SelectPanelWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let widget = self.0;
        let block = Block::new()
            .borders(Borders::ALL)
            .border_set(widget.style.border_style.to_border_set())
            .border_style(
                Style::new()
                    .fg(widget.style.border)
                    .bg(widget.style.panel_background),
            )
            .style(Style::new().bg(widget.style.panel_background));
        let inner = block.inner(area);
        block.render(area, buf);
        let row_height = widget.row_height.max(1);
        for (row, index) in (widget.first_item..widget.options.len())
            .take(usize::from(inner.height / row_height))
            .enumerate()
        {
            let disabled = widget.disabled_items.get(index).copied().unwrap_or(false);
            let selected = widget.selected_item == Some(index);
            let row_area = Rect::new(
                inner.x,
                inner.y + u16::try_from(row).expect("visible rows fit in u16") * row_height,
                inner.width,
                row_height,
            );
            let focused = widget.focused_item == Some(index);
            let row_style = widget.style.resolve_row(focused, selected, disabled);
            buf.set_style(row_area, row_style);
            if let Some(rows) = widget.item_rows {
                if let Some(text) = rows.get(row) {
                    text.render(row_area, buf);
                }
                continue;
            }
            let mut markers = selection_indicator::MarkerColors {
                disabled: widget.style.disabled_foreground,
                selected: widget.style.selected_marker,
                unselected: widget.style.unselected_marker,
            };
            if focused {
                markers = markers.on_cursor_row(row_style.fg.unwrap_or_default());
            }
            selection_indicator::marker_line(
                widget.options[index],
                selected,
                disabled,
                markers,
                selection_indicator::MarkerGlyphs {
                    selected: widget.selected_marker,
                    unselected: widget.unselected_marker,
                },
            )
            .render(row_area, buf);
        }
    }
}

type ReadFn<S, T> = Rc<dyn Fn(&S) -> Option<T>>;
type ReadOpenFn<S> = Rc<dyn Fn(&S) -> bool>;
type OnOpenChangeFn<M> = Rc<dyn Fn(bool) -> M>;
type OpenBinding<S, M> = (ReadOpenFn<S>, OnOpenChangeFn<M>);
type OnChangeFn<T, M> = Rc<dyn Fn(T) -> M>;
type ItemBinding<S, T, M> = (ReadFn<S, T>, OnChangeFn<T, M>);
type PaintItemFn<S, T> = Rc<dyn for<'a> Fn(&S, ListItemState<'a, T>) -> Text<'static>>;
type StyleFn = Rc<dyn Fn(&Theme) -> SelectStyle>;

fn bound_index<T: PartialEq, S, M>(
    items: &[ListItem<T>],
    state: &S,
    binding: Option<&ItemBinding<S, T, M>>,
) -> Option<usize> {
    let (read, _) = binding?;
    list_core::index_of(items, &read(state)?)
}

fn resolved_cursor_index<T: PartialEq, S, M>(
    items: &[ListItem<T>],
    state: &S,
    focused: Option<&ItemBinding<S, T, M>>,
    selected: Option<&ItemBinding<S, T, M>>,
) -> Option<usize> {
    // A bound value is never second-guessed: a cursor resting on a disabled
    // option stays there and is painted there, exactly as in `List`, and the
    // commit path refuses it. Only an absent value falls back.
    bound_index(items, state, focused)
        .or_else(|| bound_index(items, state, selected))
        .or_else(|| linear_nav::first_enabled(items.len(), |i| list_core::disabled_at(items, i)))
}

fn emit_item<T: Clone, S, M>(
    binding: Option<&ItemBinding<S, T, M>>,
    items: &[ListItem<T>],
    index: usize,
) -> EventResult<M> {
    binding.map_or(EventResult::Ignored, |(_, handler)| {
        EventResult::Emit(handler(items[index].value().clone()))
    })
}

/// A select trigger, one row or three with a [`title`](Self::title), with an
/// option panel declared as a popup layer.
///
/// The panel is a child popup anchored at the Select's identity. It paints over
/// the trigger with its top border one row above the trigger, so the first
/// option covers the trigger row. Near a frame edge it shifts just far enough
/// to remain visible. Moving the option cursor never moves the popup itself.
/// The same placement works when the Select is inside a modal.
///
/// Vocabulary: the panel *closes* on Esc, Tab-out, or a trigger click, and is
/// *dismissed* by a press of any button outside it (the popup layer's dismiss
/// gesture, which emits the close message without consuming the press). All of
/// these arrive through the [`open`](Self::open) binding as
/// `on_open_change(false)`.
///
/// Open state, item focus (the option cursor), and selection (the committed
/// choice) are app-owned controlled bindings. Each option is backed by a
/// value-keyed [`ListItem`]; its item value is the stable identity shared with
/// [`List`](crate::List). The update handling a selection should store the value
/// as both item focus and selection and close the panel; one message then keeps
/// all three values synchronized between redraws.
///
/// Keyboard operation requires [`open`](Self::open),
/// [`item_focus`](Self::item_focus), and [`selection`](Self::selection). Partial
/// binding combinations remain valid for paint-only or pointer-only use, but do
/// not make the Select a keyboard focus stop or consume keyboard input.
///
/// Item values must be unique. Enter, Space, or a vertical step key (Up/Down,
/// `k`/`j`, Ctrl+P/N) opens a closed Select.
/// While open, navigation moves item focus, Enter or Space selects, Esc closes,
/// and the first Tab or `BackTab` closes and consumes that traversal key. A
/// following Tab can move focus after the app applies the close message. The
/// wheel scrolls the panel and leaves item focus where it is, so the cursor
/// may scroll out of sight until the cursor or the options move — the same
/// wheel behavior as [`List`](crate::List), held under the rule
/// [`WheelHold`](crate::list_core::WheelHold) states.
/// Other modified keys are ignored so app shortcuts can handle
/// them after they bubble through the popup. Paste events bubble for the same
/// reason; Select has no text-editing behavior.
pub struct Select<T, S, M> {
    items: Arc<[ListItem<T>]>,
    placeholder: String,
    open: Option<OpenBinding<S, M>>,
    focused_item: Option<ItemBinding<S, T, M>>,
    selected: Option<ItemBinding<S, T, M>>,
    max_visible: u16,
    disabled: bool,
    invalid: bool,
    title: Option<String>,
    paint_item: Option<PaintItemFn<S, T>>,
    row_height: u16,
    /// The markers the option rows show, overriding the radio defaults.
    selected_marker: Option<String>,
    unselected_marker: Option<String>,
    style: Option<StyleFn>,
    page_size: usize,
}

impl<T: fmt::Debug, S, M> fmt::Debug for Select<T, S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Select")
            .field("items", &self.items)
            .field("open", &self.open.is_some())
            .field("item_focus", &self.focused_item.is_some())
            .field("selection", &self.selected.is_some())
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl<T, S, M> Select<T, S, M> {
    /// Construct a Select from value-keyed options.
    ///
    /// Accepts anything convertible to [`ListItem`], including plain strings.
    /// Values must be unique within this declaration.
    #[must_use]
    pub fn new(items: impl IntoIterator<Item = impl Into<ListItem<T>>>) -> Self {
        Self::from_shared(items.into_iter().map(Into::into).collect())
    }

    /// Construct a Select over options the app already holds.
    ///
    /// A Select is declared again every frame, and [`new`](Self::new) builds
    /// its options again every time. Keep a long set in app state as an
    /// `Arc<[ListItem<T>]>` and hand a clone of the pointer here instead:
    /// constructing the Select then neither copies nor allocates the options.
    #[must_use]
    pub fn from_shared(items: Arc<[ListItem<T>]>) -> Self {
        Self {
            items,
            placeholder: String::new(),
            open: None,
            focused_item: None,
            selected: None,
            max_visible: DEFAULT_MAX_VISIBLE_ITEMS,
            disabled: false,
            invalid: false,
            title: None,
            paint_item: None,
            row_height: 1,
            selected_marker: None,
            unselected_marker: None,
            style: None,
            page_size: 1,
        }
    }

    /// Set the trigger placeholder.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Bind the panel's open state and the message that changes it.
    ///
    /// `read` runs against current app state during rendering and event
    /// handling. `on_open_change` receives each requested state — the open flag
    /// is a continuously tracked value, like a cursor, not a one-shot commit:
    /// `true` when the user opens the trigger, `false` when the panel should
    /// close. Without this binding the Select is not focusable and cannot open.
    ///
    /// This binding is also the component's dismiss channel: Esc, Tab-out, a
    /// trigger click while open, and a press outside the panel all arrive as
    /// `on_open_change(false)`. It plays the role
    /// [`Dialog::on_dismiss`](crate::Dialog::on_dismiss) and
    /// [`PopupOptions::on_dismiss`] play elsewhere — one message closes the
    /// panel no matter which gesture asked for it.
    #[must_use]
    pub fn open(
        mut self,
        read: impl Fn(&S) -> bool + 'static,
        on_open_change: impl Fn(bool) -> M + 'static,
    ) -> Self {
        self.open = Some((Rc::new(read), Rc::new(on_open_change)));
        self
    }

    /// Bind the option cursor and the message that moves it.
    ///
    /// `read` returns the focused option value. When it returns `None`, an open
    /// panel starts from the selected value or the first enabled option.
    /// `on_change` receives each value reached by keyboard or pointer movement;
    /// moving the cursor does not commit a selection.
    ///
    /// Unlike [`List::item_focus`](crate::List::item_focus), `on_change`
    /// carries no scroll-offset payload: the panel owns its scroll and keeps
    /// the cursor visible itself, so there is no app-held offset to keep in
    /// sync.
    #[must_use]
    pub fn item_focus(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_change: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.focused_item = Some((Rc::new(read), Rc::new(on_change)));
        self
    }

    /// Bind the committed value and the message that selects it.
    ///
    /// `read` returns the value shown on the trigger. `on_select` receives the
    /// option committed by Enter, Space, or a primary-button click. Its update
    /// should also align item focus and close the panel so the complete change
    /// is atomic.
    #[must_use]
    pub fn selection(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_select: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.selected = Some((Rc::new(read), Rc::new(on_select)));
        self
    }

    /// Set the maximum visible option count. Additional options scroll.
    ///
    /// Defaults to eight. Zero is treated as one.
    #[must_use]
    pub const fn max_visible_items(mut self, max_visible: u16) -> Self {
        self.max_visible = if max_visible == 0 { 1 } else { max_visible };
        self
    }

    /// Draw each option yourself instead of using the default marker-and-label
    /// line.
    ///
    /// The closure gets app state and a [`ListItemState`] describing the
    /// option, and returns what to paint — the same contract as
    /// [`List::paint_item`](crate::List::paint_item). Use it for columns,
    /// secondary text, per-option icons — anything the default cannot express.
    /// The resolved [`SelectStyle`] is painted beneath the returned text, so
    /// unstyled text inherits option-state colors while explicit `Text`, `Line`,
    /// and `Span` colors remain intact.
    ///
    /// Return a [`Line`](ratatui::text::Line) for the usual one-row option, or a [`Text`] for a
    /// taller one — a name above a subtitle, say. A multi-line option also
    /// needs [`row_height`](Self::row_height) set to match, since every option
    /// must be the same height for clicks to land on the right one.
    #[must_use]
    pub fn paint_item<R: Into<Text<'static>>>(
        mut self,
        f: impl for<'a> Fn(&S, ListItemState<'a, T>) -> R + 'static,
    ) -> Self {
        self.paint_item = Some(Rc::new(move |state, row| f(state, row).into()));
        self
    }

    /// How many terminal rows each option occupies. Defaults to 1.
    ///
    /// Raise it when [`paint_item`](Self::paint_item) returns more than one
    /// line. Every option gets the same height, which is what keeps clicking,
    /// paging, and scrolling exact: a returned [`Text`] is padded with blank
    /// lines or truncated to fit, so the option the user clicks is always the
    /// one the runtime thinks it is. The panel's height grows accordingly:
    /// each visible option costs this many rows inside the panel border.
    ///
    /// A height of 0 is treated as 1.
    #[must_use]
    pub const fn row_height(mut self, rows: u16) -> Self {
        self.row_height = if rows == 0 { 1 } else { rows };
        self
    }

    /// Replace the theme-derived style.
    ///
    /// The closure receives the active theme each render, so its result follows
    /// runtime theme changes.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> SelectStyle + 'static) -> Self {
        self.style = Some(Rc::new(style));
        self
    }

    /// The marker shown on the selected option, instead of `●`.
    ///
    /// Any string works, including multi-character pairs like `[x]`; the row
    /// indents the label by the marker's width plus one space.
    #[must_use]
    pub fn selected_marker(mut self, marker: impl Into<String>) -> Self {
        self.selected_marker = Some(marker.into());
        self
    }

    /// The marker shown on an unselected option, instead of `○`.
    #[must_use]
    pub fn unselected_marker(mut self, marker: impl Into<String>) -> Self {
        self.unselected_marker = Some(marker.into());
        self
    }

    /// Dim the whole Select and disable all interaction.
    ///
    /// A disabled Select, an empty Select, or one whose options are all disabled
    /// is excluded from focus traversal. Disable one option with
    /// [`ListItem::disabled`].
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Paint the value, border, and title in the invalid color. Purely a
    /// look: the Select stays operable, and what counts as invalid is the
    /// app's decision. A placeholder keeps its color, so give a Select that
    /// can be invalid while empty a [`title`](Self::title).
    #[must_use]
    pub const fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// Draw a border around the trigger with `title` on it. The trigger then
    /// takes three rows instead of one, and the open panel covers them.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Rows the trigger occupies: 1, or 3 with a [`title`](Self::title).
    #[must_use]
    pub const fn height(&self) -> u16 {
        trigger_height(self.title.is_some())
    }
}

/// The rows of `area` the trigger occupies, its border included.
///
/// A Select is as tall open as it is closed — the panel floats in a popup
/// layer — so declaration, paint, and hit-testing all read the same top rows
/// of whatever area the layout gave, and the rows below belong to whatever else
/// is declared there. A titled trigger needs all its rows or draws nothing, as
/// a titled Input does. The one-row trigger is not
/// [`fixed_height`]: this crops to at most a row rather than requiring one, so
/// a zero-height allocation stays a zero-height trigger instead of becoming an
/// empty rect at the origin.
fn trigger_area(area: Rect, titled: bool) -> Rect {
    if titled {
        fixed_height(area, trigger_height(true))
    } else {
        Rect {
            height: area.height.min(trigger_height(false)),
            ..area
        }
    }
}

/// The row of `area` the trigger's value sits on, inside its border when it
/// has one.
fn trigger_row(area: Rect, titled: bool) -> Rect {
    let trigger = trigger_area(area, titled);
    if titled {
        Block::bordered().inner(trigger)
    } else {
        trigger
    }
}

impl<T: Clone + PartialEq, S, M> Select<T, S, M> {
    fn disabled_at(&self, index: usize) -> bool {
        list_core::disabled_at(&self.items, index)
    }

    fn selected_index(&self, state: &S) -> Option<usize> {
        bound_index(&self.items, state, self.selected.as_ref())
    }

    fn cursor_index(&self, state: &S) -> Option<usize> {
        resolved_cursor_index(
            &self.items,
            state,
            self.focused_item.as_ref(),
            self.selected.as_ref(),
        )
    }

    /// The row the panel's first option lands on, as wide as the trigger with
    /// its border: an open panel covers a titled trigger exactly.
    fn panel_anchor(&self, area: Rect) -> Rect {
        let titled = self.title.is_some();
        let row = trigger_row(area, titled);
        if titled && row.is_empty() {
            return Rect::ZERO;
        }
        let trigger = trigger_area(area, titled);
        Rect {
            x: trigger.x,
            width: trigger.width,
            ..row
        }
    }

    /// Whether the panel shows: a disabled Select stays closed whatever its
    /// binding reads.
    fn is_open(&self, state: &S) -> bool {
        !self.disabled && self.open.as_ref().is_some_and(|(read, _)| read(state))
    }

    fn toggle(&self, open: bool) -> EventResult<M> {
        self.open
            .as_ref()
            .map_or(EventResult::Ignored, |(_, toggle)| {
                EventResult::Emit(toggle(open))
            })
    }

    fn move_cursor(&self, index: usize) -> EventResult<M> {
        emit_item(self.focused_item.as_ref(), &self.items, index)
    }

    fn select(&self, index: usize) -> EventResult<M> {
        emit_item(self.selected.as_ref(), &self.items, index)
    }

    fn keyboard_enabled(&self) -> bool {
        self.open.is_some() && self.focused_item.is_some() && self.selected.is_some()
    }

    /// Is there any option a cursor could land on? A panel of nothing but
    /// disabled options is not worth opening and cannot be navigated.
    fn has_enabled_item(&self) -> bool {
        linear_nav::has_enabled(self.items.len(), |i| self.disabled_at(i))
    }

    /// Route a key to whichever of the two key maps is in force. A closed
    /// Select and an open one answer to almost disjoint sets of keys, so they
    /// are separate functions rather than one sequence of `open` tests.
    ///
    /// Only the two checks here span both, and their order is load-bearing.
    /// Traversal comes first because an open panel must not travel with the
    /// focus that is leaving — and it has to precede the modifier rejection,
    /// since `BackTab` carries Shift and would be rejected by it.
    fn handle_key(&self, key: KeyEvent, state: &S, page_size: usize) -> EventResult<M> {
        if !self.keyboard_enabled() {
            return EventResult::Ignored;
        }
        let open = self.is_open(state);
        if open && key.traversal_step().is_some() {
            return self.toggle(false);
        }
        if open {
            self.handle_open_key(key, state, page_size)
        } else {
            self.handle_closed_key(key)
        }
    }

    /// The keys a closed Select answers: the ones that open it, and nothing
    /// else. Everything unrecognized bubbles so the app keeps its hotkeys.
    fn handle_closed_key(&self, key: KeyEvent) -> EventResult<M> {
        if !self.has_enabled_item() {
            return EventResult::Ignored;
        }
        // A key that would move the cursor reveals the cursor instead. Asking
        // the shared key map keeps that true of the Ctrl chords as well as the
        // arrows.
        if linear_nav::is_step_key(key, Axis::Vertical) {
            return self.toggle(true);
        }
        if key.modifiers.any() {
            return EventResult::Ignored;
        }
        match key.code {
            KeyCode::Enter | KeyCode::Char(' ') => self.toggle(true),
            _ => EventResult::Ignored,
        }
    }

    /// The keys an open panel answers: dismiss, navigation, commit.
    fn handle_open_key(&self, key: KeyEvent, state: &S, page_size: usize) -> EventResult<M> {
        // Closing comes before the emptiness check: a panel with nothing to
        // operate must still be dismissable.
        if key.code == KeyCode::Esc && !key.modifiers.any() {
            return self.toggle(false);
        }
        if !self.has_enabled_item() {
            return EventResult::Ignored;
        }
        let cursor = self.cursor_index(state);
        // Anything the shared key map does not claim bubbles through to the
        // app: the popup is not modal, so an unhandled key is not the panel's
        // to swallow.
        match list_core::key_intent(key, Axis::Vertical, &self.items, cursor, page_size) {
            Some(KeyIntent::Move(index)) => self.move_cursor(index),
            Some(KeyIntent::Stay) => EventResult::Consumed,
            Some(KeyIntent::Commit(index)) => self.select(index),
            None => EventResult::Ignored,
        }
    }
}

impl<T: Clone + PartialEq + 'static, S: 'static, M: 'static> Component<S, M> for Select<T, S, M> {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        // Quadratic in the option count and re-derived on every frame's fresh
        // instance, so a release build takes the items on trust.
        if cfg!(debug_assertions) {
            list_core::assert_unique_values(self.items.iter().map(ListItem::value), "Select");
        }
        let is_open = self.is_open(ctx.state());
        let Some((open, on_open_change)) = self.open.as_ref().filter(|_| is_open) else {
            return;
        };
        let area = self.panel_anchor(ctx.area());
        let style = resolve_style(self.style.as_deref(), ctx.theme, SelectStyle::from_theme);
        let Some((panel_area, viewport)) = panel_layout(
            area,
            ctx.frame_area(),
            self.items.len(),
            self.max_visible,
            self.row_height,
        ) else {
            return;
        };
        self.page_size = viewport.visible_items(panel_inner(panel_area)).max(1);
        let items = Arc::clone(&self.items);
        let open = Rc::clone(open);
        let focused_item = self.focused_item.clone();
        let selected = self.selected.clone();
        let paint_item = self.paint_item.clone();
        let selected_marker = self.selected_marker.clone();
        let unselected_marker = self.unselected_marker.clone();
        let on_open_change = Rc::clone(on_open_change);
        ctx.popup(
            "panel",
            panel_area,
            PopupOptions::default().on_dismiss(move || on_open_change(false)),
            move |ctx| {
                // The popup declares in screen coordinates, so the panel is
                // measured against the area it opened at, not the one laid
                // out above in the declaring viewport's.
                let area = ctx.area();
                let panel = SelectPanel {
                    items,
                    open,
                    focused_item,
                    selected,
                    paint_item,
                    selected_marker,
                    unselected_marker,
                    style,
                    inner: panel_inner(area),
                    viewport,
                };
                ctx.component("options", panel, area);
            },
        );
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let area = trigger_area(ctx.area(), self.title.is_some());
        let state = ctx.state();
        let style = resolve_style(self.style.as_deref(), ctx.theme, SelectStyle::from_theme);
        let selected = self.selected_index(state);
        let value = selected.map(|index| self.items[index].label());
        // Hover fill and hand only where a click opens or closes the panel.
        let toggles = !self.disabled && self.open.is_some() && self.has_enabled_item();
        let mut trigger = SelectWidget::new(value)
            .placeholder(&self.placeholder)
            .open(self.is_open(state))
            .focused(ctx.focused())
            .hovered(ctx.hovered() && toggles)
            .disabled(self.disabled)
            .invalid(self.invalid)
            .style(style);
        if let Some(title) = &self.title {
            trigger = trigger.title(title);
        }
        ctx.widget(trigger, area);
        if toggles {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
    }

    fn handle_event(
        &mut self,
        event: &Event,
        state: &S,
        _ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        if self.disabled {
            return EventResult::Ignored;
        }
        match event {
            // Like the keys, the pointer never opens a panel nothing can be
            // chosen from.
            Event::Mouse(_) if !self.has_enabled_item() => EventResult::Ignored,
            Event::Mouse(mouse) => match mouse.kind {
                MouseKind::Click(MouseButton::Left) => self.toggle(!self.is_open(state)),
                _ => EventResult::Ignored,
            },
            Event::Key(key) => self.handle_key(*key, state, self.page_size),
            _ => EventResult::Ignored,
        }
    }

    fn scope_options(&self, _state: &S) -> ScopeOptions {
        ScopeOptions::default()
            .focusable(self.keyboard_enabled() && !self.disabled && self.has_enabled_item())
    }

    /// The trigger's rows, or nothing when a border leaves no cell for the
    /// value.
    fn interaction_area(&self, area: Rect, _state: &S) -> Rect {
        let titled = self.title.is_some();
        if titled && trigger_row(area, titled).is_empty() {
            Rect::default()
        } else {
            trigger_area(area, titled)
        }
    }
}

/// `panel` inside its border.
fn panel_inner(panel: Rect) -> Rect {
    Block::new().borders(Borders::ALL).inner(panel)
}

struct SelectPanel<T, S, M> {
    items: Arc<[ListItem<T>]>,
    open: ReadOpenFn<S>,
    focused_item: Option<ItemBinding<S, T, M>>,
    selected: Option<ItemBinding<S, T, M>>,
    paint_item: Option<PaintItemFn<S, T>>,
    selected_marker: Option<String>,
    unselected_marker: Option<String>,
    style: SelectStyle,
    /// The panel inside its border: the rows the options themselves occupy.
    /// Carried rather than re-derived so declaration, paint, hit-testing, and
    /// wheel arithmetic all measure the panel's capacity against one rect.
    inner: Rect,
    viewport: RowViewport,
}

impl<T: Clone + PartialEq, S, M> SelectPanel<T, S, M> {
    fn cursor(&self, state: &S) -> Option<usize> {
        resolved_cursor_index(
            &self.items,
            state,
            self.focused_item.as_ref(),
            self.selected.as_ref(),
        )
    }

    fn option_at(&self, mouse: &MouseEvent) -> Option<usize> {
        self.viewport
            .row_at(self.inner, self.items.len(), mouse.column, mouse.row)
    }
}

impl<T: Clone + PartialEq + 'static, S, M> Component<S, M> for SelectPanel<T, S, M> {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        let state = ctx.state();
        let cursor = self.cursor(state);
        // The panel owns its scrolling, so the hold supplies the offset: the
        // view stays where the wheel left it — cursor visible or not — until
        // the cursor or the options move, and the hold dies with the popup.
        WheelHold::settle_in(
            ctx,
            &self.items,
            cursor,
            None,
            &mut self.viewport,
            self.inner,
        );
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let state = ctx.state();
        let cursor = self.cursor(state);
        let selected = bound_index(&self.items, state, self.selected.as_ref());
        let rows_per_item = self.viewport.rows_per_item();
        // Only the options on screen are built, however many the select has.
        // The panel is laid out to a whole number of rows, so there is no
        // clipped trailing option to account for. Indices stay global, as a
        // custom `paint_item` and the panel's hit-testing both read them.
        let first_option = self.viewport.painted_offset().min(self.items.len());
        let last_option = first_option
            .saturating_add(self.viewport.visible_items(self.inner))
            .min(self.items.len());
        // Adapt only the painted window, with widget-local indices. The row
        // callback above the widget boundary keeps its whole-list identity.
        let visible = &self.items[first_option..last_option];
        let labels: Vec<&str> = visible.iter().map(ListItem::label).collect();
        let disabled: Vec<bool> = visible.iter().map(ListItem::is_disabled).collect();
        let rows: Option<Vec<Text<'static>>> = self.paint_item.as_ref().map(|paint_item| {
            list_core::windowed_rows(
                &self.items,
                first_option..last_option,
                rows_per_item,
                cursor,
                false,
                |index, _| selected == Some(index),
                |row| paint_item(state, row),
            )
        });
        let mut widget = SelectWidget::new(None)
            .open(true)
            .options(&labels)
            .row_height(rows_per_item)
            .focused_item(cursor.and_then(|index| index.checked_sub(first_option)))
            .selected_item(selected.and_then(|index| index.checked_sub(first_option)))
            .disabled_items(&disabled)
            .style(self.style);
        if let Some(marker) = self.selected_marker.as_deref() {
            widget = widget.selected_marker(marker);
        }
        if let Some(marker) = self.unselected_marker.as_deref() {
            widget = widget.unselected_marker(marker);
        }
        if let Some(rows) = &rows {
            widget = widget.visible_item_rows(rows);
        }
        // Layers are transparent: the panel clears its footprint so nothing
        // beneath shows through.
        let area = ctx.area();
        ctx.widget(Clear, area);
        ctx.widget(SelectPanelWidget(widget), area);
        // A hand over an option a click would choose.
        let option = ctx.hover_position().and_then(|position| {
            self.viewport
                .row_at(self.inner, self.items.len(), position.x, position.y)
        });
        if self.selected.is_some() && option.is_some_and(|index| !self.items[index].is_disabled()) {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
    }

    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        if !(self.open)(state) {
            return EventResult::Ignored;
        }
        let Event::Mouse(mouse) = event else {
            return EventResult::Ignored;
        };
        let cursor = self.cursor(state);
        let option = self.option_at(mouse);
        // A click acts only on the option its press landed on, even if a
        // redraw has since moved another one under it.
        let value = option.map(|option| self.items[option].value());
        if mouse.kind == MouseKind::Down(MouseButton::Left) {
            let enabled = option.is_some_and(|option| !self.items[option].is_disabled());
            PressedItem::press(ctx, value.filter(|_| enabled).cloned());
        }
        let pressed_here = mouse.kind != MouseKind::Click(MouseButton::Left)
            || PressedItem::releases_on(ctx, value);
        match mouse.kind {
            // The hold lives on the panel's identity, not on this per-frame
            // instance, so it survives redraws and dies with the popup.
            MouseKind::Scroll(direction) => {
                match self
                    .viewport
                    .wheel(direction, &self.items, cursor, self.inner, ctx)
                {
                    Some(_) => EventResult::Consumed,
                    None => EventResult::Ignored,
                }
            }
            kind => match list_core::row_intent(
                kind,
                &self.items,
                option,
                cursor,
                self.selected.is_some(),
            ) {
                RowIntent::Focus(_) | RowIntent::Commit(_) if !pressed_here => {
                    EventResult::Consumed
                }
                RowIntent::BlockPress => EventResult::Consumed,
                RowIntent::Commit(index) => emit_item(self.selected.as_ref(), &self.items, index),
                // Motion means nothing without a cursor to move: a panel bound
                // for pointer selection alone lets it through to whatever is
                // under it, rather than swallowing every drift over an option.
                RowIntent::Focus(index) if self.focused_item.is_some() => {
                    emit_item(self.focused_item.as_ref(), &self.items, index)
                }
                RowIntent::Stay if self.focused_item.is_some() => EventResult::Consumed,
                // The popup occludes exactly its own footprint, so a click
                // inside it that landed on no option is swallowed here rather
                // than reaching the control the panel covers.
                RowIntent::Bubble
                    if option.is_none() && kind == MouseKind::Click(MouseButton::Left) =>
                {
                    EventResult::Consumed
                }
                RowIntent::Focus(_) | RowIntent::Stay | RowIntent::Bubble => EventResult::Ignored,
            },
        }
    }
}

fn panel_layout(
    trigger: Rect,
    bounds: Rect,
    len: usize,
    max_visible: u16,
    row_height: u16,
) -> Option<(Rect, RowViewport)> {
    let row_height = row_height.max(1);
    // Popup bounds contain only the bordered panel; the trigger paints elsewhere.
    let visible = visible_count(
        len,
        max_visible,
        bounds.height.saturating_sub(2),
        row_height,
    );
    if visible == 0 || trigger.width == 0 {
        return None;
    }
    let height = visible.saturating_mul(row_height).saturating_add(2);
    let desired_y = trigger.y.saturating_sub(1);
    let max_y = bounds.bottom().saturating_sub(height);
    let y = desired_y.clamp(bounds.y, max_y);
    // The scroll offset is not decided here: the panel resolves it each frame
    // from the wheel-held transient and the cursor, then records it.
    Some((
        Rect::new(trigger.x, y, trigger.width, height),
        RowViewport::new(row_height),
    ))
}

#[cfg(test)]
const fn frame_area() -> Rect {
    Rect::new(0, 0, 20, 8)
}

#[cfg(test)]
mod tests {
    use ratatui::text::Span;

    use super::*;
    use crate::runtime::{FocusState, Modifiers, Ratcn, ScrollDirection};
    use crate::test_support::{Driver, assert_border, key, mouse};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Fruit {
        Mango,
        Papaya,
        Lychee,
        Durian,
    }

    #[derive(Debug, PartialEq)]
    enum Msg {
        Open(bool),
        Focused(Fruit),
        Selected(Fruit),
        Focus(FocusState),
        Dismissed,
    }

    #[derive(Default)]
    struct State {
        open: bool,
        cursor: Option<Fruit>,
        selected: Option<Fruit>,
        focus: FocusState,
    }

    fn items() -> Vec<ListItem<Fruit>> {
        [
            (Fruit::Mango, "Mango"),
            (Fruit::Papaya, "Papaya"),
            (Fruit::Lychee, "Lychee"),
            (Fruit::Durian, "Durian"),
        ]
        .into_iter()
        .map(|(value, label)| ListItem::new(value, label))
        .collect()
    }

    #[test]
    fn compound_option_states_use_their_exact_style_fields() {
        let mut style = SelectStyle::fallback();
        style.selected_focused_foreground = Color::Yellow;
        style.selected_focused_background = Color::Blue;
        style.disabled_foreground = Color::Magenta;
        style.disabled_background = Color::Green;

        assert_eq!(
            style.resolve_row(true, true, false),
            Style::new().fg(Color::Yellow).bg(Color::Blue)
        );
        assert_eq!(
            style.resolve_row(true, true, true),
            Style::new().fg(Color::Magenta).bg(Color::Green),
            "disabled wins over focus and selection"
        );
    }

    #[test]
    fn disabled_open_widget_paints_only_the_closed_trigger() {
        let options = ["Mango", "Papaya"];
        let widget = SelectWidget::new(None)
            .open(true)
            .options(&options)
            .disabled(true);
        let area = Rect::new(0, 0, 12, 5);
        let mut buffer = Buffer::empty(area);

        widget.render(area, &mut buffer);

        assert_eq!(
            buffer.cell((10, 0)).expect("indicator").symbol(),
            INDICATOR_CLOSED
        );
        assert!(
            (1..area.height).all(|row| buffer
                .cell((0, row))
                .is_some_and(|cell| cell.symbol() == " ")),
            "a disabled open widget must not paint panel rows"
        );
    }

    fn select(items: Vec<ListItem<Fruit>>) -> Select<Fruit, State, Msg> {
        Select::new(items)
            .placeholder("Pick a fruit")
            .open(|state: &State| state.open, Msg::Open)
            .item_focus(|state: &State| state.cursor, Msg::Focused)
            .selection(|state: &State| state.selected, Msg::Selected)
    }

    /// A driver whose focus lives in the test state.
    fn driver(width: u16, height: u16) -> Driver<State, Msg> {
        Driver::with(
            Ratcn::new().focus(|state: &State| &state.focus, Msg::Focus),
            width,
            height,
        )
    }

    /// One frame: the select at `area`, and a later sibling to paint over.
    fn render_select(
        driver: &mut Driver<State, Msg>,
        state: &State,
        area: Rect,
        items: &[ListItem<Fruit>],
    ) {
        let items = items.to_vec();
        driver.render(state, |ctx| {
            ctx.component("fruit", select(items.clone()), area);
            ctx.paint(|ctx| {
                ctx.widget(Line::from("later sibling"), Rect::new(0, 4, 20, 1));
            });
        });
    }

    #[test]
    fn popup_starts_above_the_trigger_and_layers_above_later_paint() {
        let mut driver = driver(20, 10);
        let state = State {
            open: true,
            selected: Some(Fruit::Papaya),
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 4, 20, 1), &items());
        assert!(driver.row(3).contains("╭"), "{}", driver.row(3));
        assert!(driver.row(4).contains("Mango"), "{}", driver.row(4));
        assert!(!driver.row(4).contains("later sibling"));
        assert!(driver.row(5).contains("Papaya"));
    }

    /// Every framed box on screen hides what was painted beneath it: no `x`
    /// of the background survives between a box's left and right border.
    fn assert_boxes_hide_the_background(driver: &Driver<State, Msg>, height: u16) {
        let mut boxed = 0;
        for row in 0..height {
            let cells: Vec<char> = driver.row(row).chars().collect();
            let left = cells.iter().position(|c| "╭│╰".contains(*c));
            let right = cells.iter().rposition(|c| "╮│╯".contains(*c));
            if let (Some(left), Some(right)) = (left, right) {
                boxed += 1;
                assert!(
                    !cells[left..=right].contains(&'x'),
                    "the background shows through row {row}: {}",
                    driver.row(row)
                );
            }
        }
        assert!(boxed > 0, "no box was painted");
    }

    /// Layers are transparent, so the panel clears its own footprint before
    /// drawing: nothing painted beneath it shows through.
    #[test]
    fn the_open_panel_hides_what_is_painted_beneath_it() {
        let mut driver = Driver::<State, Msg>::new(20, 8);
        let state = State {
            open: true,
            ..State::default()
        };
        driver.render(&state, |ctx| {
            let background = vec![Line::from("x".repeat(20)); 8];
            ctx.paint_widget(ratatui::widgets::Paragraph::new(background), ctx.area());
            ctx.component("fruit", select(items()), Rect::new(0, 0, 20, 1));
        });
        assert_boxes_hide_the_background(&driver, 8);
    }

    #[test]
    fn popup_composites_only_the_panel_area() {
        let mut driver = Driver::<State, Msg>::new(20, 8);
        let state = State {
            open: true,
            ..State::default()
        };
        driver.render(&state, |ctx| {
            ctx.component("fruit", select(items()), Rect::new(0, 0, 20, 1));
            ctx.paint(|ctx| {
                ctx.widget(Line::from("outside panel"), Rect::new(0, 7, 20, 1));
            });
        });
        let row = driver.row(7);
        assert!(row.contains("outside panel"), "{row}");
    }

    #[test]
    fn panel_shifts_inside_the_frame_when_default_position_does_not_fit() {
        let mut driver = driver(20, 8);
        let state = State {
            open: true,
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 7, 20, 1), &items());
        assert!(driver.row(3).contains("Mango"), "{}", driver.row(3));
        assert!(driver.row(7).contains("╯"), "{}", driver.row(7));
    }

    #[test]
    fn keys_navigate_select_and_first_tab_closes() {
        let mut driver = driver(20, 8);
        let state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 0, 20, 1), &items());
        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Down)), &state),
            EventResult::Emit(Msg::Focused(Fruit::Papaya))
        );
        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
            EventResult::Emit(Msg::Open(false))
        );
    }

    #[test]
    fn open_select_accepts_both_shift_tab_representations_but_not_ctrl_or_alt() {
        let open = State {
            open: true,
            ..State::default()
        };
        let mut component = select(items());
        let key = |code, modifiers| Event::Key(KeyEvent { code, modifiers });

        for code in [KeyCode::Tab, KeyCode::BackTab] {
            assert_eq!(
                component.handle_event(
                    &key(
                        code,
                        Modifiers {
                            shift: true,
                            ..Modifiers::NONE
                        },
                    ),
                    &open,
                    &mut EventCtx::default(),
                ),
                EventResult::Emit(Msg::Open(false))
            );
        }
        for code in [KeyCode::Tab, KeyCode::BackTab] {
            for modifiers in [
                Modifiers {
                    ctrl: true,
                    shift: true,
                    ..Modifiers::NONE
                },
                Modifiers {
                    alt: true,
                    shift: true,
                    ..Modifiers::NONE
                },
            ] {
                assert_eq!(
                    component.handle_event(&key(code, modifiers), &open, &mut EventCtx::default(),),
                    EventResult::Ignored
                );
            }
        }
    }

    #[test]
    fn open_empty_select_can_close_with_escape_or_traversal() {
        let open = State {
            open: true,
            focus: FocusState::intent(["fruit"]),
            ..State::default()
        };
        let mut driver = driver(20, 4);
        render_select(&mut driver, &open, Rect::new(0, 0, 20, 1), &[]);

        for event in [
            Event::Key(KeyEvent::new(KeyCode::Esc)),
            Event::Key(KeyEvent::new(KeyCode::Tab)),
            Event::Key(KeyEvent {
                code: KeyCode::Tab,
                modifiers: Modifiers {
                    shift: true,
                    ..Modifiers::NONE
                },
            }),
        ] {
            assert_eq!(
                driver.event(event, &open),
                EventResult::Emit(Msg::Open(false)),
                "the parked focus path must keep an already-open empty Select dismissable"
            );
        }
    }

    #[test]
    fn open_close_commit_and_modified_key_contracts_are_explicit() {
        let closed = State::default();
        for code in [
            KeyCode::Enter,
            KeyCode::Char(' '),
            KeyCode::Up,
            KeyCode::Down,
        ] {
            let mut component = select(items());
            assert_eq!(
                component.handle_event(
                    &Event::Key(KeyEvent::new(code)),
                    &closed,
                    &mut EventCtx::default(),
                ),
                EventResult::Emit(Msg::Open(true)),
                "{code:?} opens a closed Select"
            );
        }

        let open = State {
            open: true,
            cursor: Some(Fruit::Papaya),
            ..State::default()
        };
        let mut component = select(items());
        assert_eq!(
            component.handle_event(
                &Event::Key(KeyEvent::new(KeyCode::Esc)),
                &open,
                &mut EventCtx::default(),
            ),
            EventResult::Emit(Msg::Open(false))
        );
        assert_eq!(
            component.handle_event(
                &Event::Key(KeyEvent::new(KeyCode::Char(' '))),
                &open,
                &mut EventCtx::default(),
            ),
            EventResult::Emit(Msg::Selected(Fruit::Papaya))
        );
        assert_eq!(
            component.handle_event(
                &Event::Key(KeyEvent {
                    code: KeyCode::Char('k'),
                    modifiers: Modifiers {
                        ctrl: true,
                        ..Modifiers::NONE
                    },
                }),
                &open,
                &mut EventCtx::default(),
            ),
            EventResult::Ignored
        );
        assert_eq!(
            component.handle_event(
                &Event::Paste("fruit".to_owned()),
                &open,
                &mut EventCtx::default(),
            ),
            EventResult::Ignored
        );
        assert_eq!(
            component.handle_event(
                &mouse(MouseKind::Click(MouseButton::Left), 0, 0),
                &closed,
                &mut EventCtx::default(),
            ),
            EventResult::Emit(Msg::Open(true))
        );
    }

    #[test]
    fn paging_moves_the_cursor_by_the_painted_viewport() {
        let mut driver = driver(20, 4);
        let state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 0, 20, 1), &items());

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::PageDown)), &state),
            EventResult::Emit(Msg::Focused(Fruit::Lychee)),
            "only two option rows fit in the painted panel"
        );
    }

    #[test]
    fn wheel_scrolls_the_view_and_the_offset_survives_redraw() {
        let mut driver = driver(20, 4);
        let mut state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 0, 20, 1), &items());
        assert!(driver.row(1).contains("Mango"), "{}", driver.row(1));

        assert_eq!(
            driver.event(
                mouse(MouseKind::Scroll(ScrollDirection::Down), 3, 1),
                &state
            ),
            EventResult::Consumed,
            "the wheel scrolls the view without emitting a cursor move"
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 3, 1), &state),
            EventResult::Emit(Msg::Selected(Fruit::Mango)),
            "a wheel event cannot change the identity of an option still on screen"
        );
        render_select(&mut driver, &state, Rect::new(0, 0, 20, 1), &items());
        assert!(
            driver.row(1).contains("Lychee") && driver.row(2).contains("Durian"),
            "the wheeled offset survives the redraw, cursor off-screen: {} / {}",
            driver.row(1),
            driver.row(2)
        );

        // Keyboard navigation still starts from the cursor, and the next
        // redraw scrolls it back into view from the wheeled offset.
        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Down)), &state),
            EventResult::Emit(Msg::Focused(Fruit::Papaya))
        );
        state.cursor = Some(Fruit::Papaya);
        render_select(&mut driver, &state, Rect::new(0, 0, 20, 1), &items());
        assert!(
            driver.row(1).contains("Papaya"),
            "the cursor scrolls back into view: {}",
            driver.row(1)
        );
    }

    /// The panel owns its offset, so a cursor moving within the visible
    /// options must not drag the view back toward the top.
    #[test]
    fn the_panel_keeps_its_view_while_the_cursor_stays_visible() {
        let mut driver = driver(20, 4);
        let mut state = State {
            open: true,
            cursor: Some(Fruit::Durian),
            ..State::default()
        };
        let area = Rect::new(0, 0, 20, 1);
        render_select(&mut driver, &state, area, &items());
        assert!(driver.row(1).contains("Lychee"), "{}", driver.row(1));

        state.cursor = Some(Fruit::Lychee);
        render_select(&mut driver, &state, area, &items());
        assert!(
            driver.row(1).contains("Lychee"),
            "the cursor is still visible, so the view stays put: {}",
            driver.row(1)
        );
    }

    #[test]
    fn a_released_wheel_hold_never_revives() {
        let mut driver = driver(20, 4);
        let mut state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        let area = Rect::new(0, 0, 20, 1);
        render_select(&mut driver, &state, area, &items());
        driver.event(
            mouse(MouseKind::Scroll(ScrollDirection::Down), 3, 1),
            &state,
        );
        render_select(&mut driver, &state, area, &items());
        assert!(driver.row(1).contains("Lychee"), "{}", driver.row(1));

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Down)), &state),
            EventResult::Emit(Msg::Focused(Fruit::Papaya))
        );
        state.cursor = Some(Fruit::Papaya);
        render_select(&mut driver, &state, area, &items());
        assert!(driver.row(1).contains("Papaya"), "{}", driver.row(1));

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Up)), &state),
            EventResult::Emit(Msg::Focused(Fruit::Mango))
        );
        state.cursor = Some(Fruit::Mango);
        render_select(&mut driver, &state, area, &items());
        assert!(
            driver.row(1).contains("Mango"),
            "returning to the wheel anchor must not re-take the hold: {}",
            driver.row(1)
        );
    }

    #[test]
    fn hover_moves_the_cursor_and_reopening_reanchors_the_view() {
        let mut driver = driver(20, 4);
        let mut state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        let area = Rect::new(0, 0, 20, 1);
        render_select(&mut driver, &state, area, &items());

        assert_eq!(
            driver.event(mouse(MouseKind::Moved, 3, 2), &state),
            EventResult::Emit(Msg::Focused(Fruit::Papaya)),
            "hover moves the one cursor, as in List"
        );

        // Hold the view away from the cursor, then close and reopen: the
        // held offset dies with the panel's identity and the view anchors
        // to the cursor again.
        assert_eq!(
            driver.event(
                mouse(MouseKind::Scroll(ScrollDirection::Down), 3, 1),
                &state
            ),
            EventResult::Consumed
        );
        render_select(&mut driver, &state, area, &items());
        assert!(driver.row(1).contains("Lychee"), "{}", driver.row(1));
        state.open = false;
        render_select(&mut driver, &state, area, &items());
        state.open = true;
        render_select(&mut driver, &state, area, &items());
        assert!(
            driver.row(1).contains("Mango"),
            "a reopened panel anchors to the cursor: {}",
            driver.row(1)
        );
    }

    #[test]
    fn custom_option_rows_preserve_explicit_span_colors() {
        let mut driver = Driver::<State, Msg>::new(20, 6);
        let state = State {
            open: true,
            selected: Some(Fruit::Mango),
            ..State::default()
        };
        let mut style = SelectStyle::fallback();
        style.option_foreground = Color::Yellow;
        style.panel_background = Color::Blue;

        driver.render(&state, |ctx| {
            ctx.component(
                "fruit",
                select(items())
                    .paint_item(|_: &State, row| {
                        if row.selected {
                            Text::from(Span::styled(
                                row.label.to_string(),
                                Style::new().fg(Color::Magenta).bg(Color::Green),
                            ))
                        } else {
                            Text::from(row.label.to_string())
                        }
                    })
                    .style(move |_| style),
                Rect::new(0, 0, 20, 1),
            );
        });

        let buffer = driver.buffer();
        let explicit = buffer.cell((1, 1)).expect("explicitly colored span");
        assert_eq!(explicit.fg, Color::Magenta, "explicit colors win");
        assert_eq!(explicit.bg, Color::Green);
        let inherited = buffer.cell((1, 2)).expect("unstyled span");
        assert_eq!(
            inherited.fg,
            Color::Yellow,
            "unstyled text inherits the option-state colors"
        );
        assert_eq!(inherited.bg, Color::Blue);
    }

    /// The panel builds custom rows for the options it paints and no others, so
    /// a scrolled panel's rows still belong to the options beneath them.
    #[test]
    fn a_scrolled_panel_builds_custom_rows_for_the_options_on_screen() {
        let mut driver = Driver::<State, Msg>::new(20, 4);
        let state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        let seen = Rc::new(std::cell::RefCell::new(Vec::new()));
        let area = Rect::new(0, 0, 20, 1);
        let draw = |driver: &mut Driver<State, Msg>,
                    recorded: Rc<std::cell::RefCell<Vec<usize>>>| {
            driver.render(&state, |ctx| {
                let recorded = Rc::clone(&recorded);
                ctx.component(
                    "fruit",
                    select(items()).paint_item(move |_: &State, row: ListItemState<'_, Fruit>| {
                        recorded.borrow_mut().push(row.index);
                        Text::from(row.label.to_string())
                    }),
                    area,
                );
            });
        };

        draw(&mut driver, Rc::clone(&seen));
        assert_eq!(*seen.borrow(), vec![0, 1], "two options fit in the panel");

        assert_eq!(
            driver.event(
                mouse(MouseKind::Scroll(ScrollDirection::Down), 3, 1),
                &state
            ),
            EventResult::Consumed
        );
        seen.borrow_mut().clear();
        draw(&mut driver, Rc::clone(&seen));

        assert_eq!(
            *seen.borrow(),
            vec![2, 3],
            "the scrolled window keeps the options' own indices"
        );
        let row = driver.row(1);
        assert!(row.contains("Lychee"), "{row}");
    }

    /// A bound cursor on a disabled option is never silently moved elsewhere,
    /// and committing it is refused — `List`'s contract.
    #[test]
    fn a_disabled_cursor_is_neither_retargeted_nor_committed() {
        let mut items = items();
        items[1] = ListItem::new(Fruit::Papaya, "Papaya").disabled(true);
        let state = State {
            open: true,
            cursor: Some(Fruit::Papaya),
            ..State::default()
        };
        let mut component = select(items);

        // The cursor really is on the disabled option: moving up from it
        // reaches Mango. A retargeted cursor would already be on Mango and
        // would have nowhere to go.
        assert_eq!(
            component.handle_event(
                &Event::Key(KeyEvent::new(KeyCode::Up)),
                &state,
                &mut EventCtx::default(),
            ),
            EventResult::Emit(Msg::Focused(Fruit::Mango))
        );
        for code in [KeyCode::Enter, KeyCode::Char(' ')] {
            assert_eq!(
                component.handle_event(
                    &Event::Key(KeyEvent::new(code)),
                    &state,
                    &mut EventCtx::default(),
                ),
                EventResult::Ignored,
                "{code:?} must not commit a disabled option"
            );
        }
    }

    /// An all-disabled Select is inert from the keyboard, as a `List` is: it
    /// does not even open onto a panel nothing can be chosen from.
    #[test]
    fn an_all_disabled_select_ignores_keys_instead_of_opening() {
        let items: Vec<ListItem<Fruit>> = items()
            .into_iter()
            .map(|item| {
                let value = *item.value();
                ListItem::new(value, item.label()).disabled(true)
            })
            .collect();
        let closed = State::default();
        let mut component = select(items);

        for code in [
            KeyCode::Enter,
            KeyCode::Char(' '),
            KeyCode::Up,
            KeyCode::Down,
        ] {
            assert_eq!(
                component.handle_event(
                    &Event::Key(KeyEvent::new(code)),
                    &closed,
                    &mut EventCtx::default(),
                ),
                EventResult::Ignored,
                "{code:?} must not open a Select with nothing to choose"
            );
        }
    }

    /// The pointer agrees with the keys: a click on an all-disabled trigger
    /// does not open a panel the keyboard could then never close, since the
    /// Select is not focusable. Guarding only the key path opens it.
    #[test]
    fn an_all_disabled_select_does_not_open_on_a_click() {
        let mut driver = driver(20, 8);
        let state = State::default();
        let all_disabled: Vec<ListItem<Fruit>> = items()
            .into_iter()
            .map(|item| item.disabled(true))
            .collect();
        render_select(&mut driver, &state, Rect::new(0, 0, 20, 1), &all_disabled);
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 3, 0), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 3, 0), &state),
            EventResult::Ignored
        );
    }

    /// A hand and a hover fill over the trigger say a click opens it. Without
    /// an `open` binding, or with nothing enabled to choose, a click does
    /// nothing, so the trigger stays at rest under the pointer.
    #[test]
    fn the_trigger_answers_hover_only_where_a_click_opens_it() {
        // The pointer shape over the trigger, and its background before and
        // while the pointer is over it.
        let hover = |select: fn() -> Select<Fruit, State, Msg>| {
            let mut driver = driver(20, 8);
            let state = State::default();
            let declare = |ctx: &mut DeclareCtx<'_, State, Msg>| {
                ctx.component("fruit", select(), Rect::new(0, 0, 20, 1));
            };
            driver.render(&state, declare);
            let rest = driver.cell(3, 0).bg;
            driver.event(mouse(MouseKind::Moved, 3, 0), &state);
            driver.render(&state, declare);
            (driver.ratcn.pointer_shape(), rest, driver.cell(3, 0).bg)
        };
        let (shape, rest, hovered) = hover(|| select(items()));
        assert_eq!(shape, PointerShape::Pointer);
        assert_ne!(hovered, rest, "an openable trigger fills under the pointer");
        for (name, inert) in [
            (
                "no open binding",
                (|| Select::new(items()).selection(|state: &State| state.selected, Msg::Selected))
                    as fn() -> Select<Fruit, State, Msg>,
            ),
            ("nothing to choose", || {
                select(
                    items()
                        .into_iter()
                        .map(|item| item.disabled(true))
                        .collect(),
                )
            }),
        ] {
            let (shape, rest, hovered) = hover(inert);
            assert_eq!(shape, PointerShape::Default, "{name}");
            assert_eq!(hovered, rest, "{name}: the trigger stays at rest");
        }
    }

    /// A redraw between press and release can move another option under the
    /// pointer. The click must not commit it: the user pressed the other one.
    #[test]
    fn a_click_never_commits_an_option_a_redraw_moved_under_the_press() {
        let mut driver = driver(20, 12);
        let state = State {
            open: true,
            ..State::default()
        };
        let trigger = Rect::new(0, 4, 20, 1);
        render_select(&mut driver, &state, trigger, &items());
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 3, 4), &state);
        let mut reversed = items();
        reversed.reverse();
        render_select(&mut driver, &state, trigger, &reversed);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 3, 4), &state),
            EventResult::Consumed,
            "Mango was pressed; Durian is under the release"
        );
    }

    /// A press on a disabled option is dead, so releasing it on an enabled
    /// one commits nothing; neither does a release on another option. Drift
    /// within the pressed option still clicks.
    #[test]
    fn a_click_commits_only_the_option_it_pressed() {
        let mut driver = driver(20, 12);
        let state = State {
            open: true,
            ..State::default()
        };
        let mut options = items();
        options[1] = ListItem::new(Fruit::Papaya, "Papaya").disabled(true);
        render_select(&mut driver, &state, Rect::new(0, 4, 20, 1), &options);

        driver.event(mouse(MouseKind::Down(MouseButton::Left), 3, 5), &state);
        driver.event(mouse(MouseKind::Drag(MouseButton::Left), 3, 6), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 3, 6), &state),
            EventResult::Consumed,
            "pressed on disabled Papaya, released on Lychee"
        );

        driver.event(mouse(MouseKind::Down(MouseButton::Left), 3, 4), &state);
        driver.event(mouse(MouseKind::Drag(MouseButton::Left), 3, 7), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 3, 7), &state),
            EventResult::Consumed,
            "pressed on Mango, released on Durian"
        );

        driver.event(mouse(MouseKind::Down(MouseButton::Left), 3, 4), &state);
        driver.event(mouse(MouseKind::Drag(MouseButton::Left), 8, 4), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 8, 4), &state),
            EventResult::Emit(Msg::Selected(Fruit::Mango)),
            "drift within the pressed option still clicks"
        );
    }

    /// An open Select closes on plain Esc only, while a Dialog's dismiss chord
    /// ignores Shift. So inside a Dialog, Shift+Esc passes the open panel by
    /// and dismisses the Dialog, as keyboard.md says.
    #[test]
    fn shift_esc_in_a_dialog_skips_an_open_select_and_dismisses_the_dialog() {
        let mut driver = driver(20, 12);
        let state = State {
            open: true,
            focus: FocusState::intent(["dialog", "fruit"]),
            ..State::default()
        };
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                "dialog",
                crate::Dialog::new()
                    .on_dismiss(|| Msg::Dismissed)
                    .content(1, |ctx| {
                        ctx.component("fruit", select(items()), ctx.area());
                    }),
                area,
            );
        });
        assert_eq!(
            driver.event(key(KeyCode::Esc), &state),
            EventResult::Emit(Msg::Open(false)),
            "plain Esc closes the panel first"
        );
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        assert_eq!(
            driver.event(
                Event::Key(KeyEvent {
                    code: KeyCode::Esc,
                    modifiers: shift,
                }),
                &state
            ),
            EventResult::Emit(Msg::Dismissed)
        );
    }

    /// Keys read the cursor fresh, so several arrive between frames and each
    /// builds on the last one the app applied; reading a cursor cached at
    /// paint would emit Papaya twice.
    #[test]
    fn consecutive_keys_compose_without_a_redraw() {
        let mut driver = driver(20, 12);
        let mut state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            focus: FocusState::intent(["fruit"]),
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 4, 20, 1), &items());
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Fruit::Papaya))
        );
        state.cursor = Some(Fruit::Papaya);
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Fruit::Lychee))
        );
        state.cursor = Some(Fruit::Lychee);
        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Selected(Fruit::Lychee))
        );
    }

    /// The cursor and the selection are values, not rows: reordering the
    /// options keeps both on the same fruit, wherever it now sits.
    #[test]
    fn reordering_keeps_the_cursor_and_selection_on_their_values() {
        let mut driver = driver(20, 12);
        let state = State {
            open: true,
            cursor: Some(Fruit::Papaya),
            selected: Some(Fruit::Lychee),
            focus: FocusState::intent(["fruit"]),
        };
        let mut reversed = items();
        reversed.reverse();
        render_select(&mut driver, &state, Rect::new(0, 6, 20, 1), &reversed);
        // Durian, Lychee, Papaya, Mango: the step after Papaya is now Mango.
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Fruit::Mango))
        );
        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Selected(Fruit::Papaya))
        );
        let closed = State {
            open: false,
            ..state
        };
        render_select(&mut driver, &closed, Rect::new(0, 6, 20, 1), &reversed);
        assert!(
            driver.row(6).contains("Lychee"),
            "the trigger shows the selected value: {}",
            driver.row(6)
        );
    }

    /// With nothing to commit to, a click still moves the cursor — `List`'s
    /// behavior for the same binding combination.
    #[test]
    fn clicking_without_a_selection_binding_moves_the_cursor() {
        let mut driver = driver(20, 6);
        let state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        let area = Rect::new(0, 0, 20, 1);
        driver.render(&state, |ctx| {
            ctx.component(
                "fruit",
                Select::new(items())
                    .open(|state: &State| state.open, Msg::Open)
                    .item_focus(|state: &State| state.cursor, Msg::Focused),
                area,
            );
        });

        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 3, 2), &state),
            EventResult::Emit(Msg::Focused(Fruit::Papaya))
        );
    }

    /// The popup is not modal, so a key it has no use for reaches the app,
    /// exactly as it would over a `List`.
    #[test]
    fn an_open_select_does_not_swallow_app_hotkeys() {
        let state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        let mut component = select(items());

        for code in [KeyCode::Delete, KeyCode::Backspace, KeyCode::F(5)] {
            assert_eq!(
                component.handle_event(
                    &Event::Key(KeyEvent::new(code)),
                    &state,
                    &mut EventCtx::default(),
                ),
                EventResult::Ignored,
                "{code:?} must bubble to the app"
            );
        }
    }

    #[test]
    fn panel_pointer_hit_testing_uses_painted_viewport() {
        let mut driver = driver(20, 6);
        let state = State {
            open: true,
            cursor: Some(Fruit::Durian),
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 0, 20, 1), &items());
        assert!(driver.row(2).contains("Papaya"), "{}", driver.row(2));
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 3, 2), &state),
            EventResult::Emit(Msg::Selected(Fruit::Papaya))
        );
    }

    #[test]
    fn outside_press_uses_the_open_bindings_close_message() {
        let mut driver = driver(20, 8);
        let state = State {
            open: true,
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 0, 20, 1), &items());
        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 19, 7), &state),
            EventResult::Emit(Msg::Open(false))
        );
    }

    #[test]
    fn clicking_the_first_option_selects_it_where_the_panel_overlays_the_trigger() {
        let mut driver = driver(20, 12);
        let state = State {
            open: true,
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 4, 20, 1), &items());

        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 3, 4), &state),
            EventResult::Consumed,
            "pressing the overlaid option must not dismiss the popup"
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 3, 4), &state),
            EventResult::Emit(Msg::Selected(Fruit::Mango))
        );
    }

    #[test]
    fn closing_selection_cannot_commit_twice_before_redraw() {
        let mut driver = driver(20, 12);
        let mut state = State {
            open: true,
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 4, 20, 1), &items());
        let click = mouse(MouseKind::Click(MouseButton::Left), 3, 4);

        assert_eq!(
            driver.event(click.clone(), &state),
            EventResult::Emit(Msg::Selected(Fruit::Mango))
        );
        state.open = false;
        assert_eq!(
            driver.event(click, &state),
            EventResult::Consumed,
            "the retained popup reads current open state before handling the second click"
        );
    }

    /// The same guarantee through the runtime's own click synthesis: after
    /// the app closes the panel, the retained popup still covers its
    /// footprint, the trigger row included, and commits nothing there.
    #[test]
    fn closing_selection_cannot_commit_twice_before_redraw_by_raw_press() {
        let mut driver = driver(20, 12);
        let mut state = State {
            open: true,
            ..State::default()
        };
        render_select(&mut driver, &state, Rect::new(0, 4, 20, 1), &items());
        let click = |driver: &mut Driver<State, Msg>, state: &State, row| {
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 3, row), state);
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 3, row), state)
        };

        assert_eq!(
            click(&mut driver, &state, 5),
            EventResult::Emit(Msg::Selected(Fruit::Papaya))
        );
        state.open = false;
        state.selected = Some(Fruit::Papaya);
        assert_eq!(click(&mut driver, &state, 5), EventResult::Consumed);
        assert_eq!(
            click(&mut driver, &state, 4),
            EventResult::Consumed,
            "the trigger row is still under the retained panel"
        );
    }

    #[test]
    fn popup_layers_above_content_inside_a_modal() {
        let mut driver = Driver::<State, Msg>::new(20, 8);
        let state = State {
            open: true,
            ..State::default()
        };
        driver.render(&state, |ctx| {
            ctx.modal_scope("modal", frame_area(), ScopeOptions::default(), |ctx| {
                ctx.component("fruit", select(items()), Rect::new(0, 0, 20, 1));
                ctx.paint(|ctx| {
                    ctx.widget(Line::from("modal sibling"), Rect::new(0, 2, 20, 1));
                });
            });
        });
        let row = driver.row(2);
        assert!(row.contains("Papaya"), "{row}");
        assert!(!row.contains("modal sibling"));
    }

    #[test]
    fn a_step_key_opens_a_closed_select_and_other_letters_bubble() {
        let closed = State {
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        let mut component = select(items());
        assert_eq!(
            component.handle_event(
                &Event::Key(KeyEvent::new(KeyCode::Char('j'))),
                &closed,
                &mut EventCtx::default(),
            ),
            EventResult::Emit(Msg::Open(true)),
            "a step key on a closed Select opens it, as Down does"
        );
        assert_eq!(
            component.handle_event(
                &Event::Key(KeyEvent::new(KeyCode::Char('x'))),
                &closed,
                &mut EventCtx::default(),
            ),
            EventResult::Ignored,
            "any other letter bubbles: there is no typeahead"
        );
    }

    #[test]
    fn open_selection_without_item_focus_is_pointer_only() {
        let state = State::default();
        let mut component = Select::new(items())
            .open(|state: &State| state.open, Msg::Open)
            .selection(|state: &State| state.selected, Msg::Selected);

        assert!(!component.scope_options(&state).focusable);
        assert_eq!(
            component.handle_event(
                &Event::Key(KeyEvent::new(KeyCode::Down)),
                &state,
                &mut EventCtx::default(),
            ),
            EventResult::Ignored
        );
        assert_eq!(
            component.handle_event(
                &mouse(MouseKind::Click(MouseButton::Left), 0, 0),
                &state,
                &mut EventCtx::default(),
            ),
            EventResult::Emit(Msg::Open(true))
        );
    }

    #[test]
    fn incomplete_binding_combinations_never_claim_keyboard_focus() {
        let state = State::default();
        let mut component = Select::new(items())
            .open(|state: &State| state.open, Msg::Open)
            .item_focus(|state: &State| state.cursor, Msg::Focused);

        assert!(!component.scope_options(&state).focusable);
        assert_eq!(
            component.handle_event(
                &Event::Key(KeyEvent::new(KeyCode::Down)),
                &state,
                &mut EventCtx::default(),
            ),
            EventResult::Ignored,
            "a Select without a selection commit channel must not consume keyboard navigation"
        );
    }

    fn tall_select(items: Vec<ListItem<Fruit>>) -> Select<Fruit, State, Msg> {
        select(items)
            .paint_item(|_state: &State, row| {
                Text::from(vec![
                    Line::from(row.label.to_string()),
                    Line::from(format!("  focused={}", row.focused)),
                ])
            })
            .row_height(2)
    }

    #[test]
    fn custom_multi_row_options_render_at_the_declared_row_height() {
        let mut driver = Driver::<State, Msg>::new(20, 12);
        let state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        driver.render(&state, |ctx| {
            ctx.component("fruit", tall_select(items()), Rect::new(0, 4, 20, 1));
        });

        let row = |y: u16| -> String {
            let buffer = driver.buffer();
            (0..20)
                .map(|x| buffer.cell((x, y)).expect("cell").symbol())
                .collect()
        };
        // Panel: border, then two rows per option.
        assert!(row(3).contains("Mango"), "{}", row(3));
        assert!(row(4).contains("focused=true"), "{}", row(4));
        assert!(row(5).contains("Papaya"), "{}", row(5));
        assert!(row(6).contains("focused=false"), "{}", row(6));
    }

    #[test]
    fn multi_row_click_hit_testing_divides_by_row_height() {
        let mut driver = Driver::<State, Msg>::new(20, 12);
        let state = State {
            open: true,
            cursor: Some(Fruit::Mango),
            ..State::default()
        };
        driver.render(&state, |ctx| {
            ctx.component("fruit", tall_select(items()), Rect::new(0, 4, 20, 1));
        });

        // The first option occupies two rows; a click on its second row still
        // selects it, and the next option starts two rows down.
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 3, 4), &state),
            EventResult::Emit(Msg::Selected(Fruit::Mango)),
            "the second line belongs to the first option"
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 3, 5), &state),
            EventResult::Emit(Msg::Selected(Fruit::Papaya))
        );
    }

    #[test]
    fn a_disabled_select_is_not_focusable_and_ignores_keys() {
        let state = State::default();
        let mut disabled = select(items()).disabled(true);
        assert!(!disabled.scope_options(&state).focusable);
        assert_eq!(
            disabled.handle_event(
                &Event::Key(KeyEvent::new(KeyCode::Enter)),
                &state,
                &mut EventCtx::default()
            ),
            EventResult::Ignored
        );
    }

    /// What a select looks like, pinned: a change to how options are painted
    /// must leave every one of these frames exactly as recorded.
    fn painted_select_frames() -> [String; 3] {
        use crate::test_support::styled_snapshot;
        use ratatui::style::Stylize;

        let with_durian_disabled = || {
            let mut items = items();
            items[3] = ListItem::new(Fruit::Durian, "Durian").disabled(true);
            items
        };
        let fixed = |open: bool, cursor: Fruit, selected: Option<Fruit>| {
            Select::new(with_durian_disabled())
                .placeholder("Pick a fruit")
                .open(move |_: &State| open, Msg::Open)
                .item_focus(move |_: &State| Some(cursor), Msg::Focused)
                .selection(move |_: &State| selected, Msg::Selected)
        };

        // Closed: a placeholder, a focused value, and a disabled value.
        let state = State {
            focus: FocusState::intent(["valued"]),
            ..State::default()
        };
        let mut closed = driver(16, 3);
        closed.render(&state, |ctx| {
            ctx.component(
                "placeholder",
                fixed(false, Fruit::Mango, None),
                Rect::new(0, 0, 16, 1),
            );
            ctx.component(
                "valued",
                fixed(false, Fruit::Mango, Some(Fruit::Papaya)),
                Rect::new(0, 1, 16, 1),
            );
            ctx.component(
                "disabled",
                fixed(false, Fruit::Mango, Some(Fruit::Papaya)).disabled(true),
                Rect::new(0, 2, 16, 1),
            );
        });

        // Open: default markers over a disabled option; custom markers
        // scrolled to the cursor; custom two-row options with an explicit
        // span color.
        let mut open = driver(48, 8);
        open.render(&state, |ctx| {
            ctx.component(
                "markers",
                fixed(true, Fruit::Papaya, Some(Fruit::Mango)),
                Rect::new(0, 3, 16, 1),
            );
            ctx.component(
                "custom",
                fixed(true, Fruit::Lychee, Some(Fruit::Papaya))
                    .max_visible_items(2)
                    .selected_marker("[x]")
                    .unselected_marker("[ ]"),
                Rect::new(16, 3, 16, 1),
            );
            ctx.component(
                "painted",
                Select::new(items())
                    .open(|_: &State| true, Msg::Open)
                    .item_focus(|_: &State| Some(Fruit::Durian), Msg::Focused)
                    .selection(|_: &State| Some(Fruit::Mango), Msg::Selected)
                    .max_visible_items(2)
                    .row_height(2)
                    .paint_item(|_, row| {
                        Text::from(vec![
                            Line::from(row.label.to_string()),
                            Line::from(format!(" #{}", row.index).magenta()),
                        ])
                    }),
                Rect::new(32, 3, 16, 1),
            );
        });

        let theme = Theme::default_dark();
        let mut buffer = Buffer::empty(Rect::new(0, 0, 32, 6));
        standalone_widgets(&theme, &mut buffer);
        [
            styled_snapshot(closed.buffer()),
            styled_snapshot(open.buffer()),
            styled_snapshot(&buffer),
        ]
    }

    /// The paint-only widget on its own: a scrolled panel with the default
    /// markers, and a panel of custom two-row options too tall to show both.
    fn standalone_widgets(theme: &Theme, buffer: &mut Buffer) {
        let options = ["Mango", "Papaya", "Lychee", "Durian"];
        SelectWidget::new(Some("Papaya"))
            .open(true)
            .options(&options)
            .first_item(1)
            .focused_item(Some(2))
            .selected_item(Some(1))
            .disabled_items(&[false, false, false, true])
            .focused(true)
            .themed(theme)
            .render(Rect::new(0, 0, 16, 6), buffer);
        let rows = [
            Text::from(vec![Line::from("Mango"), Line::from(" sweet")]),
            Text::from(vec![Line::from("Papaya"), Line::from(" soft")]),
        ];
        SelectWidget::new(None)
            .placeholder("Pick")
            .open(true)
            .options(&options[..2])
            .visible_item_rows(&rows)
            .row_height(2)
            .focused_item(Some(0))
            .themed(theme)
            .render(Rect::new(16, 0, 16, 6), buffer);
    }

    const RECORDED_SELECT_FRAMES: [&str; 3] = [
        r" Pick a fruit ∨ |
 Papaya       ∨ |
 Papaya       ∨ |
abbbbbbbbbbbbaba
cddddddcccccccec
fggggggfffffffgf
a: Reset on #1F1F1F NONE
b: #A1A1A1 on #1F1F1F NONE
c: Reset on #2F2F2F NONE
d: #FAFAFA on #2F2F2F NONE
e: #A1A1A1 on #2F2F2F NONE
f: Reset on #191919 NONE
g: #666666 on #191919 NONE
",
        r"                                                |
                                                |
╭──────────────╮╭──────────────╮╭──────────────╮|
│ ● Mango      ││ [x] Papaya   ││Lychee        │|
│ ○ Papaya     ││ [ ] Lychee   ││ #2           │|
│ ○ Lychee     │╰──────────────╯│Durian        │|
│ ○ Durian     │                │ #3           │|
╰──────────────╯                ╰──────────────╯|
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
bccddddddddddddbbccccddddddddddbbeeeeeeeeeeeeeeb
bffffffffffffffbbffffffffffffffbbgggeeeeeeeeeeeb
beeeeeeeeeeeeeebbbbbbbbbbbbbbbbbbffffffffffffffb
bhhhhhhhhhhhhhhbaaaaaaaaaaaaaaaabiiifffffffffffb
bbbbbbbbbbbbbbbbaaaaaaaaaaaaaaaabbbbbbbbbbbbbbbb
a: Reset on Reset NONE
b: #616161 on #2F2F2F NONE
c: #E5E5E5 on #2F2F2F NONE
d: #FAFAFA on #2F2F2F NONE
e: #A1A1A1 on #2F2F2F NONE
f: #FAFAFA on #4A4A4A NONE
g: Magenta on #2F2F2F NONE
h: #666666 on #191919 NONE
i: Magenta on #4A4A4A NONE
",
        r" Papaya       ∧  Pick         ∧ |
╭──────────────╮╭──────────────╮|
│ ● Papaya     ││Mango         │|
│ ○ Lychee     ││ sweet        │|
│ ○ Durian     │╰──────────────╯|
╰──────────────╯                |
abbbbbbaaaaaaacadeeeeddddddddded
ffffffffffffffffffffffffffffffff
fggbbbbbbbbbbbbffhhhhhhhhhhhhhhf
fhhhhhhhhhhhhhhffhhhhhhhhhhhhhhf
fiiiiiiiiiiiiiifffffffffffffffff
ffffffffffffffffjjjjjjjjjjjjjjjj
a: Reset on #2F2F2F NONE
b: #FAFAFA on #2F2F2F NONE
c: #A1A1A1 on #2F2F2F NONE
d: Reset on #1F1F1F NONE
e: #A1A1A1 on #1F1F1F NONE
f: #616161 on #2F2F2F NONE
g: #E5E5E5 on #2F2F2F NONE
h: #FAFAFA on #4A4A4A NONE
i: #666666 on #191919 NONE
j: Reset on Reset NONE
",
    ];

    #[test]
    fn select_frames_paint_exactly_as_recorded() {
        for (painted, recorded) in painted_select_frames().iter().zip(RECORDED_SELECT_FRAMES) {
            assert_eq!(painted, recorded);
        }
    }

    #[allow(
        clippy::large_types_passed_by_value,
        reason = "callers build the widget in the argument"
    )]
    fn painted(widget: SelectWidget<'_>, width: u16, height: u16) -> String {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        widget.render(area, &mut buffer);
        crate::test_support::styled_snapshot(&buffer)
    }

    const FRUITS: [&str; 5] = ["Mango", "Papaya", "Lychee", "Durian", "Guava"];

    // The paint-only widget's frames, pinned: a plain-ratatui caller must
    // keep seeing exactly these cells.

    #[test]
    fn standalone_open_panel_paints_default_markers_and_row_states() {
        let widget = SelectWidget::new(Some("Papaya"))
            .open(true)
            .options(&FRUITS)
            .focused_item(Some(2))
            .selected_item(Some(1))
            // Shorter than the options: the rest are enabled.
            .disabled_items(&[false, false, false, true])
            .focused(true)
            .themed(&Theme::default_dark());

        assert_eq!(
            painted(widget, 16, 8),
            r" Papaya       ∧ |
╭──────────────╮|
│ ○ Mango      │|
│ ● Papaya     │|
│ ○ Lychee     │|
│ ○ Durian     │|
│ ○ Guava      │|
╰──────────────╯|
abbbbbbaaaaaaaca
dddddddddddddddd
dccccccccccccccd
deebbbbbbbbbbbbd
dffffffffffffffd
dggggggggggggggd
dccccccccccccccd
dddddddddddddddd
a: Reset on #2F2F2F NONE
b: #FAFAFA on #2F2F2F NONE
c: #A1A1A1 on #2F2F2F NONE
d: #616161 on #2F2F2F NONE
e: #E5E5E5 on #2F2F2F NONE
f: #FAFAFA on #4A4A4A NONE
g: #666666 on #191919 NONE
"
        );
    }

    #[test]
    fn standalone_first_item_near_the_end_leaves_blank_panel_rows() {
        let widget = SelectWidget::new(None)
            .open(true)
            .options(&FRUITS)
            .first_item(3)
            .focused_item(Some(4))
            .themed(&Theme::default_dark());

        assert_eq!(
            painted(widget, 16, 8),
            r"              ∧ |
╭──────────────╮|
│ ○ Durian     │|
│ ○ Guava      │|
│              │|
│              │|
│              │|
╰──────────────╯|
aaaaaaaaaaaaaaba
cccccccccccccccc
cddddddddddddddc
ceeeeeeeeeeeeeec
cffffffffffffffc
cffffffffffffffc
cffffffffffffffc
cccccccccccccccc
a: Reset on #1F1F1F NONE
b: #A1A1A1 on #1F1F1F NONE
c: #616161 on #2F2F2F NONE
d: #A1A1A1 on #2F2F2F NONE
e: #FAFAFA on #4A4A4A NONE
f: Reset on #2F2F2F NONE
"
        );
    }

    #[test]
    fn standalone_item_rows_pad_clip_and_leave_missing_rows_blank() {
        let rows = [
            Text::from(vec![Line::from("Mango"), Line::from(" sweet")]),
            Text::from("Papaya"),
            Text::from(vec![
                Line::from("Lychee"),
                Line::from(" pink"),
                Line::from(" gone"),
            ]),
        ];
        let widget = SelectWidget::new(None)
            .placeholder("Pick")
            .open(true)
            .options(&FRUITS[..4])
            .visible_item_rows(&rows)
            .row_height(2)
            .focused_item(Some(0))
            .selected_item(Some(1))
            .disabled_items(&[false, false, true])
            .themed(&Theme::default_dark());

        assert_eq!(
            painted(widget, 16, 11),
            r" Pick         ∧ |
╭──────────────╮|
│Mango         │|
│ sweet        │|
│Papaya        │|
│              │|
│Lychee        │|
│ pink         │|
│              │|
│              │|
╰──────────────╯|
abbbbaaaaaaaaaba
cccccccccccccccc
cddddddddddddddc
cddddddddddddddc
ceeeeeeeeeeeeeec
ceeeeeeeeeeeeeec
cffffffffffffffc
cffffffffffffffc
cggggggggggggggc
cggggggggggggggc
cccccccccccccccc
a: Reset on #1F1F1F NONE
b: #A1A1A1 on #1F1F1F NONE
c: #616161 on #2F2F2F NONE
d: #FAFAFA on #4A4A4A NONE
e: #FAFAFA on #2F2F2F NONE
f: #666666 on #191919 NONE
g: #A1A1A1 on #2F2F2F NONE
"
        );
    }

    #[test]
    fn standalone_explicit_style_and_row_height_zero_reading_as_one() {
        let mut style = SelectStyle::fallback();
        style.panel_background = Color::Blue;
        style.focused_option_background = Color::Rgb(9, 8, 7);
        style.selected_marker = Color::Red;
        let widget = SelectWidget::new(Some("Mango"))
            .open(true)
            .options(&FRUITS[..2])
            .row_height(0)
            .focused_item(Some(1))
            .selected_item(Some(0))
            .style(style);

        assert_eq!(
            painted(widget, 12, 5),
            r" Mango    ∧ |
╭──────────╮|
│ ● Mango  │|
│ ○ Papaya │|
╰──────────╯|
aaaaaaaaaaba
cccccccccccc
cddeeeeeeeec
cffffffffffc
cccccccccccc
a: Reset on Reset NONE
b: DarkGray on Reset NONE
c: DarkGray on Blue NONE
d: Red on Blue NONE
e: Reset on Blue NONE
f: Black on #090807 NONE
"
        );
    }

    /// The style picks the glyphs of the panel's border, drawn by the widget
    /// and by the component's popup alike. Left alone it stays rounded.
    #[test]
    fn the_style_picks_the_panel_border_glyphs() {
        let theme = Theme::default_dark();
        let area = Rect::new(0, 0, 16, 5);
        for (style, border) in [
            (SelectStyle::fallback(), BorderStyle::Rounded),
            (SelectStyle::from_theme(&theme), BorderStyle::Rounded),
            (
                SelectStyle {
                    border_style: BorderStyle::Single,
                    ..SelectStyle::fallback()
                },
                BorderStyle::Single,
            ),
        ] {
            let mut buffer = Buffer::empty(area);
            SelectWidget::new(None)
                .open(true)
                .options(&["Mango", "Papaya"])
                .style(style)
                .render(area, &mut buffer);
            assert_border(&buffer, Rect::new(0, 1, 16, 4), border);
        }

        let mut driver = driver(16, 10);
        let state = State {
            open: true,
            ..State::default()
        };
        driver.render(&state, |ctx| {
            let select = select(items()).style(|theme| SelectStyle {
                border_style: BorderStyle::Double,
                ..SelectStyle::from_theme(theme)
            });
            ctx.component("select", select, Rect::new(0, 1, 16, 1));
        });
        assert_border(driver.buffer(), Rect::new(0, 0, 16, 6), BorderStyle::Double);
    }

    /// A titled trigger is a titled Input's box: a border three rows tall, the
    /// value inside it, every cell a click target, and drawn whole or not at
    /// all.
    #[test]
    fn a_titled_trigger_is_boxed_and_opens_from_any_cell() {
        let mut driver = driver(12, 6);
        let state = State {
            selected: Some(Fruit::Mango),
            ..State::default()
        };
        let titled = || select(items()).title("Fruit");
        assert_eq!(titled().height(), 3);
        driver.render(&state, |ctx| {
            ctx.component("select", titled(), Rect::new(0, 1, 12, 5));
        });
        assert_eq!(driver.row(1), "┌Fruit─────┐");
        assert_eq!(driver.row(2), "│ Mango  ∨ │");
        assert_eq!(driver.row(3), "└──────────┘");
        for (column, row) in [(0, 1), (5, 2), (11, 3)] {
            driver.event(
                mouse(MouseKind::Down(MouseButton::Left), column, row),
                &state,
            );
            assert_eq!(
                driver.event(mouse(MouseKind::Up(MouseButton::Left), column, row), &state),
                EventResult::Emit(Msg::Open(true)),
                "({column}, {row})"
            );
        }

        driver.render(&state, |ctx| {
            ctx.component("select", titled(), Rect::new(0, 1, 12, 2));
        });
        assert_eq!(driver.row(1).trim(), "", "two rows cannot hold the box");
        assert_eq!(
            driver.event(key(KeyCode::Tab), &state),
            EventResult::Ignored,
            "nothing painted, nothing to focus"
        );

        // Two columns are all border, so there is no value to show either.
        driver.render(&state, |ctx| {
            ctx.component("select", titled(), Rect::new(0, 1, 2, 3));
        });
        let press = mouse(MouseKind::Down(MouseButton::Left), 0, 2);
        driver.event(press, &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 0, 2), &state),
            EventResult::Ignored,
            "a box with no value cell opens on nothing"
        );
    }

    /// The open panel covers the titled trigger edge to edge, so its first
    /// option lands on the value's row and no piece of the box shows beside it.
    #[test]
    fn the_panel_covers_a_titled_trigger() {
        let mut driver = driver(12, 8);
        let state = State {
            open: true,
            ..State::default()
        };
        driver.render(&state, |ctx| {
            ctx.component(
                "select",
                select(items()).title("Fruit"),
                Rect::new(0, 1, 12, 3),
            );
        });
        assert_border(
            driver.buffer(),
            Rect::new(0, 1, 12, 6),
            BorderStyle::Rounded,
        );
        assert!(driver.row(2).contains("Mango"));

        // The widget has no layer to put the panel in, so it goes below.
        let area = Rect::new(0, 0, 12, 7);
        let mut buffer = Buffer::empty(area);
        SelectWidget::new(None)
            .title("Fruit")
            .open(true)
            .options(&FRUITS[..2])
            .render(area, &mut buffer);
        assert_border(&buffer, Rect::new(0, 0, 12, 3), BorderStyle::Single);
        assert_border(&buffer, Rect::new(0, 3, 12, 4), BorderStyle::Rounded);
    }

    /// Invalid recolors what an invalid Input's does, in every state but
    /// disabled: a control the user cannot change must not ask for a fix.
    #[test]
    fn invalid_recolors_the_trigger_unless_disabled() {
        let theme = Theme::default_dark();
        let style = SelectStyle::from_theme(&theme);
        let area = Rect::new(0, 0, 12, 3);
        let paint = |widget: SelectWidget<'_>| {
            let mut buffer = Buffer::empty(area);
            widget
                .themed(&theme)
                .title("Fruit")
                .invalid(true)
                .render(area, &mut buffer);
            // The corner, the title, and the value.
            [buffer[(0, 0)].fg, buffer[(1, 0)].fg, buffer[(2, 1)].fg]
        };
        let mango = || SelectWidget::new(Some("Mango"));
        let red = style.invalid_foreground;
        assert_eq!(paint(mango()), [red; 3]);
        assert_eq!(paint(mango().focused(true).hovered(true)), [red; 3]);
        let dimmed = style.disabled_foreground;
        assert_eq!(
            paint(mango().disabled(true)),
            [style.border, dimmed, dimmed]
        );
        assert_eq!(
            paint(SelectWidget::new(None).placeholder("Pick")),
            [red, red, style.placeholder_foreground]
        );
    }

    /// A long set of options is held once and shared, not rebuilt per frame.
    #[test]
    fn from_shared_keeps_the_apps_own_options() {
        let shared: Arc<[ListItem<Fruit>]> = items().into();
        let select = Select::<Fruit, State, Msg>::from_shared(Arc::clone(&shared));
        assert!(Arc::ptr_eq(&select.items, &shared));
    }
}
