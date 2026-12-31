use std::{fmt, sync::Arc};

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    text::{Span, Text},
    widgets::Widget,
};

use crate::Theme;
use crate::color::{
    FIELD_FOCUS_STEP, FIELD_HOVER_STEP, LINE_FLOOR, ROW_FOCUS_STEP, away_from, blendable,
    disabled_well, readable, step,
};
use crate::linear_nav::{self, Axis};
use crate::list_core::{
    self, KeyIntent, ListItem, ListItemState, PressedItem, RowIntent, RowViewport, WheelHold,
};
use crate::runtime::{
    Component, DeclareCtx, Event, EventCtx, EventResult, KeyEvent, MouseButton, MouseKind,
    PaintCtx, PointerShape, ScopeOptions, ScrollDirection,
};
use crate::selection_indicator;
use crate::text_width::display_width;
use crate::theme::resolve_style;

/// Every color a list can paint.
///
/// Two meanings of "focused" appear in these names:
///
/// - **The list itself has focus** — the whole widget is the active control.
///   That picks the list's own backdrop: `focused_background` instead of
///   `background`.
/// - **The list is hovered** — `hovered_background` replaces either backdrop,
///   so moving the pointer remains visible even when the list already has focus.
/// - **A row is the focused row** — the cursor is on it. That styles one row:
///   `focused_foreground` on `focused_row_background`.
/// - **The list is disabled** — `disabled_background` replaces all three
///   backdrops, whatever the focus and hover state.
///
/// Rows are then colored by two independent facts, whether the cursor is on the
/// row and whether the row is selected, giving four combinations. Disabled
/// overrides all of them. Note that a row only counts as focused while the
/// cursor is shown — the list has focus or is hovered — so a list that is
/// neither leaves the cursor row painted as an ordinary (or selected) row
/// rather than as a highlight.
///
/// [`from_theme`](Self::from_theme) derives all of this from a [`Theme`]; build
/// one by hand only for colors the theme cannot express, and pass it via
/// [`List::style`] or [`ListWidget::style`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListStyle {
    /// Text color of an ordinary row.
    pub foreground: Color,
    /// Backdrop of the list while it does not have focus. Disabled wins over
    /// all three backdrops: a disabled list uses
    /// [`disabled_background`](Self::disabled_background) throughout.
    pub background: Color,
    /// Backdrop of the list while it has focus.
    pub focused_background: Color,
    /// Backdrop of the list while it is hovered. Hover wins over focus.
    pub hovered_background: Color,
    /// Text color of a selected row the cursor is not on. Selection has no fill
    /// of its own; the row keeps the list's backdrop.
    pub selected_foreground: Color,
    /// Text color of the cursor row when it is not selected.
    pub focused_foreground: Color,
    /// Fill behind the cursor row when it is not selected.
    pub focused_row_background: Color,
    /// Text color of the cursor row when it is also selected.
    pub selected_focused_foreground: Color,
    /// Fill behind the cursor row when it is also selected.
    pub selected_focused_background: Color,
    /// The `●`/`■` marker on a selected row, in the default row rendering.
    pub selected_marker: Color,
    /// The `○`/`□` marker on an unselected row, in the default row rendering.
    pub unselected_marker: Color,
    /// Text color of a disabled row, and of its marker.
    pub disabled_foreground: Color,
    /// Fill behind a disabled row.
    pub disabled_background: Color,
}

impl ListStyle {
    /// A neutral style using plain ANSI colors, for painting without a
    /// [`Theme`]. Prefer [`from_theme`](Self::from_theme) when one is available.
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

    /// Derive every list color from `theme`.
    ///
    /// The focus and cursor-row fills are stepped from the theme's field color
    /// rather than being separate theme entries, so a custom theme only
    /// supplies the base colors and the list stays consistent with the rest of
    /// the UI. Which way they step comes from the theme's background: away
    /// from it, so a light theme's well deepens where a dark theme's
    /// brightens.
    ///
    /// The cursor row takes the theme's ordinary `foreground`, not its muted
    /// one: it is the fill furthest from the background, so muted text is where
    /// the list's contrast is thinnest, and the row the cursor is on is the row
    /// least in need of de-emphasis. `Select` derives its focused option the
    /// same way.
    ///
    /// Disabled sits halfway from the field to the surface, so it recedes from
    /// an enabled list and still shows as a region inside a dialog. See
    /// [`disabled_well`].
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

    const fn resolve_surface(&self, focused: bool, hovered: bool, disabled: bool) -> Color {
        if disabled {
            // The same backdrop the rows get, so a list shorter than its area
            // does not show a seam past its last item — and the same answer
            // `SelectStyle` gives for a disabled trigger.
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
        &self,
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
            // Selection has no fill: keep whichever backdrop the list has.
            (false, true) => (self.selected_foreground, background),
            (false, false) => (self.foreground, background),
        };
        Style::default().fg(foreground).bg(background)
    }
}

/// A list that only draws — an ordinary ratatui [`Widget`] with no focus,
/// events, or state.
///
/// **Usable in any ratatui app.** Nothing here depends on
/// [`Ratcn`](crate::runtime::Ratcn) or the component layer: render it directly
/// and keep driving selection and scrolling however you already do.
///
/// Rows are pre-rendered [`Text`]s, each free to span several lines, and
/// everything else is addressed by *item index*: which item the cursor is on,
/// which are selected, which are disabled.
/// Explicit colors in the supplied text are preserved; row styles provide the
/// colors for text that does not set its own.
/// That makes it easy to drive from any data you like, but it also means the
/// widget has no idea what a row means — reorder your data and the indices refer
/// to different things.
///
/// Use [`List`] instead when you want that handled: it keys focus and selection
/// by a value you choose, and adds keyboard and mouse handling. It paints
/// through this widget internally.
///
/// Scrolling is the caller's: hand over the rows that are on screen and say
/// where they start with [`first_item`](Self::first_item). The widget holds no
/// scroll position and never adjusts one, so the scroll policy stays with
/// whatever owns it — your app, or the [`List`] component — and you build
/// [`Text`]s for the rows you hand over.
///
/// # Sizing and row heights
///
/// There is no measurement method, because there is nothing to measure: the
/// widget is area-driven. It paints into the area it is given, top to bottom,
/// stopping when the area runs out. How much room a list deserves is a layout
/// question the caller answers with a ratatui `Constraint`, not something the
/// list can answer from its items.
///
/// Rows may be any height — each item is a [`Text`], so one item may be one
/// line and the next three, and the widget paints each at its own height.
/// Keeping them uniform is the caller's job whenever anything maps a screen row
/// back to an item, because the arithmetic that does so counts *items*, not
/// lines: with mixed heights, the row a click lands on names a different item.
/// The [`List`] component takes that job on — it normalizes every item to its
/// [`row_height`](List::row_height) with
/// [`fit_to_height`](crate::list_core::fit_to_height), padding short rows and
/// truncating tall ones — which is why clicking, paging, and wheel scrolling
/// are exact there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListWidget<'a> {
    items: &'a [Text<'static>],
    first_item: usize,
    focused_item: Option<usize>,
    selected_items: &'a [usize],
    disabled_items: &'a [bool],
    focused: bool,
    hovered: bool,
    disabled: bool,
    style: ListStyle,
    focus_symbol: &'a str,
}

impl<'a> ListWidget<'a> {
    /// The rows to paint, top to bottom, nothing focused or selected, using
    /// [`ListStyle::fallback`].
    ///
    /// These are the rows on screen, not a whole list to scroll through:
    /// a scrolled caller passes the window and names its position with
    /// [`first_item`](Self::first_item).
    #[must_use]
    pub const fn new(items: &'a [Text<'static>]) -> Self {
        Self {
            items,
            first_item: 0,
            focused_item: None,
            selected_items: &[],
            disabled_items: &[],
            focused: false,
            hovered: false,
            disabled: false,
            style: ListStyle::fallback(),
            focus_symbol: "",
        }
    }

    /// Take colors from `theme`.
    #[must_use]
    pub fn themed(mut self, theme: &Theme) -> Self {
        self.style = ListStyle::from_theme(theme);
        self
    }

    /// Use these exact colors, ignoring any theme.
    #[must_use]
    pub const fn style(mut self, style: ListStyle) -> Self {
        self.style = style;
        self
    }

    /// The index the first row given to [`new`](Self::new) has in the whole
    /// list. Defaults to 0.
    ///
    /// It is what lines the painted window up with the index-addressed state:
    /// [`focused_item`](Self::focused_item), [`selected_items`](Self::selected_items),
    /// and [`disabled_items`](Self::disabled_items) all count from the start of
    /// the list, not from the top of the window, so scrolling changes only this
    /// number and the rows. The widget never adjusts it — keep-visible and
    /// clamping policy belong to the caller (see
    /// [`linear_nav`](crate::linear_nav) for the arithmetic [`List`] uses).
    #[must_use]
    pub const fn first_item(mut self, first_item: usize) -> Self {
        self.first_item = first_item;
        self
    }

    /// Which row the cursor is on, by index.
    ///
    /// Only highlighted while the list is also [`focused`](Self::focused) — an
    /// unfocused list shows no cursor, so two lists side by side cannot both
    /// look active.
    #[must_use]
    pub const fn focused_item(mut self, focused_item: Option<usize>) -> Self {
        self.focused_item = focused_item;
        self
    }

    /// Indices of the selected rows, counting from the start of the list. Pass
    /// one index for single selection, or several for multi-selection; the
    /// widget does not care which you mean. Only rows it paints are consulted,
    /// so a windowed caller need only name the selected rows in its window.
    ///
    /// This is an index list, not a mask: selection is sparse — usually zero or
    /// one row, any number under multi-selection — so you name the selected
    /// rows rather than flag every row. Contrast
    /// [`disabled_items`](Self::disabled_items), which describes every row and is
    /// therefore a positional mask.
    #[must_use]
    pub const fn selected_items(mut self, selected_items: &'a [usize]) -> Self {
        self.selected_items = selected_items;
        self
    }

    /// A disabled flag per item, counting from the start of the list. Entries
    /// past the end of the slice read as enabled, so a short slice is fine.
    ///
    /// This is a positional mask, not an index list: disabledness is a property
    /// of every row, usually derived straight from the items, so one flag per
    /// item lines up without a lookup. It matches
    /// [`TabsWidget::disabled_items`](crate::TabsWidget::disabled_items), while
    /// sparse [`selected_items`](Self::selected_items) stays an index list.
    #[must_use]
    pub const fn disabled_items(mut self, disabled_items: &'a [bool]) -> Self {
        self.disabled_items = disabled_items;
        self
    }

    /// Paint as the focused control: the focus backdrop, the cursor row
    /// highlighted, and the focus symbol shown. This is "the cursor is shown"
    /// rather than keyboard focus alone — [`List`] passes focused *or*
    /// hovered, and lets [`hovered`](Self::hovered) pick the backdrop.
    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Paint the list's hovered backdrop. Hover wins when the list is also
    /// focused, while cursor-row visibility remains controlled by
    /// [`focused`](Self::focused).
    #[must_use]
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// Paint the whole list as disabled, overriding per-row styling.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// A marker drawn in front of the cursor row, such as `"> "`. Empty by
    /// default. Only shown while the list is focused and enabled.
    ///
    /// It occupies columns to the left of every row, so a wide symbol narrows
    /// the space available for labels.
    #[must_use]
    pub const fn focus_symbol(mut self, focus_symbol: &'a str) -> Self {
        self.focus_symbol = focus_symbol;
        self
    }
}

impl Widget for ListWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let area = area.intersection(buf.area);
        if area.width == 0 || area.height == 0 {
            return;
        }
        // The whole widget area first, so rows past the last item keep the
        // list backdrop.
        buf.set_style(
            area,
            Style::default()
                .fg(self.style.foreground)
                .bg(self
                    .style
                    .resolve_surface(self.focused, self.hovered, self.disabled)),
        );
        // The focus symbol occupies a column in front of every row, reserved
        // only while there is a cursor to point at — the same frames the
        // cursor row is highlighted.
        let cursor_shown = self.focused && !self.disabled && self.focused_item.is_some();
        let symbol_width = if cursor_shown {
            u16::try_from(display_width(self.focus_symbol)).unwrap_or(u16::MAX)
        } else {
            0
        };
        let text_x = area.x.saturating_add(symbol_width).min(area.right());
        let text_width = area.width.saturating_sub(symbol_width);

        let mut y = area.y;
        for (row, item) in self.items.iter().enumerate() {
            if y >= area.bottom() {
                break;
            }
            let index = self.first_item.saturating_add(row);
            let height = u16::try_from(item.lines.len().max(1))
                .unwrap_or(u16::MAX)
                .min(area.bottom() - y);
            let row_area = Rect::new(area.x, y, area.width, height);
            // The row's colors fill its full width; the item's own spans then
            // patch over them, so explicit colors in the text are preserved
            // and everything else inherits the row style.
            buf.set_style(row_area, self.row_style(index));
            if cursor_shown && self.focused_item == Some(index) {
                Span::raw(self.focus_symbol).render(row_area, buf);
            }
            item.render(Rect::new(text_x, y, text_width, height), buf);
            y = y.saturating_add(height);
        }
    }
}

