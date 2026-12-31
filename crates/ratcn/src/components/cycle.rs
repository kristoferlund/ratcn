//! A one-of-many control that cycles: it shows the current option between
//! two markers, and a click, Enter, Space, or Right advances to the next one;
//! a click on the `<`, Left, `h`, and Ctrl+P go back.
//!
//! ```text
//! < Medium >
//! ```
//!
//! A Cycle is the settings-row control for more than two options. Two options
//! are a [`Checkbox`](crate::Checkbox) wearing the words as its markers; three
//! or more, or an ordered scale (Small/Medium/Large), are a Cycle.
//!
//! The value sits in a subtle field at rest, then brightens while hovered or
//! focused; it dims while disabled. That resting field hints that the value
//! is clickable without competing with the setting label, and the `<` and
//! `>` markers either side say it cycles rather than presses, which is what
//! sets it apart from a button.

use std::{fmt, ops::Range, rc::Rc};

use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Rect, Size},
    style::{Color, Style},
    text::{Line, Span},
    widgets::Widget,
};

use crate::{
    Theme,
    button_shape::filled_middle,
    color::{FIELD_FOCUS_STEP, FIELD_HOVER_STEP, away_from, blendable, disabled_well, step},
    linear_nav::{Axis, step_key},
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, KeyEvent, MeasuredComponent,
        MouseButton, MouseKind, PaintCtx, PointerShape, ScopeOptions, Step,
    },
    text_width,
    theme::resolve_style,
};

/// The default markers either side of the value: they say "this cycles".
const DEFAULT_MARKERS: (&str, &str) = ("<", ">");

/// A cycle's colors, sharing the List's background states.
///
/// At rest [`foreground`](Self::foreground) sits on
/// [`background`](Self::background). Hover and focus use the corresponding
/// List backgrounds, with hover beating focus. Disabled dims both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CycleStyle {
    /// Value color at rest.
    pub foreground: Color,
    /// Background at rest.
    pub background: Color,
    /// Value color while focused.
    pub focused_foreground: Color,
    /// Background while focused.
    pub focused_background: Color,
    /// Value color while hovered.
    pub hovered_foreground: Color,
    /// Background while hovered.
    pub hovered_background: Color,
    /// Value color while disabled.
    pub disabled_foreground: Color,
    /// Background while disabled.
    pub disabled_background: Color,
}

impl CycleStyle {
    /// The no-theme starting point: plain ANSI colors that render on any
    /// terminal, with the fallback Checkbox's focus and hover fills.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            foreground: Color::Reset,
            background: Color::Reset,
            focused_foreground: Color::Black,
            focused_background: Color::Cyan,
            hovered_foreground: Color::Black,
            hovered_background: Color::Gray,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
        }
    }

    /// Colors derived from a theme: the List's three backdrops — the field,
    /// shifted away from the page background for focus and further for
    /// hover — with the value keeping the theme's foreground on them.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let (disabled_foreground, disabled_background) = disabled_well(
            theme.muted_foreground,
            theme.field,
            blendable(theme.surface, theme.background),
        );
        let away = away_from(theme.background);
        Self {
            foreground: theme.muted_foreground,
            background: theme.field,
            focused_foreground: theme.foreground,
            focused_background: step(theme.field, away, FIELD_FOCUS_STEP),
            hovered_foreground: theme.foreground,
            hovered_background: step(theme.field, away, FIELD_HOVER_STEP),
            disabled_foreground,
            disabled_background,
        }
    }

    /// One paint pass's colors (see [`Self::from_theme`]). Disabled wins over
    /// hover, which wins over focus, which wins over rest.
    fn resolve(self, focused: bool, hovered: bool, disabled: bool) -> Style {
        if disabled {
            Style::default()
                .fg(self.disabled_foreground)
                .bg(self.disabled_background)
        } else if hovered {
            Style::default()
                .fg(self.hovered_foreground)
                .bg(self.hovered_background)
        } else if focused {
            Style::default()
                .fg(self.focused_foreground)
                .bg(self.focused_background)
        } else {
            Style::default().fg(self.foreground).bg(self.background)
        }
    }
}

/// A cycle that only draws — an ordinary ratatui [`Widget`] with no focus,
/// events, or state. It paints the current option across `area`, the way the
/// closed [`SelectWidget`](crate::SelectWidget) paints its value: the widget
/// takes the one string it shows, and which option that is stays the caller's
/// business.
#[derive(Debug)]
pub struct CycleWidget<'a> {
    value: &'a str,
    previous_marker: &'a str,
    next_marker: &'a str,
    focused: bool,
    hovered: bool,
    disabled: bool,
    style: CycleStyle,
}