impl ListWidget<'_> {
    fn row_style(&self, index: usize) -> Style {
        self.style.resolve_row(
            self.focused && self.focused_item == Some(index),
            self.selected_items.contains(&index),
            self.disabled || self.disabled_items.get(index).copied().unwrap_or(false),
            self.style
                .resolve_surface(self.focused, self.hovered, self.disabled),
        )
    }
}

type ReadFn<S, T> = Box<dyn Fn(&S) -> Option<T>>;
type MultiSelectionFn<S, T> = Box<dyn Fn(&S, &T) -> bool>;
type OnChangeFn<T, M> = Box<dyn Fn(T) -> M>;
type OnFocusChangeFn<T, M> = Box<dyn Fn(T, usize) -> M>;
type ScrollFn<S> = Box<dyn Fn(&S) -> usize>;
type FocusBinding<S, T, M> = (ReadFn<S, T>, OnFocusChangeFn<T, M>);
type SelectionBinding<S, T, M> = (ReadFn<S, T>, OnChangeFn<T, M>);
type MultiSelectionBinding<S, T, M> = (MultiSelectionFn<S, T>, OnChangeFn<T, M>);
type ScrollBinding<S, M> = (ScrollFn<S>, Box<dyn Fn(usize) -> M>);
type PaintItemFn<S, T> = Box<dyn for<'a> Fn(&S, ListItemState<'a, T>) -> Text<'static>>;
type StyleFn = Box<dyn Fn(&Theme) -> ListStyle>;

/// A scrollable list of items, declared with
/// [`component`](crate::runtime::DeclareCtx::component).
///
/// # Cursor and selection are different things
///
/// The **cursor** (called *item focus* here) is where the user is looking. Arrow
/// keys, Home, End, and Page keys move it, and moving it is not a choice —
/// nothing is committed. **Selection** is the choice: Enter, Space, or a left
/// click commits the row under the cursor.
///
/// Keeping them apart is what lets a user browse a list without changing
/// anything, which is why they are two separate bindings rather than one
/// "current item".
///
/// # Bindings
///
/// Each binding is a pair — a reader for the current value and a constructor for
/// the message that changes it — passed in one call so a reader and writer
/// pointing at different fields cannot drift apart. Everything is keyed by your
/// item value, never by row index, so filtering or reordering the list keeps the
/// same item current.
///
/// Item values must be unique within each declaration, or focus, selection, and
/// pointer actions are ambiguous. A debug build panics on duplicates during
/// declaration.
///
/// - [`item_focus`](Self::item_focus) — the cursor. Without it the list is
///   paint- and pointer-only, is not a keyboard focus stop, and ignores keys.
/// - [`selection`](Self::selection) — single selection.
/// - [`multi_selection`](Self::multi_selection) — checkbox-style selection.
///   Mutually exclusive with `selection`.
/// - [`scroll`](Self::scroll) — the scroll offset, if the app wants to own it.
///
/// Disabled items are dimmed and skipped by both keyboard and mouse.
///
/// ```
/// use ratcn::{List, ListItem};
///
/// # #[derive(Clone, Copy, PartialEq)]
/// # struct TaskId(u64);
/// # struct AppState { focused_task: Option<TaskId>, selected_task: Option<TaskId> }
/// # enum Msg { TaskFocused(TaskId, usize), TaskSelected(TaskId) }
/// let _list = List::new([
///     ListItem::new(TaskId(7), "Write spec"),
///     ListItem::new(TaskId(3), "Ship it").disabled(true),
/// ])
/// .item_focus(|s: &AppState| s.focused_task, Msg::TaskFocused)
/// .selection(|s: &AppState| s.selected_task, Msg::TaskSelected);
/// ```
pub struct List<T, S, M> {
    items: Arc<[ListItem<T>]>,
    focused_item: Option<FocusBinding<S, T, M>>,
    selected: Option<SelectionBinding<S, T, M>>,
    selected_many: Option<MultiSelectionBinding<S, T, M>>,
    scroll: Option<ScrollBinding<S, M>>,
    disabled: bool,
    paint_item: Option<PaintItemFn<S, T>>,
    style: Option<StyleFn>,
    focus_symbol: String,
    /// The markers selection rows show, overriding the radio/checkbox defaults.
    selected_marker: Option<String>,
    unselected_marker: Option<String>,
    /// Row height plus the painted offset — render-derived runtime state kept
    /// so hit-testing and wheel arithmetic work against what is on screen,
    /// never a second copy of app-owned scroll.
    viewport: RowViewport,
}

impl<T: fmt::Debug, S, M> fmt::Debug for List<T, S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("List")
            .field("items", &self.items)
            .field("item_focus", &self.focused_item.is_some())
            .field("selection", &self.selected.is_some())
            .field("multi_selection", &self.selected_many.is_some())
            .field("style", &self.style.is_some())
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl<T, S, M> List<T, S, M> {
    /// A list of `items`, with no bindings yet.
    ///
    /// Accepts anything that converts into a [`ListItem`], so `["one", "two"]`
    /// works for a quick list of strings and
    /// `[ListItem::new(id, label), ...]` for anything keyed by a real value.
    #[must_use]
    pub fn new(items: impl IntoIterator<Item = impl Into<ListItem<T>>>) -> Self {
        Self::from_shared(items.into_iter().map(Into::into).collect())
    }

    /// A list over items the app already holds, with no bindings yet.
    ///
    /// A list is declared again every frame, and [`new`](Self::new) builds its
    /// items again every time. Keep a long list in app state as an
    /// `Arc<[ListItem<T>]>` and hand a clone of the pointer here instead:
    /// constructing the list then neither copies nor allocates the items.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use ratcn::{List, ListItem};
    ///
    /// # struct AppState { tasks: Arc<[ListItem<u64>]> }
    /// # let state = AppState { tasks: Arc::from([ListItem::new(7, "Write spec")]) };
    /// let _list: List<u64, AppState, ()> = List::from_shared(Arc::clone(&state.tasks));
    /// ```
    #[must_use]
    pub fn from_shared(items: Arc<[ListItem<T>]>) -> Self {
        Self {
            items,
            focused_item: None,
            selected: None,
            selected_many: None,
            scroll: None,
            disabled: false,
            paint_item: None,
            style: None,
            focus_symbol: String::new(),
            selected_marker: None,
            unselected_marker: None,
            viewport: RowViewport::new(1),
        }
    }

    /// Bind the cursor: where to read it from, and what message moves it.
    ///
    /// `read` returns the value of the item the cursor is on, or `None` when it
    /// is nowhere yet — in which case the first arrow key moves it onto the
    /// first enabled item. `on_change` is called with the value moved to and the
    /// resulting top-item scroll offset. Store both in one update when
    /// [`scroll`](Self::scroll) is bound; an unbound list can ignore the offset.
    ///
    /// Moving the cursor commits nothing; see [`selection`](Self::selection).
    /// Without this binding the list remains available for painting, bound
    /// scrolling, and pointer selection, but is not focusable and does not
    /// consume keyboard navigation or Enter.
    #[must_use]
    pub fn item_focus(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_change: impl Fn(T, usize) -> M + 'static,
    ) -> Self {
        self.focused_item = Some((Box::new(read), Box::new(on_change)));
        self
    }

    /// Bind single selection: at most one item chosen at a time.
    ///
    /// `read` returns the selected value, or `None` for nothing selected.
    /// `on_select` is called with the item the user committed — Enter or Space
    /// on the cursor row, or a left click on a row.
    ///
    /// A pointer click can commit a row without a preceding pointer-move event.
    /// When [`item_focus`](Self::item_focus) is also bound, the update handling
    /// this message should store the committed value as both selection and item
    /// focus so later keyboard input continues from the clicked row.
    ///
    /// Selecting is an action, not a movement, which is why this is `on_select`
    /// and not `on_selection_change`.
    ///
    /// # Panics
    ///
    /// Rendering panics if this is combined with
    /// [`multi_selection`](Self::multi_selection): a list is one mode or the
    /// other, and Enter commits through whichever one is bound.
    #[must_use]
    pub fn selection(
        mut self,
        read: impl Fn(&S) -> Option<T> + 'static,
        on_select: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.selected = Some((Box::new(read), Box::new(on_select)));
        self
    }

    /// Bind multi-selection: any number of items chosen, checkbox style.
    ///
    /// `read` is a predicate asked "is this one selected?" for each row the list
    /// draws, rather than a function returning a collection. That way your app
    /// can store the selection however it likes — a `HashSet`, a flag on each
    /// record, a computed rule — without converting it every frame, and a list
    /// scrolled to fifteen of a thousand rows asks fifteen times. `on_toggle`
    /// is called with the item the user flipped; your update function decides
    /// whether that means adding or removing.
    ///
    /// When [`item_focus`](Self::item_focus) is also bound, the update handling
    /// a pointer toggle should store this value as item focus as well. A click
    /// need not be preceded by a pointer-move event.
    ///
    /// Switches the default row markers from `●`/`○` to `■`/`□`.
    ///
    /// # Panics
    ///
    /// Rendering panics if this is combined with
    /// [`selection`](Self::selection).
    #[must_use]
    pub fn multi_selection(
        mut self,
        read: impl Fn(&S, &T) -> bool + 'static,
        on_toggle: impl Fn(T) -> M + 'static,
    ) -> Self {
        self.selected_many = Some((Box::new(read), Box::new(on_toggle)));
        self
    }

    /// Bind the requested scroll offset — the index of the topmost visible item.
    ///
    /// Before paint, the list adjusts the requested value to keep the focused
    /// item visible. Focus movement computes the resulting offset from the
    /// view on screen, counting wheel notches not yet painted, and passes it
    /// to the [`item_focus`](Self::item_focus) message constructor, so its
    /// update can persist cursor and scroll atomically. Hit-testing uses the
    /// painted offset; the wheel and key moves build on it plus any notches
    /// not yet painted.
    ///
    /// The wheel is the exception to keeping the cursor visible: it scrolls
    /// the view and leaves the cursor where it is, so the cursor may scroll
    /// out of sight — the behavior a scrollable list has everywhere else. It
    /// emits the offset one notch away from the view, counting notches not yet
    /// painted, so it builds on offsets it emitted even if the app has not
    /// applied them. It consumes the event without emitting when the app
    /// already holds that value. When the view cannot move that way, at an end
    /// or with nothing to scroll, the wheel bubbles to an enclosing scroll
    /// container. Paint
    /// resumes scrolling the cursor into view as soon as anything moves — the
    /// cursor, or the items under it; see
    /// [`WheelHold`](crate::list_core::WheelHold) for exactly when the wheeled
    /// view stops being honored. Render-driven adjustment itself cannot emit a
    /// message.
    ///
    /// Only needed when something outside the list has to know or change where
    /// it is scrolled to, such as a scrollbar drawn alongside it. Left unbound,
    /// the list owns the offset itself — keyboard movement and the wheel both
    /// still scroll it, exactly as they do when bound; there is simply no
    /// message and no app-held value.
    #[must_use]
    pub fn scroll(
        mut self,
        read: impl Fn(&S) -> usize + 'static,
        on_change: impl Fn(usize) -> M + 'static,
    ) -> Self {
        self.scroll = Some((Box::new(read), Box::new(on_change)));
        self
    }

    /// Draw each row yourself instead of using the default marker-and-label
    /// line.
    ///
    /// The closure gets app state and a [`ListItemState`] describing the row,
    /// and returns what to paint. Use it for columns, secondary text, per-row
    /// icons — anything the default cannot express. The resolved [`ListStyle`]
    /// is painted beneath the returned text, so unstyled text inherits row-state
    /// colors while explicit `Text`, `Line`, and `Span` colors are preserved.
    ///
    /// Return a [`Line`](ratatui::text::Line) for the usual one-line row, or a
    /// [`Text`] for a taller one — a name above a subtitle, say. A multi-line
    /// row also needs [`row_height`](Self::row_height) set to match, since every
    /// item must be the same height for clicks to land on the right one.
    #[must_use]
    pub fn paint_item<R: Into<Text<'static>>>(
        mut self,
        f: impl for<'a> Fn(&S, ListItemState<'a, T>) -> R + 'static,
    ) -> Self {
        self.paint_item = Some(Box::new(move |state, row| f(state, row).into()));
        self
    }

    /// How many terminal rows each item occupies. Defaults to 1.
    ///
    /// Raise it when [`paint_item`](Self::paint_item) returns more than one
    /// line — a name above a subtitle, say. Every item gets the same height,
    /// which is what keeps clicking, paging, and scrolling exact: a returned
    /// [`Text`] is padded with blank lines or truncated to fit, so the row the
    /// user clicks is always the item the runtime thinks it is.
    ///
    /// A height of 0 is treated as 1.
    #[must_use]
    pub const fn row_height(mut self, rows: u16) -> Self {
        self.viewport = RowViewport::new(rows);
        self
    }

    /// A marker drawn in front of the cursor row, such as `"> "`. Empty by
    /// default, and only shown while the list has keyboard focus or hover.
    #[must_use]
    pub fn focus_symbol(mut self, symbol: impl Into<String>) -> Self {
        self.focus_symbol = symbol.into();
        self
    }

    /// The marker shown on a selected row, instead of the shape selection
    /// picks: `●` for a pick-one list, `■` for a multi-select.
    ///
    /// Any string works, including multi-character pairs like `[x]`; the row
    /// indents the label by the marker's width plus one space. Pair it with
    /// [`unselected_marker`](Self::unselected_marker) so both states read as
    /// one style of control — `[x]`/`[ ]` turns a multi-select into an ASCII
    /// checklist.
    #[must_use]
    pub fn selected_marker(mut self, marker: impl Into<String>) -> Self {
        self.selected_marker = Some(marker.into());
        self
    }

    /// The marker shown on an unselected row, instead of `○` or `□`.
    #[must_use]
    pub fn unselected_marker(mut self, marker: impl Into<String>) -> Self {
        self.unselected_marker = Some(marker.into());
        self
    }

    /// Replace the theme-derived [`ListStyle`].
    ///
    /// The closure receives the active theme each render, so a style built from
    /// its argument follows theme switches. Ignore the argument (`|_| STYLE`)
    /// for colors that should stay fixed.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> ListStyle + 'static) -> Self {
        self.style = Some(Box::new(style));
        self
    }

    /// Dim the whole list and stop it responding.
    ///
    /// A disabled list is not focusable, so Tab skips it — as does a list that
    /// is empty or has every row disabled, since there would be nothing for the
    /// cursor to land on. Disable individual rows with [`ListItem::disabled`].
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl<T: Clone + PartialEq + 'static, S, M> List<T, S, M> {
    fn disabled_at(&self, index: usize) -> bool {
        list_core::disabled_at(&self.items, index)
    }

    fn focused_index(&self, state: &S) -> Option<usize> {
        let (read, _) = self.focused_item.as_ref()?;
        list_core::index_of(&self.items, &read(state)?)
    }

    fn selected_index(&self, state: &S) -> Option<usize> {
        let (read, _) = self.selected.as_ref()?;
        list_core::index_of(&self.items, &read(state)?)
    }

    fn move_focus(&mut self, index: usize, state: &S, area: Rect) -> EventResult<M> {
        let Some((_, on_change)) = &self.focused_item else {
            return EventResult::Ignored;
        };
        let requested = self.scroll.as_ref().map(|(read, _)| read(state));
        let offset = self
            .viewport
            .scroll_to_cursor(area, self.items.len(), requested, Some(index));
        EventResult::Emit(on_change(self.items[index].value().clone(), offset))
    }

    fn select(&self, index: usize) -> EventResult<M> {
        if let Some((_, on_select)) = &self.selected {
            return EventResult::Emit(on_select(self.items[index].value().clone()));
        }
        if let Some((_, on_toggle)) = &self.selected_many {
            return EventResult::Emit(on_toggle(self.items[index].value().clone()));
        }
        EventResult::Ignored
    }

    fn scroll_view(
        &mut self,
        direction: ScrollDirection,
        state: &S,
        area: Rect,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        // The wheel moves the view, never the cursor, and holds it there on
        // the list's identity — which outlives this instance, and is what
        // lets an unbound list scroll at all.
        let cursor = self.focused_index(state);
        let Some(next) = self
            .viewport
            .wheel(direction, &self.items, cursor, area, ctx)
        else {
            return EventResult::Ignored;
        };
        let Some((read, on_change)) = &self.scroll else {
            return EventResult::Consumed;
        };
        let current = read(state);
        if current == next {
            EventResult::Consumed
        } else {
            EventResult::Emit(on_change(next))
        }
    }

    fn handle_key(&mut self, key: KeyEvent, state: &S, area: Rect) -> EventResult<M> {
        if self.focused_item.is_none() {
            return EventResult::Ignored;
        }
        let cursor = self.focused_index(state);
        let page = self.viewport.visible_items(area);
        // Anything the shared key map does not claim — including every letter
        // but `j` and `k` — bubbles, so the app keeps its hotkeys.
        match list_core::key_intent(key, Axis::Vertical, &self.items, cursor, page) {
            Some(KeyIntent::Move(target)) => self.move_focus(target, state, area),
            Some(KeyIntent::Stay) => EventResult::Consumed,
            Some(KeyIntent::Commit(index)) => self.select(index),
            None => EventResult::Ignored,
        }
    }
}

impl<T: Clone + PartialEq + 'static, S, M> Component<S, M> for List<T, S, M> {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        // Quadratic in the item count and re-derived on every frame's fresh
        // instance, so a release build takes the items on trust.
        if cfg!(debug_assertions) {
            list_core::assert_unique_values(self.items.iter().map(ListItem::value), "List");
        }
        assert!(
            !(self.selected.is_some() && self.selected_many.is_some()),
            "List::selection(...) and List::multi_selection(...) cannot be used together; choose one selection mode"
        );
        let area = ctx.area();
        let state = ctx.state();
        let focused_item = self.focused_index(state);
        let requested = self.scroll.as_ref().map(|(read, _)| read(state));
        // The wheel holds the view against the list as it stood. While nothing
        // has moved under it, the held offset is painted as it is — the wheel
        // may leave the cursor off-screen. Once the cursor moves, or the items
        // do, it is scrolled back into view. A bound scroll offset always wins
        // over the hold: the app owns it.
        WheelHold::settle_in(
            ctx,
            &self.items,
            focused_item,
            requested,
            &mut self.viewport,
            area,
        );
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let area = ctx.area();
        let state = ctx.state();
        let focused_item = self.focused_index(state);
        let selected_row = self.selected_index(state);
        let disabled_items: Vec<bool> = self.items.iter().map(ListItem::is_disabled).collect();
        let style = resolve_style(self.style.as_deref(), ctx.theme, ListStyle::from_theme);
        // One cursor, shown while the list is either focused or under the
        // pointer; where it sits was decided during declaration.
        let cursor_visible = ctx.focused() || ctx.hovered();
        let selection_mode = if self.selected_many.is_some() {
            Some(true)
        } else if self.selected.is_some() {
            Some(false)
        } else {
            None
        };
        // The pair selection rows show: the shape selection picks, with any
        // marker overrides the app supplied taking each half. No selection, no
        // markers.
        let glyphs = selection_mode.map(|multiple| {
            let defaults = if multiple {
                selection_indicator::MarkerGlyphs::checkbox()
            } else {
                selection_indicator::MarkerGlyphs::radio()
            };
            selection_indicator::MarkerGlyphs {
                selected: self.selected_marker.as_deref().unwrap_or(defaults.selected),
                unselected: self
                    .unselected_marker
                    .as_deref()
                    .unwrap_or(defaults.unselected),
            }
        });
        let rows_per_item = self.viewport.rows_per_item();
        // Only the rows on screen are built, however long the list is. The
        // count rounds up because the area's trailing rows still paint the item
        // that starts in them, clipped; every index below counts from the start
        // of the list, so a custom `paint_item` and retained hit-testing see
        // the same positions whatever the view is scrolled to.
        let first_item = self.viewport.painted_offset().min(self.items.len());
        let last_item = first_item
            .saturating_add(usize::from(area.height.div_ceil(rows_per_item)))
            .min(self.items.len());
        let mut selected_items: Vec<usize> = Vec::new();
        let items = list_core::windowed_rows(
            &self.items,
            first_item..last_item,
            rows_per_item,
            cursor_visible.then_some(focused_item).flatten(),
            self.disabled,
            // Asked per painted row rather than looked up in a list of every
            // selected index, which would make painting quadratic.
            |index, value| match &self.selected_many {
                Some((selected_many, _)) => selected_many(state, value),
                None => selected_row == Some(index),
            },
            |row| {
                if row.selected {
                    selected_items.push(row.index);
                }
                match &self.paint_item {
                    Some(paint_item) => paint_item(state, row),
                    None => default_item_line(&row, glyphs, &style),
                }
            },
        );
        ctx.widget(
            ListWidget::new(&items)
                .first_item(first_item)
                .focused_item(focused_item)
                .selected_items(&selected_items)
                .disabled_items(&disabled_items)
                .style(style)
                .focused(cursor_visible)
                .hovered(ctx.hovered())
                .disabled(self.disabled)
                .focus_symbol(&self.focus_symbol),
            area,
        );
        // A hand over an enabled row a click would select.
        let row = ctx.hover_position().and_then(|position| {
            self.viewport
                .row_at(area, self.items.len(), position.x, position.y)
        });
        let selects = self.selected.is_some() || self.selected_many.is_some();
        if !self.disabled && selects && row.is_some_and(|index| !self.disabled_at(index)) {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
    }

    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        if self.disabled || self.items.is_empty() {
            return EventResult::Ignored;
        }
        let area = ctx.area();
        match event {
            Event::Mouse(mouse) => match mouse.kind {
                // The wheel addresses the view rather than a row, so it is
                // answered before the row decision is asked for.
                MouseKind::Scroll(direction) => self.scroll_view(direction, state, area, ctx),
                // `row_at` already rejects anything outside the list, so no
                // paint-state gate is needed here; whether the cursor is *shown*
                // stays a paint decision.
                kind => {
                    let row = self
                        .viewport
                        .row_at(area, self.items.len(), mouse.column, mouse.row);
                    // A click acts only on the item its press landed on, even
                    // if a redraw has since moved another one under it.
                    let value = row.map(|row| self.items[row].value());
                    if kind == MouseKind::Down(MouseButton::Left) {
                        let enabled = row.is_some_and(|row| !self.disabled_at(row));
                        PressedItem::press(ctx, value.filter(|_| enabled).cloned());
                    }
                    let pressed_here = kind != MouseKind::Click(MouseButton::Left)
                        || PressedItem::releases_on(ctx, value);
                    match list_core::row_intent(
                        kind,
                        &self.items,
                        row,
                        self.focused_index(state),
                        self.selected.is_some() || self.selected_many.is_some(),
                    ) {
                        RowIntent::Focus(_) | RowIntent::Commit(_) if !pressed_here => {
                            EventResult::Consumed
                        }
                        RowIntent::BlockPress | RowIntent::Stay => EventResult::Consumed,
                        RowIntent::Focus(index) => self.move_focus(index, state, area),
                        RowIntent::Commit(index) => self.select(index),
                        RowIntent::Bubble => EventResult::Ignored,
                    }
                }
            },
            Event::Key(key) => self.handle_key(*key, state, area),
            _ => EventResult::Ignored,
        }
    }

    fn scope_options(&self, _state: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(
            self.focused_item.is_some()
                && !self.disabled
                && linear_nav::has_enabled(self.items.len(), |i| self.disabled_at(i)),
        )
    }
}