impl<'a> CycleWidget<'a> {
    /// A cycle showing `value`, its current option.
    #[must_use]
    pub const fn new(value: &'a str) -> Self {
        Self {
            value,
            previous_marker: DEFAULT_MARKERS.0,
            next_marker: DEFAULT_MARKERS.1,
            focused: false,
            hovered: false,
            disabled: false,
            style: CycleStyle::fallback(),
        }
    }

    /// Take colors from `theme`.
    #[must_use]
    pub fn themed(mut self, theme: &Theme) -> Self {
        self.style = CycleStyle::from_theme(theme);
        self
    }

    /// Use these exact colors, ignoring any theme.
    #[must_use]
    pub const fn style(mut self, style: CycleStyle) -> Self {
        self.style = style;
        self
    }

    /// The markers at either edge: `<` and `>` by default. Pass `""` for
    /// both to paint the value alone.
    #[must_use]
    pub const fn markers(mut self, previous: &'a str, next: &'a str) -> Self {
        self.previous_marker = previous;
        self.next_marker = next;
        self
    }

    /// Columns this cycle paints when given room: its value, a column of
    /// field either side, and its markers. An area this wide shows it whole.
    #[must_use]
    pub fn width(&self) -> u16 {
        [self.previous_marker, self.value, self.next_marker]
            .into_iter()
            .map(text_width::display_width_u16)
            .fold(2, u16::saturating_add)
    }

    /// Paint the focused background.
    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Paint the hovered background.
    #[must_use]
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// Paint dimmed.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Return the columns of the previous marker, none where `area` is too
    /// narrow for both.
    fn paint(self, area: Rect, buf: &mut Buffer) -> Range<u16> {
        if area.width == 0 || area.height == 0 {
            return 0..0;
        }
        let style = self
            .style
            .resolve(self.focused, self.hovered, self.disabled);
        // The markers hold the edges and the value centers between them,
        // with a column of field either side of it.
        let previous = text_width::display_width_u16(self.previous_marker);
        let markers = usize::from(previous) + text_width::display_width(self.next_marker);
        if markers + 2 > usize::from(area.width) {
            Line::from(filled_middle(self.value, area.width as usize))
                .style(style)
                .render(area, buf);
            return 0..0;
        }
        let middle = usize::from(area.width) - markers;
        Line::from(vec![
            Span::raw(self.previous_marker),
            Span::raw(filled_middle(self.value, middle)),
            Span::raw(self.next_marker),
        ])
        .style(style)
        .render(area, buf);
        area.x..area.x.saturating_add(previous)
    }
}

impl Widget for CycleWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.paint(area, buf);
    }
}

type ReadSelectedFn<S> = Rc<dyn Fn(&S) -> usize>;
type OnChangeFn<M> = Rc<dyn Fn(usize) -> M>;
type StyleFn = Rc<dyn Fn(&Theme) -> CycleStyle>;

/// A control that cycles through its options in place: it shows the current
/// value between its markers, and a click on the value, <kbd>Enter</kbd>,
/// <kbd>Space</kbd>, <kbd>Right</kbd>/<kbd>l</kbd>, or <kbd>Ctrl+N</kbd>
/// advances to the next,
/// wrapping at the end. <kbd>Left</kbd>/<kbd>h</kbd> walks backward, as does
/// <kbd>Ctrl+P</kbd>. Home and End step nothing: a ring has no ends.
/// Shift belongs to the app, so Shift+Space passes through untouched.
///
/// The row paints in a subtle field at rest, then brightens on hover or
/// focus, so a column of cycles reads as values without hiding that each one
/// is actionable. `<` and `>` either side of the value say it cycles; a click
/// on the `<` steps backward, anywhere else forward. Change them, or turn
/// them off, with [`markers`](Self::markers).
///
/// The selection lives in app state and arrives through
/// [`selection`](Self::selection) as an index; without that binding the Cycle
/// paints but is not focusable and answers no events.
pub struct Cycle<S, M> {
    options: Vec<String>,
    markers: Option<(String, String)>,
    previous_columns: Range<u16>,
    selection: Option<(ReadSelectedFn<S>, OnChangeFn<M>)>,
    disabled: bool,
    style: Option<StyleFn>,
    /// Which edge of the declared area the value hugs.
    align: Alignment,
}

impl<S, M> fmt::Debug for Cycle<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cycle")
            .field("options", &self.options)
            .field("markers", &self.markers)
            .field("selection", &self.selection.is_some())
            .field("disabled", &self.disabled)
            .field("style", &self.style.is_some())
            .finish_non_exhaustive()
    }
}

impl<S, M> Cycle<S, M> {
    /// Construct a Cycle from its options, in cycling order.
    #[must_use]
    pub fn new(options: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            options: options.into_iter().map(Into::into).collect(),
            markers: None,
            previous_columns: 0..0,
            selection: None,
            disabled: false,
            style: None,
            align: Alignment::Left,
        }
    }

    /// The markers either side of the value: `<` and `>` by default, which
    /// tell a cycle from a button. Any strings work; `""` for both paints the
    /// value alone. A click on the previous marker steps backward.
    #[must_use]
    pub fn markers(mut self, previous: impl Into<String>, next: impl Into<String>) -> Self {
        self.markers = Some((previous.into(), next.into()));
        self
    }

    /// Which edge of the declared area the value hugs; left by default.
    ///
    /// The Cycle stays exactly as wide as its value — this moves that value,
    /// paint and hit target together, within the area the app declares. With
    /// `Alignment::Right` a settings row is one declaration: the name painted
    /// at the left edge, the Cycle hugging the right.
    #[must_use]
    pub const fn align(mut self, align: Alignment) -> Self {
        self.align = align;
        self
    }

    /// The columns that fit every option as painted — the widest value, its
    /// column of field on either side, and the markers — so an area reserved
    /// from this never truncates and never shifts as the value cycles. What
    /// the Cycle paints each frame is narrower: exactly its current value,
    /// padded and marked.
    #[must_use]
    pub fn width(&self) -> u16 {
        self.options
            .iter()
            .map(|option| self.widget(option).width())
            .max()
            .unwrap_or_else(|| self.widget("").width())
    }

    /// The widget that paints `value` with this cycle's markers.
    fn widget<'a>(&'a self, value: &'a str) -> CycleWidget<'a> {
        let widget = CycleWidget::new(value);
        match &self.markers {
            Some((previous, next)) => widget.markers(previous, next),
            None => widget,
        }
    }

    /// Bind the selection and the message that moves it.
    ///
    /// `read` returns the index of the option shown; an out-of-range answer
    /// clamps to the last option rather than panicking. `on_change` receives
    /// the index the user advanced or backed up to. Without this binding the
    /// Cycle is not focusable and answers no events.
    #[must_use]
    pub fn selection(
        mut self,
        read: impl Fn(&S) -> usize + 'static,
        on_change: impl Fn(usize) -> M + 'static,
    ) -> Self {
        self.selection = Some((Rc::new(read), Rc::new(on_change)));
        self
    }

    /// Paint dimmed, ignoring every event.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Supply exact colors, taking precedence over the theme.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> CycleStyle + 'static) -> Self {
        self.style = Some(Rc::new(style));
        self
    }

    fn can_act(&self) -> bool {
        !self.disabled && !self.options.is_empty() && self.selection.is_some()
    }

    /// The rect the current value paints in and answers events in: one column
    /// of the List-derived field surrounds either side of the value, hugging
    /// the [`align`](Self::align) edge of the declared area. The Cycle is as
    /// wide as the value it shows, no wider.
    fn value_area(&self, area: Rect, state: &S) -> Rect {
        let value = self.current(state).unwrap_or_default();
        let width = self.widget(value).width().min(area.width);
        let x = self.aligned_x(area, width);
        crate::geometry::fixed_height(Rect { x, width, ..area }, 1)
    }

    fn aligned_x(&self, area: Rect, width: u16) -> u16 {
        match self.align {
            Alignment::Left => area.x,
            Alignment::Center => area.x + (area.width - width) / 2,
            Alignment::Right => area.x + (area.width - width),
        }
    }

    fn selected_index(&self, state: &S) -> usize {
        self.selection
            .as_ref()
            .map_or(0, |(read, _)| read(state))
            .min(self.options.len().saturating_sub(1))
    }

    /// The option shown: the clamped selection, so this is `None` only with
    /// no options at all.
    fn current(&self, state: &S) -> Option<&str> {
        self.options
            .get(self.selected_index(state))
            .map(String::as_str)
    }

    /// Advance one option. Forward past the end wraps to the first; backward
    /// before the start wraps to the last.
    fn step(&self, backward: bool, state: &S) -> EventResult<M> {
        let Some((_, on_change)) = &self.selection else {
            return EventResult::Ignored;
        };
        let len = self.options.len();
        let selected = self.selected_index(state);
        let next = if backward {
            (selected + len - 1) % len
        } else {
            (selected + 1) % len
        };
        EventResult::Emit(on_change(next))
    }

    /// The key map: the one horizontal step map every item control shares —
    /// Left/Right, their vi letters, and the readline chords, asked first
    /// because it owns Ctrl+N/Ctrl+P — then the commit keys, which advance.
    /// Home and End step nothing: a ring has no ends. Shift belongs to the
    /// app, so Shift+Space passes through untouched.
    fn handle_key(&self, key: KeyEvent, state: &S) -> EventResult<M> {
        if let Some(step) = step_key(key, Axis::Horizontal) {
            return self.step(matches!(step, Step::Backward), state);
        }
        if key.modifiers.any() {
            return EventResult::Ignored;
        }
        match key.code {
            KeyCode::Enter | KeyCode::Char(' ') => self.step(false, state),
            _ => EventResult::Ignored,
        }
    }
}