fn default_item_line<T>(
    row: &ListItemState<'_, T>,
    glyphs: Option<selection_indicator::MarkerGlyphs<'_>>,
    style: &ListStyle,
) -> Text<'static> {
    let Some(glyphs) = glyphs else {
        return Text::from(row.label.to_string());
    };
    let mut markers = selection_indicator::MarkerColors {
        disabled: style.disabled_foreground,
        selected: style.selected_marker,
        unselected: style.unselected_marker,
    };
    if row.focused {
        markers = markers.on_cursor_row(if row.selected {
            style.selected_focused_foreground
        } else {
            style.focused_foreground
        });
    }
    Text::from(selection_indicator::marker_line(
        row.label,
        row.selected,
        row.disabled,
        markers,
        glyphs,
    ))
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use ratatui::{style::Modifier, text::Line};

    use super::*;
    use crate::runtime::{ChildId, KeyCode, Ratcn};
    use crate::test_support::{Driver, key, key_with, mouse};

    // An unthemed widget keeps the terminal's own background under a selected
    // row, so its text must use the terminal's foreground too: a fixed black
    // vanishes on a dark terminal.
    #[test]
    fn fallback_selected_row_reads_on_any_terminal_background() {
        let style = ListStyle::fallback();
        let row = style.resolve_row(false, true, false, style.background);
        assert_eq!(row.fg, Some(Color::Reset));
        assert_eq!(row.bg, Some(Color::Reset));
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Task {
        A,
        B,
        C,
        D,
        E,
        F,
        G,
    }

    #[derive(Debug, PartialEq)]
    enum Msg {
        Focused(Task, usize),
        Selected(Task),
        Toggled(Task),
        Scrolled(usize),
        ComponentFocus(crate::runtime::FocusState),
        Pressed,
    }

    #[derive(Default)]
    struct State {
        focused: Option<Task>,
        selected: Option<Task>,
        toggled: Vec<Task>,
        scroll: usize,
        component_focus: crate::runtime::FocusState,
    }

    /// One frame: the whole terminal filled with a list of `items`.
    fn render_list(
        driver: &mut Driver<State, Msg>,
        state: &State,
        items: impl IntoIterator<Item = ListItem<Task>>,
    ) {
        let items: Vec<_> = items.into_iter().collect();
        let area = driver.area();
        driver.render(state, |ctx| {
            ctx.component(
                ChildId::Static("list"),
                List::new(items.clone())
                    .item_focus(|state: &State| state.focused, Msg::Focused)
                    .selection(|state: &State| state.selected, Msg::Selected)
                    .scroll(|state: &State| state.scroll, Msg::Scrolled)
                    .focus_symbol(">"),
                area,
            );
        });
    }

    fn item(value: Task, label: &str) -> ListItem<Task> {
        ListItem::new(value, label)
    }

    #[test]
    fn wheel_accumulates_without_retargeting_clicks_before_redraw() {
        let mut driver = Driver::<(), usize>::new(12, 2);
        let area = driver.area();
        let render = |driver: &mut Driver<(), usize>| {
            driver.render(&(), |ctx| {
                ctx.component(
                    "list",
                    List::new((0..10).map(|i| ListItem::new(i, format!("row {i}"))))
                        .selection(|(): &()| None, |i| i),
                    area,
                );
            });
        };
        render(&mut driver);
        for _ in 0..2 {
            driver.event(mouse(MouseKind::Scroll(ScrollDirection::Down), 1, 0), &());
        }
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 1, 0), &()),
            EventResult::Emit(0),
            "clicks address what is still painted"
        );
        render(&mut driver);
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 1, 0), &()),
            EventResult::Emit(6),
            "both wheel notches are published together on redraw"
        );
    }

    #[test]
    fn wheeling_the_cursor_offscreen_preserves_the_focus_symbol_gutter() {
        let mut driver = Driver::<(), ()>::new(12, 2);
        let area = driver.area();
        let render = |driver: &mut Driver<(), ()>| {
            driver.render(&(), |ctx| {
                ctx.component(
                    "list",
                    List::new((0..10).map(|i| ListItem::new(i, format!("item{i}"))))
                        .item_focus(|()| Some(0), |_, _| ())
                        .focus_symbol("> "),
                    area,
                );
            });
        };
        render(&mut driver);
        driver.event(mouse(MouseKind::Scroll(ScrollDirection::Down), 1, 0), &());
        render(&mut driver);
        assert!(
            driver.row(0).starts_with("  item3"),
            "scrolling must not shift text into the reserved cursor gutter: {}",
            driver.row(0)
        );
    }

    /// The rows one item of a two-row-per-item list occupies, so a click's
    /// screen row and its item index differ.
    const TALL_ROW_HEIGHT: u16 = 2;

    /// One frame: a two-row-per-item list filling the terminal.
    fn render_tall_list(driver: &mut Driver<State, Msg>, state: &State, items: &[ListItem<Task>]) {
        let items = items.to_vec();
        let area = driver.area();
        driver.render(state, |ctx| {
            ctx.component(
                ChildId::Static("list"),
                List::new(items.clone())
                    .item_focus(|state: &State| state.focused, Msg::Focused)
                    .selection(|state: &State| state.selected, Msg::Selected)
                    .row_height(TALL_ROW_HEIGHT)
                    .paint_item(|_state: &State, row| {
                        Text::from(vec![
                            Line::from(row.label.to_string()),
                            Line::from("  subtitle"),
                        ])
                    }),
                area,
            );
        });
    }

    // A two-line row means screen row 1 still belongs to item 0. Dividing by the
    // row height is what keeps a click on a subtitle from selecting its
    // neighbour.
    #[test]
    fn clicking_a_second_line_selects_the_item_that_owns_it() {
        let state = State::default();
        let items = vec![item(Task::A, "Alpha"), item(Task::B, "Bravo")];
        let mut driver = Driver::new(20, 6);
        render_tall_list(&mut driver, &state, &items);

        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 2, 1), &state),
            EventResult::Emit(Msg::Selected(Task::A)),
            "the subtitle line belongs to the first item"
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 2, 2), &state),
            EventResult::Emit(Msg::Selected(Task::B)),
            "the second item starts two rows down"
        );
    }

    #[test]
    fn trailing_partial_row_does_not_target_an_invisible_item() {
        let state = State::default();
        let items = vec![
            item(Task::A, "Alpha"),
            item(Task::B, "Bravo"),
            item(Task::C, "Charlie"),
        ];
        let mut driver = Driver::new(20, 5);
        render_tall_list(&mut driver, &state, &items);

        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 2, 4), &state),
            EventResult::Ignored,
            "a trailing row that cannot fit a complete item is not interactive"
        );
    }

    // Paging counts items that fit, not screen rows: a 6-row area holds three
    // two-row items, so PageDown from the first lands on the third.
    #[test]
    fn paging_counts_items_that_fit_not_screen_rows() {
        let state = State {
            focused: Some(Task::A),
            ..State::default()
        };
        let items = vec![
            item(Task::A, "Alpha"),
            item(Task::B, "Bravo"),
            item(Task::C, "Charlie"),
            item(Task::D, "Delta"),
            item(Task::E, "Echo"),
        ];
        let mut driver = Driver::new(20, 6);
        render_tall_list(&mut driver, &state, &items);

        assert_eq!(
            driver.event(key(KeyCode::PageDown), &state),
            EventResult::Emit(Msg::Focused(Task::D, 1)),
            "three items fit, so a page is three items"
        );
    }

    /// A Ctrl-held character key.
    fn ctrl_key(ch: char) -> Event {
        key_with(
            KeyCode::Char(ch),
            crate::runtime::Modifiers {
                ctrl: true,
                ..crate::runtime::Modifiers::NONE
            },
        )
    }

    // A selected row carries the fill the whole list wears — resting,
    // focused, or hovered — and shows the selection in its foreground.
    #[test]
    fn a_selected_row_keeps_the_rest_focus_or_hover_backdrop() {
        let items = [Text::from("selected"), Text::from("other")];
        let mut style = ListStyle::fallback();
        style.background = Color::Blue;
        style.focused_background = Color::Green;
        style.hovered_background = Color::Magenta;
        style.selected_foreground = Color::Yellow;
        let area = Rect::new(0, 0, 10, 2);

        for (focused, hovered, backdrop) in [
            (false, false, Color::Blue),
            (true, false, Color::Green),
            (false, true, Color::Magenta),
            (true, true, Color::Magenta),
        ] {
            let mut buffer = Buffer::empty(area);
            Widget::render(
                ListWidget::new(&items)
                    .selected_items(&[0])
                    // Row 1 is the cursor, so row 0 is selected but not focused.
                    .focused_item(Some(1))
                    .focused(focused)
                    .hovered(hovered)
                    .style(style),
                area,
                &mut buffer,
            );

            let selected = buffer.cell((0, 0)).expect("selected cell");
            assert_eq!(
                selected.bg, backdrop,
                "selected row should match the list backdrop (focused: {focused}, hovered: {hovered})"
            );
            assert_eq!(selected.fg, Color::Yellow, "selection shows in the label");
        }
    }

    #[test]
    fn list_widget_preserves_explicit_text_colors_and_modifiers() {
        let items = [
            Text::from(Span::styled(
                "selected",
                Style::default()
                    .fg(Color::Magenta)
                    .bg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            )),
            Text::from(Span::styled(
                "disabled",
                Style::default()
                    .fg(Color::Cyan)
                    .bg(Color::White)
                    .add_modifier(Modifier::ITALIC),
            )),
        ];
        let mut style = ListStyle::fallback();
        style.selected_foreground = Color::Yellow;
        style.background = Color::Blue;
        style.disabled_foreground = Color::DarkGray;
        style.disabled_background = Color::Red;
        let area = Rect::new(0, 0, 10, 2);
        let mut buffer = Buffer::empty(area);

        Widget::render(
            ListWidget::new(&items)
                .selected_items(&[0])
                .disabled_items(&[false, true])
                .style(style),
            area,
            &mut buffer,
        );

        let selected = buffer.cell((0, 0)).expect("selected custom span");
        assert_eq!(selected.fg, Color::Magenta);
        assert_eq!(selected.bg, Color::Green);
        assert!(selected.modifier.contains(Modifier::BOLD));
        let disabled = buffer.cell((0, 1)).expect("disabled custom span");
        assert_eq!(disabled.fg, Color::Cyan);
        assert_eq!(disabled.bg, Color::White);
        assert!(disabled.modifier.contains(Modifier::ITALIC));
    }

    #[test]
    fn default_markers_preserve_selected_and_unselected_colors() {
        let state = State {
            selected: Some(Task::A),
            ..State::default()
        };
        let mut style = ListStyle::fallback();
        style.selected_marker = Color::Yellow;
        style.unselected_marker = Color::Magenta;
        style.selected_foreground = Color::Red;
        style.foreground = Color::Cyan;
        let mut driver = Driver::new(10, 2);

        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                "list",
                List::new([item(Task::A, "Alpha"), item(Task::B, "Bravo")])
                    .selection(|state: &State| state.selected, Msg::Selected)
                    .style(move |_| style),
                area,
            );
        });

        let buffer = driver.buffer();
        assert_eq!(
            buffer.cell((1, 0)).expect("selected marker").fg,
            Color::Yellow
        );
        assert_eq!(
            buffer.cell((1, 1)).expect("unselected marker").fg,
            Color::Magenta
        );
    }

    #[test]
    fn interactive_custom_row_colors_preserve_explicit_span_colors() {
        let state = State {
            selected: Some(Task::A),
            ..State::default()
        };
        let mut style = ListStyle::fallback();
        style.selected_foreground = Color::Yellow;
        style.background = Color::Blue;
        style.disabled_foreground = Color::DarkGray;
        style.disabled_background = Color::Red;
        let mut driver = Driver::new(10, 2);

        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                "list",
                List::new([
                    item(Task::A, "selected"),
                    item(Task::B, "disabled").disabled(true),
                ])
                .selection(|state: &State| state.selected, Msg::Selected)
                .paint_item(|_: &State, row| {
                    let modifier = if row.selected {
                        Modifier::BOLD
                    } else {
                        Modifier::ITALIC
                    };
                    Text::from(Span::styled(
                        row.label.to_string(),
                        Style::default()
                            .fg(Color::Magenta)
                            .bg(Color::Green)
                            .add_modifier(modifier),
                    ))
                })
                .style(move |_| style),
                area,
            );
        });

        let buffer = driver.buffer();
        let selected = buffer.cell((0, 0)).expect("selected custom span");
        assert_eq!(selected.fg, Color::Magenta);
        assert_eq!(selected.bg, Color::Green);
        assert!(selected.modifier.contains(Modifier::BOLD));
        let disabled = buffer.cell((0, 1)).expect("disabled custom span");
        assert_eq!(disabled.fg, Color::Magenta);
        assert_eq!(disabled.bg, Color::Green);
        assert!(disabled.modifier.contains(Modifier::ITALIC));
    }

    #[test]
    fn hidden_cursor_paints_the_caller_owned_window() {
        let items = [
            Text::from("Alpha"),
            Text::from("Bravo"),
            Text::from("Charlie"),
            Text::from("Delta"),
        ];
        let area = Rect::new(0, 0, 10, 2);

        // An unfocused or disabled list shows no cursor and reserves no focus
        // symbol column, but still paints the window it was given.
        for (focused, disabled) in [(false, false), (true, true)] {
            let mut buffer = Buffer::empty(area);

            ListWidget::new(&items[2..])
                .first_item(2)
                .focused_item(Some(3))
                .focused(focused)
                .disabled(disabled)
                .focus_symbol("> ")
                .render(area, &mut buffer);

            assert_eq!(
                buffer.cell((0, 0)).expect("first visible cell").symbol(),
                "C"
            );
        }
    }

    #[test]
    fn string_sugar_keys_items_by_their_labels() {
        let list = List::<String, State, Msg>::new(["Inbox", "Archive"]);
        assert_eq!(list.items[0].value(), "Inbox");
        assert_eq!(list.items[0].label(), "Inbox");
    }

    // A shared list exists so a long one costs nothing to declare each frame:
    // the component must hold the app's allocation, not a copy of it.
    #[test]
    fn from_shared_holds_the_apps_items_without_copying_them() {
        let items: Arc<[ListItem<Task>]> = Arc::from([item(Task::A, "Alpha")]);
        let list = List::<Task, State, Msg>::from_shared(Arc::clone(&items));
        assert!(Arc::ptr_eq(&list.items, &items));
    }

    #[test]
    fn reorder_preserves_focused_and_selected_values() {
        let mut driver = Driver::new(20, 3);
        let state = State {
            focused: Some(Task::B),
            selected: Some(Task::B),
            ..State::default()
        };
        render_list(
            &mut driver,
            &state,
            [
                item(Task::A, "Alpha"),
                item(Task::B, "Bravo"),
                item(Task::C, "Charlie"),
            ],
        );
        render_list(
            &mut driver,
            &state,
            [
                item(Task::C, "Charlie"),
                item(Task::A, "Alpha"),
                item(Task::B, "Bravo"),
            ],
        );

        assert!(driver.row(2).contains("> ● Bravo"));
        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Selected(Task::B))
        );
    }

    #[test]
    fn filtering_a_focused_value_parks_without_highlighting_or_emitting() {
        let mut driver = Driver::new(20, 2);
        let state = State {
            focused: Some(Task::B),
            selected: Some(Task::B),
            ..State::default()
        };
        render_list(
            &mut driver,
            &state,
            [item(Task::A, "Alpha"), item(Task::B, "Bravo")],
        );
        render_list(
            &mut driver,
            &state,
            [
                item(Task::A, "Alpha").disabled(true),
                item(Task::C, "Charlie"),
            ],
        );

        assert!(!driver.row(0).contains('>'));
        assert!(!driver.row(0).contains('●'));
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Task::C, 0))
        );
        assert_eq!(
            driver.event(key(KeyCode::End), &state),
            EventResult::Emit(Msg::Focused(Task::C, 0))
        );
    }

    /// A disabled list is one flat backdrop: the rows and the empty space past
    /// the last item agree, so a short list shows no seam.
    #[test]
    fn a_disabled_list_paints_one_backdrop_past_its_last_item() {
        let mut driver = Driver::<State, Msg>::new(20, 4);
        let state = State::default();
        let theme = Theme::default_dark();
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("list"),
                List::new([item(Task::A, "Alpha"), item(Task::B, "Bravo")])
                    .item_focus(|state: &State| state.focused, Msg::Focused)
                    .disabled(true),
                area,
            );
        });

        let disabled = ListStyle::from_theme(&theme).disabled_background;
        let buffer = driver.buffer();
        for row in 0..4 {
            assert_eq!(
                buffer.cell((3, row)).expect("cell").bg,
                disabled,
                "row {row} must use the disabled backdrop, item row or not"
            );
        }
    }

    #[test]
    fn disabled_items_are_dimmed_and_ignore_primary_clicks() {
        let mut driver = Driver::new(20, 2);
        let state = State::default();
        render_list(
            &mut driver,
            &state,
            [
                item(Task::A, "Alpha"),
                item(Task::B, "Bravo").disabled(true),
            ],
        );

        assert_eq!(
            driver.cell(3, 1).bg,
            ListStyle::from_theme(&Theme::default_dark()).disabled_background
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 2, 1), &state),
            EventResult::Consumed
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 2, 1), &state),
            EventResult::Ignored
        );
    }

    #[test]
    fn disabled_items_consume_pointer_down_and_cursorless_lists_do_not_take_focus() {
        #[derive(Default)]
        struct RoutedState {
            focus: crate::runtime::FocusState,
            selected: Option<Task>,
        }

        #[derive(Debug, PartialEq)]
        enum RoutedMsg {
            Focus(crate::runtime::FocusState),
            Selected(Task),
        }

        let state = RoutedState {
            focus: crate::runtime::FocusState::intent([ChildId::Static("other")]),
            ..RoutedState::default()
        };
        let mut driver = Driver::with(
            Ratcn::new().focus(|state: &RoutedState| &state.focus, RoutedMsg::Focus),
            20,
            3,
        );
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("other"),
                crate::Button::<RoutedMsg>::new("Other"),
                Rect::new(0, 0, 20, 1),
            );
            ctx.component(
                ChildId::Static("list"),
                List::new([
                    item(Task::A, "Alpha"),
                    item(Task::B, "Bravo").disabled(true),
                ])
                .selection(|state: &RoutedState| state.selected, RoutedMsg::Selected),
                Rect::new(0, 1, 20, 2),
            );
        });

        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 2), &state),
            EventResult::Consumed
        );
        assert_eq!(
            state.focus,
            crate::runtime::FocusState::intent([ChildId::Static("other")])
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 2), &state),
            EventResult::Ignored
        );

        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 1), &state),
            EventResult::Ignored
        );
        assert_eq!(
            state.focus,
            crate::runtime::FocusState::intent([ChildId::Static("other")])
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 1), &state),
            EventResult::Emit(RoutedMsg::Selected(Task::A))
        );
    }

    fn abcd() -> [ListItem<Task>; 4] {
        [
            item(Task::A, "Alpha"),
            item(Task::B, "Bravo"),
            item(Task::C, "Charlie"),
            item(Task::D, "Delta"),
        ]
    }

    /// A live list may redraw between a press and its release. The click must
    /// act on the item that was pressed, not on whatever the redraw moved
    /// under the pointer — deciding from the release row alone selects Delta.
    #[test]
    fn a_click_never_selects_an_item_a_redraw_moved_under_the_press() {
        let mut driver = Driver::new(20, 4);
        let state = State::default();
        render_list(&mut driver, &state, abcd());
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 0), &state);
        let mut reversed = abcd();
        reversed.reverse();
        render_list(&mut driver, &state, reversed);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 0), &state),
            EventResult::Consumed,
            "Alpha was pressed; Delta is under the release"
        );
    }

    /// A press on a disabled row is dead, so releasing it on an enabled row
    /// must not select that row either; nor does a release on another row.
    /// Drift within the pressed row is still a click.
    #[test]
    fn a_click_selects_only_the_item_it_pressed() {
        let mut driver = Driver::new(20, 4);
        let state = State::default();
        let mut items = abcd();
        items[1] = item(Task::B, "Bravo").disabled(true);
        render_list(&mut driver, &state, items);

        driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 1), &state);
        driver.event(mouse(MouseKind::Drag(MouseButton::Left), 1, 2), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 2), &state),
            EventResult::Consumed,
            "pressed on disabled Bravo, released on Charlie"
        );

        driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 0), &state);
        driver.event(mouse(MouseKind::Drag(MouseButton::Left), 1, 3), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 3), &state),
            EventResult::Consumed,
            "pressed on Alpha, released on Delta"
        );

        driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 0), &state);
        driver.event(mouse(MouseKind::Drag(MouseButton::Left), 6, 0), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 6, 0), &state),
            EventResult::Emit(Msg::Selected(Task::A)),
            "drift within the pressed row still clicks"
        );
    }

    /// Item eligibility is the painted frame's, like every other retained
    /// prop: an item the app disables keeps committing until the redraw that
    /// shows it disabled, and is dead from then on, for keys and clicks alike.
    #[test]
    fn an_item_disabled_after_paint_commits_until_the_redraw() {
        let mut driver = Driver::new(20, 4);
        let state = State {
            focused: Some(Task::B),
            ..State::default()
        };
        render_list(&mut driver, &state, abcd());
        // The app disables Bravo here; nothing has been redrawn yet.
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 1), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 1), &state),
            EventResult::Emit(Msg::Selected(Task::B))
        );
        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Selected(Task::B))
        );

        let mut items = abcd();
        items[1] = item(Task::B, "Bravo").disabled(true);
        render_list(&mut driver, &state, items);
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 1), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 1), &state),
            EventResult::Ignored
        );
        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Ignored
        );
    }

    /// A list that cannot scroll the way the wheel turns lets the notch
    /// bubble, so a form inside a `ScrollArea` keeps scrolling over a short
    /// list; one with somewhere to go scrolls itself. Always consuming the
    /// wheel would stop the area dead over the list.
    #[test]
    fn the_wheel_bubbles_only_where_the_list_cannot_scroll() {
        #[derive(Debug, PartialEq)]
        enum AreaMsg {
            Area(u16),
            Scrolled(usize),
        }
        let mut driver = Driver::<(), AreaMsg>::new(20, 4);
        driver.render(&(), |ctx| {
            ctx.component(
                "area",
                crate::ScrollArea::new(12)
                    .scroll(|(): &()| 0, AreaMsg::Area)
                    .content(|ctx| {
                        ctx.component(
                            "short",
                            List::new([item(Task::A, "Alpha"), item(Task::B, "Bravo")])
                                .scroll(|(): &()| 0, AreaMsg::Scrolled),
                            Rect::new(0, 0, 18, 2),
                        );
                        ctx.component(
                            "long",
                            List::new(six_items()).scroll(|(): &()| 0, AreaMsg::Scrolled),
                            Rect::new(0, 2, 18, 2),
                        );
                    }),
                Rect::new(0, 0, 20, 4),
            );
        });

        let wheel = |direction, row| mouse(MouseKind::Scroll(direction), 1, row);
        assert_eq!(
            driver.event(wheel(ScrollDirection::Down, 2), &()),
            EventResult::Emit(AreaMsg::Scrolled(3)),
            "a long list scrolls itself"
        );
        assert_eq!(
            driver.event(wheel(ScrollDirection::Up, 2), &()),
            EventResult::Consumed,
            "back up from the notch not yet painted, to the offset the app holds"
        );
        assert_eq!(
            driver.event(wheel(ScrollDirection::Up, 2), &()),
            EventResult::Ignored,
            "at its top the list lets the notch go, and so does the area at its own"
        );
        assert_eq!(
            driver.event(wheel(ScrollDirection::Down, 0), &()),
            EventResult::Emit(AreaMsg::Area(3)),
            "a list with nothing to scroll passes the wheel to the area"
        );
    }

    fn six_items() -> [ListItem<Task>; 6] {
        [
            item(Task::A, "Alpha"),
            item(Task::B, "Bravo"),
            item(Task::C, "Charlie"),
            item(Task::D, "Delta"),
            item(Task::E, "Echo"),
            item(Task::F, "Foxtrot"),
        ]
    }

    #[test]
    fn the_wheel_scrolls_the_view_and_leaves_the_cursor_behind() {
        let mut driver = Driver::new(20, 3);
        let mut state = State {
            focused: Some(Task::A),
            ..State::default()
        };
        render_list(&mut driver, &state, six_items());
        assert!(driver.row(0).contains("Alpha"), "{}", driver.row(0));

        // One notch scrolls the view by the wheel step. The cursor stays on
        // Alpha, which the wheel is free to scroll out of sight.
        assert_eq!(
            driver.event(
                mouse(MouseKind::Scroll(ScrollDirection::Down), 2, 0),
                &state
            ),
            EventResult::Emit(Msg::Scrolled(3))
        );
        state.scroll = 3;
        render_list(&mut driver, &state, six_items());
        assert!(
            driver.row(0).contains("Delta"),
            "the wheeled offset survives the redraw: {}",
            driver.row(0)
        );
        assert_eq!(state.focused, Some(Task::A), "the wheel never moves it");

        // Moving the cursor again brings it back into view, and the move
        // carries the resulting offset so one message persists both.
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Task::B, 1))
        );
        state.focused = Some(Task::B);
        state.scroll = 1;
        render_list(&mut driver, &state, six_items());
        assert!(driver.row(0).contains("Bravo"), "{}", driver.row(0));
    }

    #[test]
    fn wheeling_against_a_stale_app_offset_synchronizes_it() {
        let mut driver = Driver::new(20, 3);
        let state = State {
            // Render must scroll Foxtrot into view, so the painted offset is
            // 3 while the app still holds 0.
            focused: Some(Task::F),
            ..State::default()
        };
        render_list(&mut driver, &state, six_items());
        assert!(driver.row(0).contains("Delta"), "{}", driver.row(0));

        // Wheeling up lands on the offset the app already holds, so there is
        // nothing to persist; the next render paints it.
        assert_eq!(
            driver.event(mouse(MouseKind::Scroll(ScrollDirection::Up), 2, 0), &state),
            EventResult::Consumed
        );
        render_list(&mut driver, &state, six_items());
        assert!(
            driver.row(0).contains("Alpha"),
            "the held view is painted even though the cursor is off-screen: {}",
            driver.row(0)
        );

        // Wheeling back down computes from the painted offset and emits the
        // value the app is missing.
        assert_eq!(
            driver.event(
                mouse(MouseKind::Scroll(ScrollDirection::Down), 2, 0),
                &state
            ),
            EventResult::Emit(Msg::Scrolled(3))
        );
    }

    #[test]
    fn focus_and_scroll_move_atomically_across_the_viewport_without_redraw() {
        let mut driver = Driver::new(20, 3);
        let mut state = State {
            focused: Some(Task::C),
            ..State::default()
        };
        render_list(
            &mut driver,
            &state,
            [
                item(Task::A, "Alpha"),
                item(Task::B, "Bravo"),
                item(Task::C, "Charlie"),
                item(Task::D, "Delta"),
                item(Task::E, "Echo"),
                item(Task::F, "Foxtrot"),
            ],
        );

        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Task::D, 1))
        );
        state.focused = Some(Task::D);
        state.scroll = 1;

        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Task::E, 2)),
            "the retained component reads focus and scroll from current app state"
        );
        state.focused = Some(Task::E);
        state.scroll = 2;

        assert_eq!(
            driver.event(key(KeyCode::Home), &state),
            EventResult::Emit(Msg::Focused(Task::A, 0))
        );
    }

    /// An unbound list owns its scroll offset the same way `Select`'s panel
    /// does, so the wheel works without any app-held offset.
    #[test]
    fn an_unbound_list_still_scrolls_on_the_wheel() {
        let state = State {
            focused: Some(Task::A),
            ..State::default()
        };
        let mut driver = Driver::new(20, 3);
        let draw = |driver: &mut Driver<State, Msg>| {
            let area = driver.area();
            driver.render(&state, |ctx| {
                ctx.component(
                    ChildId::Static("list"),
                    List::new(six_items()).item_focus(|state: &State| state.focused, Msg::Focused),
                    area,
                );
            });
        };
        draw(&mut driver);
        assert!(driver.row(0).contains("Alpha"), "{}", driver.row(0));

        assert_eq!(
            driver.event(
                mouse(MouseKind::Scroll(ScrollDirection::Down), 2, 0),
                &state
            ),
            EventResult::Consumed,
            "there is no scroll binding, so nothing is emitted"
        );
        draw(&mut driver);
        assert!(
            driver.row(0).contains("Delta"),
            "the wheel scrolled the view and the offset survived the redraw: {}",
            driver.row(0)
        );
    }

    /// Left unbound, the list keeps its own offset between frames, so a cursor
    /// that moves within the visible window leaves the view where it is —
    /// exactly as a bound list does. Recomputing from the top every frame
    /// would drag the view along with each step back up.
    #[test]
    fn an_unbound_list_keeps_its_view_while_the_cursor_stays_visible() {
        let mut driver = Driver::<Option<usize>, (usize, usize)>::new(12, 5);
        let area = driver.area();
        let draw = |driver: &mut Driver<Option<usize>, (usize, usize)>, cursor: Option<usize>| {
            driver.render(&cursor, |ctx| {
                ctx.component(
                    "list",
                    List::new((0..20).map(|i| ListItem::new(i, format!("row {i}"))))
                        .item_focus(|cursor: &Option<usize>| *cursor, |i, offset| (i, offset)),
                    area,
                );
            });
        };
        draw(&mut driver, Some(9));
        assert!(driver.row(0).contains("row 5"), "{}", driver.row(0));

        draw(&mut driver, Some(8));
        assert!(
            driver.row(0).contains("row 5"),
            "the cursor is still visible, so the view stays put: {}",
            driver.row(0)
        );
    }

    /// Returning the cursor to where the wheel left it must not revive the
    /// held view: the cursor the user just moved has to stay on screen.
    #[test]
    fn a_released_wheel_hold_never_revives() {
        let mut state = State {
            focused: Some(Task::A),
            ..State::default()
        };
        let mut driver = Driver::new(20, 3);
        let draw = |driver: &mut Driver<State, Msg>, state: &State| {
            let area = driver.area();
            driver.render(state, |ctx| {
                ctx.component(
                    ChildId::Static("list"),
                    List::new(six_items()).item_focus(|state: &State| state.focused, Msg::Focused),
                    area,
                );
            });
        };
        draw(&mut driver, &state);
        driver.event(
            mouse(MouseKind::Scroll(ScrollDirection::Down), 2, 0),
            &state,
        );
        draw(&mut driver, &state);
        assert!(driver.row(0).contains("Delta"), "{}", driver.row(0));

        // Move the cursor off the anchor: the view follows it back.
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Task::B, 1))
        );
        state.focused = Some(Task::B);
        draw(&mut driver, &state);
        assert!(driver.row(0).contains("Bravo"), "{}", driver.row(0));

        // Move it back onto the anchor. The hold is spent, so the cursor
        // stays visible instead of the stale held view returning.
        assert_eq!(
            driver.event(key(KeyCode::Up), &state),
            EventResult::Emit(Msg::Focused(Task::A, 0))
        );
        state.focused = Some(Task::A);
        draw(&mut driver, &state);
        assert!(
            driver.row(0).contains("Alpha"),
            "returning to the wheel anchor must not re-take the hold: {}",
            driver.row(0)
        );
    }

    #[test]
    fn replacing_the_anchored_item_releases_the_wheel_hold() {
        let mut driver = Driver::new(20, 3);
        let mut state = State {
            focused: Some(Task::A),
            ..State::default()
        };
        render_list(&mut driver, &state, six_items());

        assert_eq!(
            driver.event(
                mouse(MouseKind::Scroll(ScrollDirection::Down), 2, 0),
                &state
            ),
            EventResult::Emit(Msg::Scrolled(3))
        );
        state.scroll = 3;
        render_list(&mut driver, &state, six_items());
        assert!(
            driver.row(0).contains("Delta"),
            "the wheel held the view away from the cursor: {}",
            driver.row(0)
        );

        let mut items = six_items().to_vec();
        items[0] = item(Task::G, "Golf");
        state.focused = Some(Task::G);
        render_list(&mut driver, &state, items);

        assert!(
            driver.row(0).contains("Golf"),
            "a hold anchored by row would still be showing Delta on screen: {}",
            driver.row(0)
        );
    }

    /// Hover moves the cursor from the very first pointer motion, with no
    /// paint round-trip first, exactly as it does over a `Select` panel.
    #[test]
    fn the_first_hover_motion_moves_the_cursor() {
        let mut driver = Driver::new(20, 3);
        let state = State {
            focused: Some(Task::A),
            ..State::default()
        };
        render_list(&mut driver, &state, six_items());

        assert_eq!(
            driver.event(mouse(MouseKind::Moved, 2, 1), &state),
            EventResult::Emit(Msg::Focused(Task::B, 0)),
            "an unfocused, not-yet-hovered list still tracks the pointer"
        );
    }

    #[test]
    fn horizontal_wheel_directions_are_ignored() {
        let mut list =
            List::new([item(Task::A, "Alpha")]).scroll(|state: &State| state.scroll, Msg::Scrolled);
        let state = State::default();

        for direction in [ScrollDirection::Left, ScrollDirection::Right] {
            assert_eq!(
                list.handle_event(
                    &mouse(MouseKind::Scroll(direction), 0, 0),
                    &state,
                    &mut EventCtx::default(),
                ),
                EventResult::Ignored
            );
        }
    }

    #[test]
    fn cursorless_list_is_not_a_keyboard_stop_and_ignores_keys() {
        let state = State::default();
        let mut driver = Driver::new(20, 2);
        driver.render(&state, |ctx| {
            ctx.component(
                "list",
                List::new([item(Task::A, "Alpha")])
                    .selection(|state: &State| state.selected, Msg::Selected),
                Rect::new(0, 0, 20, 1),
            );
            ctx.component(
                "button",
                crate::Button::new("Next").on_press(|| Msg::Pressed),
                Rect::new(0, 1, 20, 1),
            );
        });

        assert_eq!(driver.ratcn.focus_path(&[ChildId::Static("list")]), None);
        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Pressed)
        );
    }

    #[test]
    fn no_selection_mode_draws_neutral_rows_and_reports_unselected_custom_state() {
        let state = State {
            focused: Some(Task::A),
            ..State::default()
        };
        let mut driver = Driver::new(20, 2);
        driver.render(&state, |ctx| {
            ctx.component(
                "plain",
                List::new([item(Task::A, "Alpha")])
                    .item_focus(|state: &State| state.focused, Msg::Focused),
                Rect::new(0, 0, 20, 1),
            );
            ctx.component(
                "custom",
                List::new([item(Task::B, "Bravo")]).paint_item(|_, row| {
                    Line::from(format!("{} selected={}", row.label, row.selected))
                }),
                Rect::new(0, 1, 20, 1),
            );
        });

        let buffer = driver.buffer();
        let row = |y: usize| {
            buffer.content[y * 20..(y + 1) * 20]
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
        };
        assert!(row(0).starts_with("Alpha"));
        assert!(!row(0).contains(['○', '●', '□', '■']));
        assert!(row(1).starts_with("Bravo selected=false"));
    }

    #[test]
    fn hovered_list_paints_pointer_moved_item_focus_without_keyboard_focus() {
        let mut state = State {
            focused: Some(Task::A),
            component_focus: crate::runtime::FocusState::intent(["other"]),
            ..State::default()
        };
        let mut driver = Driver::with(
            Ratcn::new().focus(|state: &State| &state.component_focus, Msg::ComponentFocus),
            20,
            3,
        );
        let render = |driver: &mut Driver<State, Msg>, state: &State| {
            driver.render(state, |ctx| {
                ctx.component(
                    "other",
                    crate::Button::<Msg>::new("Other"),
                    Rect::new(0, 0, 20, 1),
                );
                ctx.component(
                    "list",
                    List::new([item(Task::A, "Alpha"), item(Task::B, "Bravo")])
                        .item_focus(|state: &State| state.focused, Msg::Focused)
                        .paint_item(|_, row| {
                            Line::from(format!(
                                "{} {}",
                                if row.focused { "focused" } else { "idle" },
                                row.label
                            ))
                        })
                        .focus_symbol(">"),
                    Rect::new(0, 1, 20, 2),
                );
            });
        };

        render(&mut driver, &state);
        // One motion does both halves: the runtime writes its own hover as the
        // pointer enters, and the same event still reaches the List, whose
        // cursor follows it.
        assert_eq!(
            driver.event(mouse(MouseKind::Moved, 2, 2), &state),
            EventResult::Emit(Msg::Focused(Task::B, 0))
        );
        state.focused = Some(Task::B);
        render(&mut driver, &state);

        assert_eq!(driver.cell(0, 2).symbol(), ">");
        let buffer = driver.buffer();
        let painted_row: String = buffer.content[40..60]
            .iter()
            .map(ratatui::buffer::Cell::symbol)
            .collect();
        assert!(painted_row.contains("focused Bravo"));
        assert_eq!(
            state.component_focus,
            crate::runtime::FocusState::intent(["other"])
        );
    }

    /// A list with nothing enabled has nowhere for a cursor to go, so it must
    /// consume no key at all: every one bubbles to the app. Nothing single
    /// enforces this — `linear_nav::nav_key_target` declines, the commit keys
    /// find a disabled cursor, and everything else falls through — so it is
    /// pinned here against a future key arm that forgets to ask.
    #[test]
    fn an_all_disabled_list_consumes_no_key() {
        let all_disabled = || {
            [
                item(Task::A, "A").disabled(true),
                item(Task::B, "B").disabled(true),
                item(Task::C, "C").disabled(true),
            ]
        };
        let keys = || {
            [
                key(KeyCode::Up),
                key(KeyCode::Down),
                key(KeyCode::PageUp),
                key(KeyCode::PageDown),
                key(KeyCode::Home),
                key(KeyCode::End),
                key(KeyCode::Char('j')),
                key(KeyCode::Char('k')),
                ctrl_key('n'),
                ctrl_key('p'),
                ctrl_key('d'),
                ctrl_key('u'),
                key(KeyCode::Enter),
                key(KeyCode::Char(' ')),
            ]
        };
        // A cursor rests on one of the disabled items: the state that used
        // to name an enabled item still names one after it is disabled.
        let state = State {
            focused: Some(Task::B),
            component_focus: crate::runtime::FocusState::intent(["list"]),
            ..State::default()
        };
        let area = Rect::new(0, 0, 20, 3);

        // Driven directly as a `Component`.
        let mut list = List::new(all_disabled())
            .item_focus(|state: &State| state.focused, Msg::Focused)
            .selection(|state: &State| state.selected, Msg::Selected);
        for event in keys() {
            assert_eq!(
                list.handle_event(&event, &state, &mut EventCtx::default().with_area(area)),
                EventResult::Ignored,
                "{event:?} handled directly"
            );
        }

        // Driven through the runtime with focus stored on the list, which is
        // how a real app reaches it: a stored path routes keys to the component
        // it names whether or not that component would accept new focus.
        let mut driver = Driver::with(
            Ratcn::new().focus(|state: &State| &state.component_focus, Msg::ComponentFocus),
            20,
            3,
        );
        driver.render(&state, |ctx| {
            ctx.component(
                "list",
                List::new(all_disabled())
                    .item_focus(|state: &State| state.focused, Msg::Focused)
                    .selection(|state: &State| state.selected, Msg::Selected),
                area,
            );
        });
        for event in keys() {
            assert_eq!(
                driver.event(event.clone(), &state),
                EventResult::Ignored,
                "{event:?} routed through the runtime"
            );
        }
    }

    #[test]
    fn home_end_and_page_keys_skip_disabled_items_using_rendered_height() {
        let mut driver = Driver::new(20, 3);
        let state = State {
            focused: Some(Task::C),
            ..State::default()
        };
        let items = [
            item(Task::A, "A").disabled(true),
            item(Task::B, "B"),
            item(Task::C, "C"),
            item(Task::D, "D"),
            item(Task::E, "E").disabled(true),
            item(Task::F, "F"),
        ];
        render_list(&mut driver, &state, items);

        assert_eq!(
            driver.event(key(KeyCode::Home), &state),
            EventResult::Emit(Msg::Focused(Task::B, 0))
        );
        assert_eq!(
            driver.event(key(KeyCode::End), &state),
            EventResult::Emit(Msg::Focused(Task::F, 3))
        );
        assert_eq!(
            driver.event(key(KeyCode::PageDown), &state),
            EventResult::Emit(Msg::Focused(Task::F, 3))
        );
        assert_eq!(
            driver.event(key(KeyCode::PageUp), &state),
            EventResult::Emit(Msg::Focused(Task::B, 0))
        );

        let leap_items = [
            item(Task::A, "A"),
            item(Task::B, "B"),
            item(Task::C, "C"),
            item(Task::D, "D").disabled(true),
            item(Task::E, "E").disabled(true),
            item(Task::F, "F"),
        ];
        render_list(&mut driver, &state, leap_items);
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Focused(Task::F, 3)),
            "a disabled leap scrolls far enough to expose its enabled target"
        );
    }

    #[test]
    fn multi_selection_toggles_the_clicked_value() {
        let mut list = List::new([item(Task::A, "Alpha")]).multi_selection(
            |state: &State, value| state.toggled.contains(value),
            Msg::Toggled,
        );
        assert_eq!(
            list.handle_event(
                &mouse(MouseKind::Click(MouseButton::Left), 1, 0),
                &State::default(),
                &mut EventCtx::default().with_area(Rect::new(0, 0, 10, 1))
            ),
            EventResult::Emit(Msg::Toggled(Task::A))
        );
    }

    #[test]
    fn a_list_without_selection_bubbles_enter_and_clicks_move_focus() {
        let mut list = List::new([item(Task::A, "Alpha"), item(Task::B, "Bravo")])
            .item_focus(|state: &State| state.focused, Msg::Focused);
        let state = State {
            focused: Some(Task::A),
            ..State::default()
        };
        let area = Rect::new(0, 0, 10, 2);

        assert_eq!(
            list.handle_event(
                &key(KeyCode::Enter),
                &state,
                &mut EventCtx::default().with_area(area)
            ),
            EventResult::Ignored
        );
        assert_eq!(
            list.handle_event(
                &mouse(MouseKind::Click(MouseButton::Left), 1, 1),
                &state,
                &mut EventCtx::default().with_area(area)
            ),
            EventResult::Emit(Msg::Focused(Task::B, 0))
        );
    }

    #[test]
    fn conflicting_selection_modes_fail_during_declaration() {
        let mut driver = Driver::new(20, 1);
        let state = State::default();
        let panic = catch_unwind(AssertUnwindSafe(|| {
            let area = driver.area();
            driver.render(&state, |ctx| {
                ctx.component(
                    "list",
                    List::new([item(Task::A, "Alpha")])
                        .selection(|_: &State| None, Msg::Selected)
                        .multi_selection(|_, _| false, Msg::Toggled),
                    area,
                );
            });
        }))
        .expect_err("conflicting modes must panic");
        let message = panic.downcast_ref::<String>().map_or_else(
            || {
                panic
                    .downcast_ref::<&str>()
                    .copied()
                    .unwrap_or_default()
                    .to_owned()
            },
            Clone::clone,
        );
        assert!(message.contains("List::selection(...)"));
        assert!(message.contains("List::multi_selection(...)"));
    }

    #[test]
    fn space_toggles_the_multi_selection_cursor() {
        let mut list = List::new([item(Task::A, "Alpha"), item(Task::B, " Bravo")])
            .item_focus(|state: &State| state.focused, Msg::Focused)
            .multi_selection(
                |state: &State, value| state.toggled.contains(value),
                Msg::Toggled,
            );
        let state = State {
            focused: Some(Task::A),
            ..State::default()
        };

        assert_eq!(
            list.handle_event(
                &key(KeyCode::Char(' ')),
                &state,
                &mut EventCtx::default().with_area(Rect::new(0, 0, 20, 2)),
            ),
            EventResult::Emit(Msg::Toggled(Task::A)),
            "Space is a commit key on a list, not text: it toggles the cursor row"
        );
    }

    /// A long list costs a screenful of rows, not a listful. The window that
    /// paints is the only part built, and the indices it carries stay global,
    /// so a custom row closure and the click that lands on its row agree on
    /// which item they mean.
    #[test]
    fn a_scrolled_list_builds_only_its_window_and_keeps_indices_global() {
        #[derive(Default)]
        struct BigState {
            scroll: usize,
        }
        #[derive(Debug, PartialEq)]
        enum BigMsg {
            Scrolled(usize),
            Chose(usize),
        }

        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let recorded = std::rc::Rc::clone(&seen);
        let items: Vec<ListItem<usize>> = (0..1000)
            .map(|index| ListItem::new(index, format!("Item {index}")))
            .collect();
        let state = BigState { scroll: 40 };
        let mut driver = Driver::<BigState, BigMsg>::new(20, 5);

        let area = driver.area();
        driver.render(&state, |ctx| {
            let recorded = std::rc::Rc::clone(&recorded);
            ctx.component(
                ChildId::Static("list"),
                List::new(items.clone())
                    .scroll(|state: &BigState| state.scroll, BigMsg::Scrolled)
                    .selection(|_: &BigState| None, BigMsg::Chose)
                    .paint_item(move |_: &BigState, row: ListItemState<'_, usize>| {
                        recorded.borrow_mut().push(row.index);
                        Line::from(row.label.to_string())
                    }),
                area,
            );
        });

        assert_eq!(
            *seen.borrow(),
            (40..45).collect::<Vec<usize>>(),
            "one screenful of rows is built, whatever the list's length"
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 2, 2), &state),
            EventResult::Emit(BigMsg::Chose(42)),
            "the third painted row is the forty-third item"
        );
    }

    /// A cursor set from outside with the app's offset left behind paints
    /// scrolled to show it; the next key builds on that painted view, so the
    /// list does not jump.
    #[test]
    fn a_key_move_builds_on_the_painted_offset_not_a_stale_app_offset() {
        #[derive(Debug, PartialEq)]
        enum Msg {
            Moved(usize, usize),
            Scrolled(usize),
        }
        let state = (9usize, 0usize);
        let mut driver = Driver::<(usize, usize), Msg>::new(20, 3);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("list"),
                List::new((0..20).map(|i| ListItem::new(i, format!("Item {i}"))))
                    .item_focus(|s: &(usize, usize)| Some(s.0), Msg::Moved)
                    .scroll(|s| s.1, Msg::Scrolled),
                area,
            );
        });
        assert_eq!(driver.row(0).trim_end(), "Item 7");
        assert_eq!(
            driver.event(key(KeyCode::Up), &state),
            EventResult::Emit(Msg::Moved(8, 7)),
            "row 8 is already in view at the painted offset"
        );
    }

    /// A key that follows a wheel before the next frame builds on where the
    /// wheel left the view.
    #[test]
    fn a_key_after_an_unpainted_wheel_builds_on_the_wheeled_view() {
        #[derive(Debug, PartialEq)]
        enum Msg {
            Moved(usize, usize),
        }
        let state = 0usize;
        let mut driver = Driver::<usize, Msg>::new(20, 3);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("list"),
                List::new((0..20).map(|i| ListItem::new(i, format!("Item {i}"))))
                    .item_focus(|s: &usize| Some(*s), Msg::Moved),
                area,
            );
        });
        assert_eq!(
            driver.event(
                mouse(MouseKind::Scroll(ScrollDirection::Down), 1, 1),
                &state
            ),
            EventResult::Consumed
        );
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Moved(1, 1)),
            "the wheeled view starts at 3, so row 1 pulls it up to 1"
        );
    }

    /// Multiple navigation keys arriving before the next render build on each
    /// other's scroll offset rather than jumping back to the painted offset.
    #[test]
    fn batched_key_moves_before_a_redraw_build_on_their_own_offset() {
        #[derive(Debug, PartialEq)]
        enum Msg {
            Moved(usize, usize),
            Scrolled(usize),
        }
        let mut state = (19usize, 17usize);
        let mut driver = Driver::<(usize, usize), Msg>::new(20, 3);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("list"),
                List::new((0..20).map(|i| ListItem::new(i, format!("Item {i}"))))
                    .item_focus(|s: &(usize, usize)| Some(s.0), Msg::Moved)
                    .scroll(|s| s.1, Msg::Scrolled),
                area,
            );
        });
        assert_eq!(driver.row(0).trim_end(), "Item 17");
        assert_eq!(
            driver.event(key(KeyCode::Home), &state),
            EventResult::Emit(Msg::Moved(0, 0))
        );
        state = (0, 0);
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Moved(1, 0)),
            "row 1 is already visible after Home moved the view to 0"
        );
        state = (1, 0);
        assert_eq!(
            driver.event(key(KeyCode::End), &state),
            EventResult::Emit(Msg::Moved(19, 17))
        );
        state = (19, 17);
        assert_eq!(
            driver.event(key(KeyCode::Up), &state),
            EventResult::Emit(Msg::Moved(18, 17)),
            "row 18 is already visible after End moved the view to 17"
        );
    }

    /// A key move that lands the app's offset back on the declared value still
    /// counts: the next key before a redraw builds on it, not on the painted
    /// view.
    #[test]
    fn a_key_after_a_move_back_to_the_declared_offset_builds_on_it() {
        #[derive(Debug, PartialEq)]
        enum Msg {
            Moved(usize, usize),
            Scrolled(usize),
        }
        let mut state = (9usize, 0usize);
        let mut driver = Driver::<(usize, usize), Msg>::new(20, 3);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("list"),
                List::new((0..20).map(|i| ListItem::new(i, format!("Item {i}"))))
                    .item_focus(|s: &(usize, usize)| Some(s.0), Msg::Moved)
                    .scroll(|s| s.1, Msg::Scrolled),
                area,
            );
        });
        assert_eq!(driver.row(0).trim_end(), "Item 7");
        assert_eq!(
            driver.event(key(KeyCode::Home), &state),
            EventResult::Emit(Msg::Moved(0, 0))
        );
        state = (0, 0);
        assert_eq!(
            driver.event(key(KeyCode::Down), &state),
            EventResult::Emit(Msg::Moved(1, 0)),
            "Home moved the view to 0, which happens to be the declared offset"
        );
    }

    /// What a list looks like, pinned: a change to how rows are painted must
    /// leave every one of these frames exactly as recorded.
    fn painted_list_frames() -> [String; 3] {
        use crate::runtime::FocusState;
        use crate::test_support::styled_snapshot;
        use ratatui::style::Stylize;

        let four = || {
            [
                item(Task::A, "Alpha"),
                item(Task::B, "Bravo"),
                item(Task::C, "Charlie").disabled(true),
                item(Task::D, "Delta"),
            ]
        };
        let six = || {
            [
                item(Task::A, "Alpha"),
                item(Task::B, "Bravo"),
                item(Task::C, "Charlie"),
                item(Task::D, "Delta").disabled(true),
                item(Task::E, "Echo"),
                item(Task::F, "Foxtrot"),
            ]
        };
        let state = State {
            component_focus: FocusState::intent(["single"]),
            ..State::default()
        };
        let mut driver = Driver::with(
            Ratcn::new().focus(|state: &State| &state.component_focus, Msg::ComponentFocus),
            48,
            5,
        );
        let render = |driver: &mut Driver<State, Msg>| {
            driver.render(&state, |ctx| {
                // Focused, single selection, a disabled row, a focus symbol,
                // and a backdrop row past the last item.
                ctx.component(
                    "single",
                    List::new(four())
                        .item_focus(|_: &State| Some(Task::B), Msg::Focused)
                        .selection(|_: &State| Some(Task::A), Msg::Selected)
                        .focus_symbol("> "),
                    Rect::new(0, 0, 12, 5),
                );
                // Resting multi-selection with custom markers: the cursor is
                // not shown, so neither is the symbol's gutter.
                ctx.component(
                    "multi",
                    List::new(four())
                        .item_focus(|_: &State| Some(Task::A), Msg::Focused)
                        .multi_selection(
                            |_: &State, task: &Task| matches!(task, Task::A | Task::C),
                            Msg::Toggled,
                        )
                        .selected_marker("[x]")
                        .unselected_marker("[ ]")
                        .focus_symbol(">"),
                    Rect::new(12, 0, 12, 5),
                );
                ctx.component(
                    "disabled",
                    List::new(four())
                        .item_focus(|_: &State| Some(Task::B), Msg::Focused)
                        .selection(|_: &State| Some(Task::A), Msg::Selected)
                        .focus_symbol(">")
                        .disabled(true),
                    Rect::new(24, 0, 12, 5),
                );
                // Hovered, two-row items scrolled to the cursor, an explicit
                // span color, and a clipped trailing item.
                ctx.component(
                    "tall",
                    List::new(six())
                        .item_focus(|_: &State| Some(Task::E), Msg::Focused)
                        .selection(|_: &State| Some(Task::D), Msg::Selected)
                        .row_height(2)
                        .paint_item(|_, row| {
                            Text::from(vec![
                                Line::from(row.label.to_string()),
                                Line::from(format!(" #{}", row.index).magenta()),
                            ])
                        })
                        .focus_symbol(">"),
                    Rect::new(36, 0, 12, 5),
                );
            });
        };
        render(&mut driver);
        driver.event(mouse(MouseKind::Moved, 40, 4), &state);
        render(&mut driver);
        let components = styled_snapshot(driver.buffer());

        let theme = Theme::default_dark();
        let mut buffer = Buffer::empty(Rect::new(0, 0, 24, 4));
        standalone_widgets(&theme, &mut buffer);
        [components, cursorless_frame(), styled_snapshot(&buffer)]
    }

    /// Hovered with no cursor anywhere: the cursor is shown, but there is
    /// nothing to point at, so no gutter.
    fn cursorless_frame() -> String {
        let state = State::default();
        let mut driver = Driver::<State, Msg>::new(12, 3);
        let render = |driver: &mut Driver<State, Msg>| {
            driver.render(&state, |ctx| {
                ctx.component(
                    "cursorless",
                    List::new([
                        item(Task::A, "Alpha"),
                        item(Task::B, "Bravo"),
                        item(Task::C, "Charlie").disabled(true),
                    ])
                    .item_focus(|_: &State| None, Msg::Focused)
                    .focus_symbol(">"),
                    Rect::new(0, 0, 12, 3),
                );
            });
        };
        render(&mut driver);
        driver.event(mouse(MouseKind::Moved, 3, 1), &state);
        render(&mut driver);
        crate::test_support::styled_snapshot(driver.buffer())
    }

    /// The paint-only widget on its own: a scrolled, focused window, and the
    /// same window disabled.
    fn standalone_widgets(theme: &Theme, buffer: &mut Buffer) {
        let rows = [
            Text::from("two"),
            Text::from("three"),
            Text::from("four"),
            Text::from("five"),
        ];
        ListWidget::new(&rows)
            .first_item(2)
            .focused_item(Some(3))
            .selected_items(&[2, 4])
            .disabled_items(&[false, false, false, false, true])
            .focused(true)
            .focus_symbol("> ")
            .themed(theme)
            .render(Rect::new(0, 0, 12, 4), buffer);
        ListWidget::new(&rows)
            .first_item(2)
            .focused_item(Some(3))
            .selected_items(&[2])
            .focused(true)
            .focus_symbol("> ")
            .disabled(true)
            .themed(theme)
            .render(Rect::new(12, 0, 12, 4), buffer);
    }

    const RECORDED_LIST_FRAMES: [&str; 3] = [
        r"   ● Alpha   [x] Alpha   ● Alpha     Delta      |
>  ○ Bravo   [ ] Bravo   ○ Bravo      #3        |
   ○ Charlie [x] Charlie ○ Charlie  >Echo       |
   ○ Delta   [ ] Delta   ○ Delta      #4        |
                                     Foxtrot    |
aabbaaaaaaaaccccddddddddeeeeeeeeeeeeeeeeeeeeeeee
ffffffffffffggggggggggggeeeeeeeeeeeeehhheeeeeeee
eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeffffffffffff
iiiiiiiiiiiiggggggggggggeeeeeeeeeeeefjjjffffffff
iiiiiiiiiiiiggggggggggggkkkkkkkkkkkkllllllllllll
a: #FAFAFA on #2F2F2F NONE
b: #E5E5E5 on #2F2F2F NONE
c: #E5E5E5 on #1F1F1F NONE
d: #FAFAFA on #1F1F1F NONE
e: #666666 on #191919 NONE
f: #FAFAFA on #4A4A4A NONE
g: #A1A1A1 on #1F1F1F NONE
h: Magenta on #191919 NONE
i: #A1A1A1 on #2F2F2F NONE
j: Magenta on #4A4A4A NONE
k: #A1A1A1 on #191919 NONE
l: #A1A1A1 on #383838 NONE
",
        r"Alpha       |
Bravo       |
Charlie     |
aaaaaaaaaaaa
aaaaaaaaaaaa
bbbbbbbbbbbb
a: #A1A1A1 on #383838 NONE
b: #666666 on #191919 NONE
",
        r"  two       two         |
> three     three       |
  four      four        |
  five      five        |
aaaaaaaaaaaabbbbbbbbbbbb
ccccccccccccbbbbbbbbbbbb
bbbbbbbbbbbbbbbbbbbbbbbb
ddddddddddddbbbbbbbbbbbb
a: #FAFAFA on #2F2F2F NONE
b: #666666 on #191919 NONE
c: #FAFAFA on #4A4A4A NONE
d: #A1A1A1 on #2F2F2F NONE
",
    ];

    #[test]
    fn list_frames_paint_exactly_as_recorded() {
        for (painted, recorded) in painted_list_frames().iter().zip(RECORDED_LIST_FRAMES) {
            assert_eq!(painted, recorded);
        }
    }

    fn painted(widget: ListWidget<'_>, width: u16, height: u16) -> String {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        widget.render(area, &mut buffer);
        crate::test_support::styled_snapshot(&buffer)
    }

    // The paint-only widget's frames, pinned: a plain-ratatui caller must
    // keep seeing exactly these cells.

    #[test]
    fn standalone_widget_paints_cursor_symbol_selection_and_disabled_mask() {
        let rows = ["one", "two", "three", "four", "five"].map(Text::from);
        let widget = ListWidget::new(&rows)
            .focused_item(Some(1))
            .selected_items(&[1, 3])
            // Shorter than the rows: the rest are enabled.
            .disabled_items(&[false, false, true])
            .focused(true)
            .focus_symbol("> ")
            .themed(&Theme::default_dark());

        assert_eq!(
            painted(widget, 14, 6),
            r"  one         |
> two         |
  three       |
  four        |
  five        |
              |
aaaaaaaaaaaaaa
bbbbbbbbbbbbbb
cccccccccccccc
dddddddddddddd
aaaaaaaaaaaaaa
aaaaaaaaaaaaaa
a: #A1A1A1 on #2F2F2F NONE
b: #FAFAFA on #4A4A4A NONE
c: #666666 on #191919 NONE
d: #FAFAFA on #2F2F2F NONE
"
        );
    }

    #[test]
    fn standalone_cursor_scrolled_out_of_the_window_keeps_the_gutter() {
        let rows = ["three", "four", "five"].map(Text::from);
        let widget = ListWidget::new(&rows)
            .first_item(2)
            .focused_item(Some(0))
            .selected_items(&[3])
            .focused(true)
            .focus_symbol("> ")
            .themed(&Theme::default_dark());

        assert_eq!(
            painted(widget, 14, 4),
            r"  three       |
  four        |
  five        |
              |
aaaaaaaaaaaaaa
bbbbbbbbbbbbbb
aaaaaaaaaaaaaa
aaaaaaaaaaaaaa
a: #A1A1A1 on #2F2F2F NONE
b: #FAFAFA on #2F2F2F NONE
"
        );
    }

    #[test]
    fn standalone_explicit_text_styles_survive_every_row_state() {
        let rows = [
            Text::from(Span::styled(
                "bold",
                Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD),
            )),
            Text::from(Line::from(vec![
                Span::raw("half "),
                Span::styled("filled", Style::new().bg(Color::Green)),
            ])),
            Text::from(Span::styled(
                "italic",
                Style::new().fg(Color::Cyan).add_modifier(Modifier::ITALIC),
            )),
            Text::from("plain"),
        ];
        let widget = ListWidget::new(&rows)
            .focused_item(Some(1))
            .selected_items(&[0, 1])
            .disabled_items(&[false, false, true])
            .focused(true)
            .focus_symbol("> ")
            .themed(&Theme::default_dark());

        assert_eq!(
            painted(widget, 14, 5),
            r"  bold        |
> half filled |
  italic      |
  plain       |
              |
aabbbbaaaaaaaa
cccccccddddddc
eeffffffeeeeee
gggggggggggggg
gggggggggggggg
a: #FAFAFA on #2F2F2F NONE
b: Magenta on #2F2F2F BOLD
c: #FAFAFA on #4A4A4A NONE
d: #FAFAFA on Green NONE
e: #666666 on #191919 NONE
f: Cyan on #191919 ITALIC
g: #A1A1A1 on #2F2F2F NONE
"
        );
    }
}