impl<S: 'static, M: 'static> Component<S, M> for Cycle<S, M> {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, S, M>) {
        // Everything a Cycle is lives on its own node: the paint below and
        // the events answered here. There is nothing to declare inside it.
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        // With no options at all there is nothing to show, nothing to paint.
        let Some(value) = self.current(ctx.state()) else {
            return;
        };
        let style = resolve_style(self.style.as_deref(), ctx.theme, CycleStyle::from_theme);
        let widget = self
            .widget(value)
            .focused(ctx.focused())
            .hovered(ctx.hovered() && self.can_act())
            .disabled(self.disabled)
            .style(style);
        let area = self.value_area(ctx.area(), ctx.state());
        self.previous_columns = ctx.with_buffer(area, |area, buf| widget.paint(area, buf));
        if self.can_act() {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
    }

    fn handle_event(
        &mut self,
        event: &Event,
        state: &S,
        _ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        if !self.can_act() {
            return EventResult::Ignored;
        }
        match event {
            Event::Mouse(mouse) => match mouse.kind {
                MouseKind::Click(MouseButton::Left) => {
                    // The selection can change between paint and dispatch.
                    self.step(self.previous_columns.contains(&mouse.column), state)
                }
                _ => EventResult::Ignored,
            },
            Event::Key(key) => self.handle_key(*key, state),
            _ => EventResult::Ignored,
        }
    }

    fn scope_options(&self, _state: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(self.can_act())
    }

    fn interaction_area(&self, area: Rect, state: &S) -> Rect {
        self.value_area(area, state)
    }
}

impl<S: 'static, M: 'static> MeasuredComponent<S, M> for Cycle<S, M> {
    fn measure(&self) -> Size {
        Size::new(self.width(), 1)
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::ListStyle;
    use crate::runtime::{ChildId, FocusState, Modifiers, Ratcn};
    use crate::test_support::{Driver, key, key_with, mouse};

    #[derive(Default)]
    struct State {
        focus: FocusState,
        size: usize,
        disabled: bool,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Focus(FocusState),
        Size(usize),
    }

    const SIZES: [&str; 3] = ["Small", "Medium", "Large"];

    fn driver() -> Driver<State, Msg> {
        Driver::with(
            Ratcn::new().focus(|state: &State| &state.focus, Msg::Focus),
            30,
            6,
        )
    }

    fn render(driver: &mut Driver<State, Msg>, state: &State) {
        driver.render(state, |ctx| {
            ctx.component(
                ChildId::Static("size"),
                Cycle::new(SIZES)
                    .disabled(state.disabled)
                    .selection(|state: &State| state.size, Msg::Size),
                Rect::new(2, 2, 10, 1),
            );
        });
    }

    /// Cycling wraps: the control is a ring, so advancing past the last option
    /// lands on the first rather than stopping. Each event runs through the
    /// app's update and a fresh declaration, exactly as a frame would.
    #[test]
    fn space_enter_and_right_advance_wrapping() {
        let mut driver = driver();
        let mut state = State {
            size: 2,
            ..State::default()
        };
        render(&mut driver, &state);
        let EventResult::Emit(msg) = driver.event(key(KeyCode::Char(' ')), &state) else {
            panic!("Space must cycle");
        };
        state.size = match msg {
            Msg::Size(size) => size,
            Msg::Focus(_) => panic!("unexpected focus message"),
        };
        render(&mut driver, &state);

        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Size(1))
        );
    }

    #[test]
    fn consecutive_events_use_current_selection_without_redraw() {
        let mut driver = driver();
        let mut state = State::default();
        render(&mut driver, &state);

        assert_eq!(
            driver.event(key(KeyCode::Right), &state),
            EventResult::Emit(Msg::Size(1))
        );
        state.size = 1;
        assert_eq!(
            driver.event(key(KeyCode::Char('l')), &state),
            EventResult::Emit(Msg::Size(2))
        );
        state.size = 2;
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 5, 2), &state),
            EventResult::Emit(Msg::Size(0))
        );
    }

    #[test]
    fn left_h_and_ctrl_p_walk_backward_wrapping() {
        let mut driver = driver();
        let mut state = State::default();
        render(&mut driver, &state);

        assert_eq!(
            driver.event(key(KeyCode::Left), &state),
            EventResult::Emit(Msg::Size(2))
        );
        state.size = 2;
        render(&mut driver, &state);
        assert_eq!(
            driver.event(key(KeyCode::Char('h')), &state),
            EventResult::Emit(Msg::Size(1))
        );
        state.size = 1;
        render(&mut driver, &state);
        assert_eq!(
            driver.event(
                key_with(
                    KeyCode::Char('p'),
                    Modifiers {
                        ctrl: true,
                        ..Modifiers::NONE
                    }
                ),
                &state
            ),
            EventResult::Emit(Msg::Size(0))
        );
    }

    /// Shift belongs to the app: Shift+Space is not this control's key.
    #[test]
    fn modified_commit_keys_pass_through() {
        let mut driver = driver();
        let state = State::default();
        render(&mut driver, &state);

        assert!(matches!(
            driver.event(
                key_with(
                    KeyCode::Char(' '),
                    Modifiers {
                        shift: true,
                        ..Modifiers::NONE
                    }
                ),
                &state
            ),
            EventResult::Ignored
        ));
    }

    #[test]
    fn a_click_advances_to_the_next_option() {
        let mut driver = driver();
        let state = State::default();
        render(&mut driver, &state);

        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 5, 2), &state),
            EventResult::Emit(Msg::Size(1))
        );
    }

    /// A press is the runtime's gesture, not the cycle's: the raw Down
    /// focuses and the Up on the same value advances. Right and Middle never
    /// advance. Rejects a handler that answers `Down(_)` or any `Click(_)`.
    #[test]
    fn a_primary_press_advances_and_other_buttons_do_not() {
        let mut driver = driver();
        let mut state = State {
            focus: FocusState::none(),
            ..State::default()
        };
        render(&mut driver, &state);

        let EventResult::Emit(Msg::Focus(focus)) =
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 5, 2), &state)
        else {
            panic!("a primary press should focus the cycle");
        };
        state.focus = focus;
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 5, 2), &state),
            EventResult::Emit(Msg::Size(1))
        );

        for button in [MouseButton::Right, MouseButton::Middle] {
            assert_eq!(
                driver.event(mouse(MouseKind::Down(button), 5, 2), &state),
                EventResult::Ignored,
                "{button:?} press"
            );
            assert_eq!(
                driver.event(mouse(MouseKind::Up(button), 5, 2), &state),
                EventResult::Ignored,
                "{button:?} release"
            );
        }
    }

    /// Disabledness is what the last frame declared: an app that disables a
    /// focused cycle has not disabled it until it renders again, for the
    /// keyboard and the pointer alike. After that render it is inert.
    /// Rejects reading disabledness fresh from state at event time.
    #[test]
    fn retained_disabledness_holds_until_the_next_render() {
        let mut driver = driver();
        let mut state = State {
            focus: FocusState::intent([ChildId::Static("size")]),
            ..State::default()
        };
        render(&mut driver, &state);
        state.disabled = true;

        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Size(1))
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 5, 2), &state),
            EventResult::Consumed
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 5, 2), &state),
            EventResult::Emit(Msg::Size(1))
        );

        render(&mut driver, &state);
        for event in [
            key(KeyCode::Enter),
            mouse(MouseKind::Down(MouseButton::Left), 5, 2),
            mouse(MouseKind::Up(MouseButton::Left), 5, 2),
        ] {
            assert_eq!(driver.event(event, &state), EventResult::Ignored);
        }
    }

    /// A ring has no ends, so a single option still answers: every step
    /// emits `on_change(0)`, as every press of a Button emits. Rejects a
    /// List-style "no move, no message" copied into the ring.
    #[test]
    fn a_single_option_cycle_emits_its_only_option() {
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("size"),
                Cycle::new(["Only"]).selection(|state: &State| state.size, Msg::Size),
                Rect::new(2, 2, 10, 1),
            );
        });

        for event in [key(KeyCode::Enter), key(KeyCode::Left)] {
            assert_eq!(driver.event(event, &state), EventResult::Emit(Msg::Size(0)));
        }
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 4, 2), &state);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 4, 2), &state),
            EventResult::Emit(Msg::Size(0))
        );
    }

    /// Hover fill, like the hand, says "a click here acts". An unbound cycle
    /// acts on nothing, so the pointer over it changes neither.
    #[test]
    fn an_unbound_cycle_under_the_pointer_paints_its_rest() {
        let mut driver = driver();
        let state = State::default();
        let declare = |ctx: &mut DeclareCtx<'_, State, Msg>| {
            ctx.component(
                ChildId::Static("size"),
                Cycle::new(SIZES),
                Rect::new(2, 2, 10, 1),
            );
        };
        driver.render(&state, declare);
        let rest = driver.cell(5, 2).bg;
        driver.event(mouse(MouseKind::Moved, 5, 2), &state);
        driver.render(&state, declare);

        assert_eq!(driver.cell(5, 2).bg, rest);
        assert_eq!(driver.ratcn.pointer_shape(), PointerShape::Default);
    }

    /// A themed Cycle paints the List's ordinary and focused backgrounds. Pinned
    /// on the widget, where focus is a plain argument.
    #[test]
    fn focus_lays_the_lists_focused_background_over_the_resting_field() {
        let area = Rect::new(0, 0, 12, 1);
        let theme = Theme::default_dark();
        let list = ListStyle::from_theme(&theme);

        let mut rest = Buffer::empty(area);
        CycleWidget::new("Medium")
            .themed(&theme)
            .render(area, &mut rest);
        assert_eq!(
            rest.cell((3, 0)).expect("cell").bg,
            list.background,
            "rest must use the List's ordinary field"
        );

        let mut focused = Buffer::empty(area);
        CycleWidget::new("Medium")
            .themed(&theme)
            .focused(true)
            .render(area, &mut focused);
        let cell = focused.cell((3, 0)).expect("cell");
        assert_eq!(
            cell.bg, list.focused_background,
            "focus must use the List's focused field"
        );
        assert_ne!(cell.fg, cell.bg, "the value must read on the fill");
    }

    #[test]
    fn a_themed_cycle_uses_the_lists_backgrounds_in_every_focus_state() {
        let theme = Theme::default_dark();
        let cycle = CycleStyle::from_theme(&theme);
        let list = ListStyle::from_theme(&theme);

        assert_eq!(
            cycle.background, list.background,
            "an idle cycle should have the same well as an idle list"
        );
        assert_eq!(
            cycle.foreground, list.foreground,
            "an idle cycle should dim its value like an ordinary list row"
        );
        assert_eq!(
            cycle.focused_background, list.focused_background,
            "focused cycles and lists should use the same emphasis"
        );
        assert_eq!(
            cycle.hovered_background, list.hovered_background,
            "hovered cycles and lists should use the same emphasis"
        );
    }

    /// The Cycle derives its colors from the theme itself rather than from
    /// `ListStyle`, and must land on exactly the List's colors in every
    /// shipped theme.
    #[test]
    fn a_themed_cycle_matches_the_list_in_every_theme() {
        for theme in [
            Theme::default_dark(),
            Theme::terminal(),
            Theme::catppuccin(),
            Theme::gruvbox(),
            Theme::nord(),
            Theme::tokyo_night(),
            Theme::solarized(),
        ] {
            let list = ListStyle::from_theme(&theme);
            assert_eq!(
                CycleStyle::from_theme(&theme),
                CycleStyle {
                    foreground: list.foreground,
                    background: list.background,
                    focused_foreground: theme.foreground,
                    focused_background: list.focused_background,
                    hovered_foreground: theme.foreground,
                    hovered_background: list.hovered_background,
                    disabled_foreground: list.disabled_foreground,
                    disabled_background: list.disabled_background,
                }
            );
        }
    }

    /// Disabled is the loudest state: no events, no traversal.
    #[test]
    fn a_disabled_cycle_is_inert() {
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("size"),
                Cycle::new(SIZES)
                    .disabled(true)
                    .selection(|s: &State| s.size, Msg::Size),
                Rect::new(2, 2, 10, 1),
            );
        });

        assert!(matches!(
            driver.event(key(KeyCode::Char(' ')), &state),
            EventResult::Ignored
        ));
        assert!(matches!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 5, 2), &state),
            EventResult::Ignored
        ));
        assert!(matches!(
            driver.event(key(KeyCode::Tab), &state),
            EventResult::Ignored
        ));
    }

    #[test]
    fn an_unbound_cycle_is_not_focusable_and_answers_nothing() {
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("size"),
                Cycle::new(SIZES),
                Rect::new(2, 2, 10, 1),
            );
        });

        assert!(matches!(
            driver.event(key(KeyCode::Tab), &state),
            EventResult::Ignored
        ));
        assert!(matches!(
            driver.event(key(KeyCode::Char(' ')), &state),
            EventResult::Ignored
        ));
    }

    /// A right-aligned Cycle hugs the right edge of the area it is declared
    /// on — paint and hit target together: the value's columns answer, the
    /// empty columns to their left do not.
    #[test]
    fn a_right_aligned_cycle_answers_at_the_right_edge() {
        let mut driver = driver();
        let state = State::default();
        // Declared 20 wide at x=2; "Small" has one padded column on each side,
        // so its control occupies x 15..22.
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("size"),
                Cycle::new(SIZES)
                    .selection(|s: &State| s.size, Msg::Size)
                    .align(Alignment::Right),
                Rect::new(2, 2, 20, 1),
            );
        });

        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 21, 2), &state),
            EventResult::Emit(Msg::Size(1)),
            "the value's own columns must answer"
        );
        assert!(
            matches!(
                driver.event(mouse(MouseKind::Click(MouseButton::Left), 5, 2), &state),
                EventResult::Ignored
            ),
            "the empty columns left of the value must not"
        );
    }

    /// The component measures the columns that fit every option as painted —
    /// padding and markers included — so a layout reserved from it never
    /// truncates and never shifts as the value cycles.
    #[test]
    fn the_component_measures_its_widest_option_with_its_padding_and_markers() {
        let cycle: Cycle<State, Msg> =
            Cycle::new(SIZES).selection(|state: &State| state.size, Msg::Size);
        assert_eq!(
            cycle.width(),
            10,
            "\"Medium\" is the widest option, plus a column and a marker either side"
        );
        assert_eq!(cycle.measure(), Size::new(10, 1));
        let bare: Cycle<State, Msg> = Cycle::new(SIZES).markers("", "");
        assert_eq!(bare.width(), 8, "without markers, the padding alone");

        let medium = State {
            size: 1,
            ..State::default()
        };
        let measured = Rect::new(0, 0, cycle.measure().width, 1);
        assert_eq!(
            cycle.value_area(measured, &medium),
            measured,
            "the widest value paints its padding within the measured area"
        );
    }

    #[test]
    fn a_cycle_pads_its_current_value_inside_its_markers() {
        let cycle: Cycle<State, Msg> = Cycle::new(SIZES)
            .selection(|state: &State| state.size, Msg::Size)
            .align(Alignment::Right);
        let medium = State {
            size: 1,
            ..State::default()
        };

        assert_eq!(
            cycle.value_area(Rect::new(2, 2, 20, 1), &medium),
            Rect::new(12, 2, 10, 1),
            "a six-column value receives a field column and a marker on either side"
        );
    }

    /// The markers are what tell a cycle from a button, so they are there
    /// unless asked away, and they hold the edges of the field.
    #[test]
    fn a_cycle_shows_its_markers_by_default_and_paints_bare_without_them() {
        let paint = |widget: CycleWidget<'_>| {
            let area = Rect::new(0, 0, 9, 1);
            let mut buffer = Buffer::empty(area);
            widget.render(area, &mut buffer);
            (0..9)
                .map(|x| buffer.cell((x, 0)).expect("cell").symbol().to_owned())
                .collect::<String>()
        };
        assert_eq!(paint(CycleWidget::new("Small")), "< Small >");
        assert_eq!(
            paint(CycleWidget::new("Small").markers("‹", "›")),
            "‹ Small ›"
        );
        assert_eq!(
            paint(CycleWidget::new("Small").markers("", "")),
            "  Small  "
        );
    }

    /// Too narrow for its markers, a Cycle paints the value alone, and a
    /// click where the `<` would be steps forward like any other.
    #[test]
    fn a_cycle_too_narrow_for_its_markers_drops_them_for_paint_and_clicks_alike() {
        let mut driver = driver();
        let state = State {
            size: 1,
            ..State::default()
        };
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("size"),
                Cycle::new(SIZES).selection(|state: &State| state.size, Msg::Size),
                Rect::new(2, 2, 3, 1),
            );
        });
        assert_eq!(driver.row(2).trim(), "Med");
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 2, 2), &state),
            EventResult::Emit(Msg::Size(2))
        );
    }

    /// The widget measures what it paints, so a layout can size a cycle to
    /// the value it shows rather than its widest option.
    #[test]
    fn a_cycle_widget_measures_its_value_padding_and_markers() {
        assert_eq!(CycleWidget::new("Small").width(), 9);
        assert_eq!(CycleWidget::new("Small").markers("", "").width(), 7);
        assert_eq!(CycleWidget::new("Small").markers("‹‹", "››").width(), 11);
    }

    #[test]
    fn clicks_follow_the_painted_marker_after_clipping_or_a_selection_change() {
        for (frame, selection, text, expected) in [
            // The `<` is off the left edge, so the first cell shown advances.
            (Rect::new(2, 0, 8, 1), 1, "Medium >", 2),
            (Rect::new(0, 0, 3, 1), 1, "< M", 0),
            // The next selection is shorter, but the old marker is still visible.
            (Rect::new(0, 0, 10, 1), 0, "< Medium >", 2),
        ] {
            let mut ui = Ratcn::new();
            let mut buf = Buffer::empty(frame);
            ui.render_into(&mut buf, frame, &1, &Theme::default_dark(), |ctx| {
                let cycle = Cycle::new(["A", "Medium", "C"])
                    .align(Alignment::Right)
                    .selection(|index: &usize| *index, |index| index);
                ctx.modal("cycle", cycle, Rect::new(0, 0, 10, 1));
            });
            assert_eq!(
                buf.content
                    .iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect::<String>(),
                text
            );
            let click = mouse(MouseKind::Click(MouseButton::Left), frame.x, 0);
            assert_eq!(
                ui.handle_event(click, &selection),
                EventResult::Emit(expected)
            );
        }
    }

    /// The previous marker steps back, so the markers work as well as tell.
    #[test]
    fn a_click_on_the_previous_marker_steps_back_and_anywhere_else_forward() {
        let mut driver = driver();
        let state = State {
            size: 1,
            ..State::default()
        };
        render(&mut driver, &state);
        // "< Medium >" at x = 2: the `<` is column 2, the `>` column 11.
        let click = |column| mouse(MouseKind::Click(MouseButton::Left), column, 2);
        assert_eq!(
            driver.event(click(2), &state),
            EventResult::Emit(Msg::Size(0))
        );
        assert_eq!(
            driver.event(click(6), &state),
            EventResult::Emit(Msg::Size(2))
        );
        assert_eq!(
            driver.event(click(11), &state),
            EventResult::Emit(Msg::Size(2))
        );
    }

    /// A stored index that outlived its options list clamps to the last
    /// option instead of panicking: stepping forward from it wraps to the
    /// first, which only the clamped position gives.
    #[test]
    fn an_out_of_range_selection_clamps_to_the_last_option() {
        let mut driver = driver();
        let state = State {
            size: 9,
            ..State::default()
        };
        render(&mut driver, &state);

        assert_eq!(
            driver.event(key(KeyCode::Right), &state),
            EventResult::Emit(Msg::Size(0))
        );
    }

    /// A Cycle with no options declares, paints nothing, and answers nothing —
    /// there is no index to show and nothing to advance.
    #[test]
    fn a_cycle_with_no_options_is_inert() {
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("size"),
                Cycle::new(Vec::<String>::new()).selection(|s: &State| s.size, Msg::Size),
                Rect::new(2, 2, 10, 1),
            );
        });

        assert!(matches!(
            driver.event(key(KeyCode::Tab), &state),
            EventResult::Ignored
        ));
        assert!(matches!(
            driver.event(key(KeyCode::Char(' ')), &state),
            EventResult::Ignored
        ));
    }

    /// Colors come from whichever of `themed` and `style` was called last, as
    /// on every other widget: a later theme is not silently outranked by an
    /// earlier style, and a later style is not by an earlier theme.
    #[test]
    fn the_last_of_themed_and_style_wins() {
        let theme = Theme::default_dark();
        let area = Rect::new(0, 0, 10, 1);
        let paint = |widget: CycleWidget<'_>| {
            let mut buffer = Buffer::empty(area);
            widget.focused(true).render(area, &mut buffer);
            buffer
        };
        let themed = paint(CycleWidget::new("Medium").themed(&theme));
        let styled = paint(CycleWidget::new("Medium").style(CycleStyle::fallback()));
        assert_ne!(
            themed, styled,
            "the theme and the fallback must paint apart"
        );

        assert_eq!(
            paint(
                CycleWidget::new("Medium")
                    .style(CycleStyle::fallback())
                    .themed(&theme)
            ),
            themed,
            "a later themed() replaces an earlier style()"
        );
        assert_eq!(
            paint(
                CycleWidget::new("Medium")
                    .themed(&theme)
                    .style(CycleStyle::fallback())
            ),
            styled,
            "a later style() replaces an earlier themed()"
        );
    }

    /// Off its resting fill, a disabled Cycle shows it is one by its well.
    #[test]
    fn a_disabled_cycle_paints_its_own_fill() {
        let style = CycleStyle::from_theme(&Theme::default_dark());
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 1));
        CycleWidget::new("Medium")
            .style(style)
            .disabled(true)
            .render(buf.area, &mut buf);
        for cell in &buf.content {
            assert_eq!(cell.bg, style.disabled_background);
            assert_ne!(cell.bg, style.background);
        }
    }
}
