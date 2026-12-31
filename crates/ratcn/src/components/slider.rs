//! A bounded whole-number control: a horizontal track with a thumb at the
//! current value. Left and Right step, Page Up and Page Down jump, Home and
//! End reach the ends, and a click or drag sets the value under the pointer.
//!
//! ```text
//! ━━━━━━━━━○──────────────
//! ```
//!
//! The track fills the row it is given. Before the thumb it is a heavy line
//! in the theme's primary; after it, a thin line in the border color, so the
//! value stays legible without color. The thumb rests hollow and fills in
//! while focused or under the pointer, changing shade further for hover and
//! drag; disabled dims the whole track.
//!
//! Values are `i32` only. A decimal setting slides over a scaled range, such
//! as cents or `0..=100`, and converts in the app.

use std::{fmt, ops::RangeInclusive};

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
    widgets::Widget,
};

use crate::{
    Theme,
    color::{away_from, blendable, disabled_well, state_colors},
    geometry::fixed_height,
    linear_nav::{self, Axis},
    runtime::{
        Component, DeclareCtx, DragOptions, DragPhase, Event, EventCtx, EventResult, KeyCode,
        PaintCtx, PointerShape, ScopeOptions, Step,
    },
    theme::resolve_style,
};

/// A slider's colors.
///
/// The filled track before the thumb is a heavy line in
/// [`fill`](Self::fill), the track after it a thin line in
/// [`track`](Self::track), so the value remains legible without color. The
/// thumb has one color per state, with hover beating focus. Disabled dims
/// the whole control and wins over both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliderStyle {
    /// Track after the thumb.
    pub track: Color,
    /// Track before the thumb.
    pub fill: Color,
    /// Thumb at rest.
    pub thumb: Color,
    /// Thumb while focused.
    pub focused_thumb: Color,
    /// Thumb while hovered or dragged.
    pub hovered_thumb: Color,
    /// Track and thumb color while disabled.
    pub disabled_foreground: Color,
}

impl SliderStyle {
    /// The no-theme starting point: plain ANSI colors that render on any
    /// terminal.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            track: Color::DarkGray,
            fill: Color::Cyan,
            thumb: Color::Reset,
            focused_thumb: Color::Cyan,
            hovered_thumb: Color::Reset,
            disabled_foreground: Color::DarkGray,
        }
    }

    /// Colors derived from a theme: the theme's primary for the fill, its
    /// border for the track, and the primary stepped away from itself for
    /// the focused thumb and further for the hovered one.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let [focused, hovered] = state_colors(
            theme.primary_foreground,
            theme.primary,
            away_from(theme.background),
        );
        let (disabled_foreground, _) = disabled_well(
            theme.muted_foreground,
            theme.field,
            blendable(theme.surface, theme.background),
        );
        Self {
            track: theme.border,
            fill: theme.primary,
            thumb: theme.foreground,
            focused_thumb: focused.1,
            hovered_thumb: hovered.1,
            disabled_foreground,
        }
    }

    /// One paint pass's colors (see [`Self::from_theme`]). Disabled wins over
    /// hover, which wins over focus, which wins over rest.
    const fn resolve(self, focused: bool, hovered: bool, disabled: bool) -> ResolvedSliderStyle {
        if disabled {
            return ResolvedSliderStyle {
                track: self.disabled_foreground,
                fill: self.disabled_foreground,
                thumb: self.disabled_foreground,
            };
        }
        let thumb = if hovered {
            self.hovered_thumb
        } else if focused {
            self.focused_thumb
        } else {
            self.thumb
        };
        ResolvedSliderStyle {
            track: self.track,
            fill: self.fill,
            thumb,
        }
    }
}

/// The three colors one paint pass uses.
struct ResolvedSliderStyle {
    track: Color,
    fill: Color,
    thumb: Color,
}

// Differences can span the whole signed range, and products include a cell
// count. Widen before subtracting. The final stop is always the upper bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Scale {
    min: i64,
    max: i64,
    step: i64,
}

impl Scale {
    fn new(range: RangeInclusive<i32>) -> Self {
        let (min, max) = range.into_inner();
        Self {
            min: i64::from(min),
            max: i64::from(max.max(min)),
            step: 1,
        }
    }

    fn position(self, value: i32, width: u16) -> u16 {
        let value = i64::from(value).clamp(self.min, self.max);
        let span = (self.max - self.min).max(1);
        let last = i64::from(width.saturating_sub(1));
        u16::try_from(((value - self.min) * last + span / 2) / span).expect("position fits track")
    }

    fn at(self, x: u16, width: u16) -> i64 {
        let last = i64::from(width.saturating_sub(1)).max(1);
        // Compare the two adjacent stops in scaled units: rounding the raw
        // value first would move the threshold for short final intervals.
        let scaled = i64::from(x).min(last) * (self.max - self.min);
        let lower = scaled / (last * self.step) * self.step;
        let upper = (lower + self.step).min(self.max - self.min);
        self.min
            + if 2 * scaled < (lower + upper) * last {
                lower
            } else {
                upper
            }
    }

    fn advance(self, value: i32, step: Step, count: i64) -> i64 {
        let relative = i64::from(value).clamp(self.min, self.max) - self.min;
        let index = match step {
            Step::Forward => relative / self.step + count,
            Step::Backward => (relative + self.step - 1) / self.step - count,
        };
        // A caller can set both the page count and step to u32::MAX.
        self.min
            .saturating_add(index.saturating_mul(self.step))
            .clamp(self.min, self.max)
    }
}

/// A one-row Ratatui slider. Values outside the range paint at the nearest
/// endpoint. A reversed or single-value range paints as a disabled track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct SliderWidget {
    scale: Scale,
    value: i32,
    focused: bool,
    hovered: bool,
    disabled: bool,
    style: SliderStyle,
}

impl SliderWidget {
    /// Fill the available width with the track.
    pub fn new(range: RangeInclusive<i32>, value: i32) -> Self {
        Self {
            scale: Scale::new(range),
            value,
            focused: false,
            hovered: false,
            disabled: false,
            style: SliderStyle::fallback(),
        }
    }

    /// Use the focused thumb.
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Highlight a pointer over the track.
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// Dim the control.
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Take track and thumb colors from a theme.
    pub fn themed(self, theme: &Theme) -> Self {
        self.style(SliderStyle::from_theme(theme))
    }

    /// Supply exact colors.
    pub const fn style(mut self, style: SliderStyle) -> Self {
        self.style = style;
        self
    }
}

impl Widget for SliderWidget {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let track = fixed_height(area, 1);
        if track.is_empty() {
            return;
        }
        let thumb = self.scale.position(self.value, track.width);
        let disabled = self.disabled || self.scale.min == self.scale.max;
        let colors = self.style.resolve(self.focused, self.hovered, disabled);
        let active = !disabled && (self.focused || self.hovered);
        for x in 0..track.width {
            let (symbol, color) = match x.cmp(&thumb) {
                std::cmp::Ordering::Less => ("━", colors.fill),
                std::cmp::Ordering::Greater => ("─", colors.track),
                std::cmp::Ordering::Equal => (if active { "●" } else { "○" }, colors.thumb),
            };
            if let Some(cell) = buf.cell_mut((track.x.saturating_add(x), track.y)) {
                cell.set_symbol(symbol)
                    .set_style(Style::default().fg(color));
            }
        }
    }
}

type Binding<S, M> = (Box<dyn Fn(&S) -> i32>, Box<dyn Fn(i32) -> M>);
type StyleFn = Box<dyn Fn(&Theme) -> SliderStyle>;

/// A controlled whole-number slider; there are no fractional values. For a
/// decimal setting, use a scaled range such as cents or `0..=100`.
///
/// <kbd>Left</kbd>/<kbd>h</kbd> and <kbd>Right</kbd>/<kbd>l</kbd> step, as do
/// <kbd>Ctrl+P</kbd> and <kbd>Ctrl+N</kbd>. <kbd>Page Up</kbd> and
/// <kbd>Page Down</kbd> move ten steps by default, and <kbd>Home</kbd> and
/// <kbd>End</kbd> reach the endpoints. A click sets the nearest stop; a drag
/// scrubs, even beyond the track. Up and Down belong to the app.
///
/// The value lives in app state and arrives through [`value`](Self::value);
/// without that binding the Slider paints at its minimum but is not focusable
/// and answers no events.
///
/// ```
/// use ratcn::Slider;
/// # struct State { volume: i32 }
/// # enum Msg { Volume(i32) }
/// let slider = Slider::new(0..=100)
///     .step(5)
///     .value(|state: &State| state.volume, Msg::Volume);
/// ```
pub struct Slider<S, M> {
    range: RangeInclusive<i32>,
    step: u32,
    page_step: u32,
    binding: Option<Binding<S, M>>,
    style: Option<StyleFn>,
    disabled: bool,
}

impl<S, M> fmt::Debug for Slider<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Slider")
            .field("range", &self.range)
            .field("step", &self.step)
            .field("page_step", &self.page_step)
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl<S, M> Slider<S, M> {
    /// An unbound slider rests at its minimum and takes no input.
    #[must_use]
    pub fn new(range: RangeInclusive<i32>) -> Self {
        Self {
            range,
            step: 1,
            page_step: 10,
            binding: None,
            style: None,
            disabled: false,
        }
    }

    /// Bind the current value and message emitted for each change.
    #[must_use]
    pub fn value(
        mut self,
        read: impl Fn(&S) -> i32 + 'static,
        on_change: impl Fn(i32) -> M + 'static,
    ) -> Self {
        self.binding = Some((Box::new(read), Box::new(on_change)));
        self
    }

    /// Snap to multiples of this distance from the minimum. Zero means one.
    /// The maximum remains reachable even when the last step is shorter.
    #[must_use]
    pub fn step(mut self, step: u32) -> Self {
        self.step = step.max(1);
        self
    }

    /// Number of ordinary steps per Page Up or Page Down (default ten).
    /// Zero means one. The final short step still counts as a step.
    #[must_use]
    pub fn page_step(mut self, steps: u32) -> Self {
        self.page_step = steps.max(1);
        self
    }

    /// Skip traversal and ignore events.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Resolve colors at paint time.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> SliderStyle + 'static) -> Self {
        self.style = Some(Box::new(style));
        self
    }

    fn active(&self) -> bool {
        !self.disabled && self.binding.is_some() && self.range.start() < self.range.end()
    }
}

impl<S, M> Component<S, M> for Slider<S, M> {
    fn scope_options(&self, _: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(self.active())
    }

    fn interaction_area(&self, area: Rect, _: &S) -> Rect {
        fixed_height(area, 1)
    }

    fn declare(&mut self, _: &mut DeclareCtx<'_, S, M>) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let area = ctx.area();
        let value = self
            .binding
            .as_ref()
            .map_or(*self.range.start(), |(read, _)| read(ctx.state()));
        let widget = SliderWidget::new(self.range.clone(), value)
            .focused(ctx.focused())
            .hovered(self.active() && area.width > 1 && (ctx.hovered() || ctx.pointer_captured()))
            .disabled(self.disabled)
            .style(resolve_style(
                self.style.as_deref(),
                ctx.theme,
                SliderStyle::from_theme,
            ));
        if self.active() && area.width > 1 {
            if ctx.pointer_captured() {
                ctx.set_pointer_shape(PointerShape::Grabbing);
            } else if ctx.hovered() {
                ctx.set_pointer_shape(PointerShape::Grab);
            }
        }
        ctx.widget(widget, area);
    }

    fn handle_event(&mut self, event: &Event, state: &S, ctx: &mut EventCtx<'_>) -> EventResult<M> {
        if !self.active() {
            return EventResult::Ignored;
        }
        let Some((read, emit)) = &self.binding else {
            return EventResult::Ignored;
        };
        let current = read(state);
        let mut scale = Scale::new(self.range.clone());
        scale.step = i64::from(self.step);
        let area = ctx.area();
        let next = match event {
            Event::Mouse(mouse) => {
                match ctx.drag(mouse, DragOptions::default().start_if(area.width > 1)) {
                    // Let the runtime move focus on Down. A stationary click
                    // commits at release; a drag streams changes in between.
                    DragPhase::Down | DragPhase::Ignored => return EventResult::Ignored,
                    DragPhase::Moved { position, .. } | DragPhase::Ended { position, .. } => {
                        if area.width < 2 {
                            return EventResult::Consumed;
                        }
                        let x = position.x.saturating_sub(area.x).min(area.width - 1);
                        // Many values can share a cell. Touching the current
                        // thumb must not quantize a precise keyboard value.
                        if position.x == area.x.saturating_add(scale.position(current, area.width))
                        {
                            return EventResult::Consumed;
                        }
                        scale.at(x, area.width)
                    }
                }
            }
            Event::Key(key) => {
                if let Some(step) = linear_nav::step_key(*key, Axis::Horizontal) {
                    scale.advance(current, step, 1)
                } else if key.modifiers.any() {
                    return EventResult::Ignored;
                } else {
                    match key.code {
                        KeyCode::Home => scale.min,
                        KeyCode::End => scale.max,
                        KeyCode::PageUp => {
                            scale.advance(current, Step::Forward, self.page_step.into())
                        }
                        KeyCode::PageDown => {
                            scale.advance(current, Step::Backward, self.page_step.into())
                        }
                        _ => return EventResult::Ignored,
                    }
                }
            }
            _ => return EventResult::Ignored,
        };
        if next == i64::from(current) {
            EventResult::Consumed
        } else {
            EventResult::Emit(emit(i32::try_from(next).expect("bounded slider value")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        runtime::{FocusState, Modifiers, MouseButton, MouseKind, Ratcn},
        test_support::{Driver, key, key_with, mouse},
    };

    fn draw(c: &mut DeclareCtx<'_, i32, i32>) {
        c.component(
            "s",
            Slider::new(-5..=6).step(4).value(|s: &i32| *s, |v| v),
            Rect::new(3, 1, 12, 2),
        );
    }

    #[test]
    fn paging_counts_stops_including_the_short_last_one_and_cannot_overflow() {
        let mut d = Driver::new(16, 1);
        for (step, page, expected) in [(3, 2, 6), (u32::MAX, u32::MAX, 10)] {
            d.render(&0, |c| {
                c.component(
                    "s",
                    Slider::new(0..=10)
                        .step(step)
                        .page_step(page)
                        .value(|v: &i32| *v, |v| v),
                    c.area(),
                );
            });
            assert_eq!(
                d.event(key(KeyCode::PageUp), &0),
                EventResult::Emit(expected)
            );
            assert_eq!(
                d.event(key(KeyCode::PageDown), &10),
                EventResult::Emit(if step == 3 { 6 } else { 0 })
            );
        }
    }

    #[test]
    fn unbound_control_rests_and_hover_wins_over_focus_until_disabled() {
        let mut d: Driver<(), ()> = Driver::new(7, 1);
        let style = SliderStyle::fallback();
        d.render(&(), |c| {
            c.component("s", Slider::new(0..=5).style(move |_| style), c.area());
        });
        assert_eq!(d.cell(0, 0).fg, style.thumb);
        assert_eq!(d.event(key(KeyCode::Right), &()), EventResult::Ignored);
        let area = Rect::new(0, 0, 7, 1);
        let mut buf = Buffer::empty(area);
        let widget = SliderWidget::new(0..=5, 0).focused(true);
        widget.render(area, &mut buf);
        assert_eq!(buf[(0, 0)].fg, style.focused_thumb);
        widget.hovered(true).render(area, &mut buf);
        assert_eq!(buf[(0, 0)].fg, style.hovered_thumb);
        widget.hovered(true).disabled(true).render(area, &mut buf);
        assert_eq!(buf[(0, 0)].fg, style.disabled_foreground);
        let theme = Theme::nord();
        assert_eq!(widget.themed(&theme).style, SliderStyle::from_theme(&theme));
    }

    #[test]
    fn partial_last_step_is_reversible_and_edits_compose() {
        let mut d = Driver::new(20, 4);
        d.render(&-5, draw);
        for (start, code, end) in [
            (-5, KeyCode::Right, -1),
            (-1, KeyCode::Char('l'), 3),
            (3, KeyCode::Right, 6),
            (6, KeyCode::Left, 3),
            (2, KeyCode::Left, -1),
            (-1, KeyCode::End, 6),
        ] {
            assert_eq!(d.event(key(code), &start), EventResult::Emit(end));
        }
        assert_eq!(d.event(key(KeyCode::Right), &6), EventResult::Consumed);
        assert_eq!(
            d.event(
                key_with(
                    KeyCode::Left,
                    Modifiers {
                        alt: true,
                        ..Modifiers::NONE
                    }
                ),
                &6
            ),
            EventResult::Ignored
        );
    }

    #[test]
    fn captured_drag_clamps_outside_and_ends_on_release() {
        let mut d = Driver::new(20, 4);
        d.render(&-5, draw);
        let left = MouseButton::Left;
        d.event(mouse(MouseKind::Down(left), 3, 1), &-5);
        d.render(&-5, draw);
        assert_eq!(
            d.event(mouse(MouseKind::Drag(left), 19, 3), &-5),
            EventResult::Emit(6)
        );
        assert_eq!(
            d.event(mouse(MouseKind::Up(left), 0, 0), &6),
            EventResult::Emit(-5)
        );
        assert!(
            !matches!(
                d.event(mouse(MouseKind::Drag(left), 12, 1), &-5),
                EventResult::Emit(_)
            ),
            "motion after release must not change the value"
        );
    }

    #[test]
    fn clicks_snap_only_inside_the_track() {
        let mut d = Driver::new(20, 4);
        d.render(&-5, draw);
        for row in [2, 1] {
            d.event(mouse(MouseKind::Down(MouseButton::Left), 8, row), &-5);
            let result = d.event(mouse(MouseKind::Up(MouseButton::Left), 8, row), &-5);
            assert_eq!(
                result,
                if row == 1 {
                    EventResult::Emit(-1)
                } else {
                    EventResult::Ignored
                }
            );
        }
    }

    #[test]
    fn all_stops_survive_a_round_trip_when_there_are_enough_cells() {
        for step in 1..=15 {
            let mut scale = Scale::new(-7..=8);
            scale.step = step;
            for value in -7..=8 {
                if value == 8 || i64::from(value + 7) % step == 0 {
                    assert_eq!(scale.at(scale.position(value, 16), 16), i64::from(value));
                }
            }
        }
        let full = Scale::new(i32::MIN..=i32::MAX);
        assert_eq!(full.at(u16::MAX - 1, u16::MAX), i64::from(i32::MAX));
        assert_eq!(full.position(i32::MAX, u16::MAX), u16::MAX - 1);
    }

    #[test]
    fn narrow_track_preserves_fine_edits_but_dragging_past_it_reaches_the_limit() {
        let mut d = Driver::new(8, 3);
        d.render(&99, |c| {
            c.component(
                "dense",
                Slider::new(0..=100).value(|v: &i32| *v, |v| v),
                Rect::new(2, 1, 3, 1),
            );
        });
        let left = MouseButton::Left;
        d.event(mouse(MouseKind::Down(left), 4, 1), &99);
        assert!(!matches!(
            d.event(mouse(MouseKind::Up(left), 4, 1), &99),
            EventResult::Emit(_)
        ));
        d.event(mouse(MouseKind::Down(left), 4, 1), &99);
        assert_eq!(
            d.event(mouse(MouseKind::Drag(left), 7, 1), &99),
            EventResult::Emit(100)
        );
    }

    #[test]
    fn snapping_picks_a_nearest_stop_even_with_a_short_final_interval() {
        // Independent oracle: compare distances to every legal stop instead of
        // rounding to a step and then clamping (wrong near the short interval).
        for width in 2..40 {
            for step in 1..=24 {
                let mut scale = Scale::new(-8..=11);
                scale.step = step;
                for x in 0..width {
                    let distance =
                        |v: i64| ((v + 8) * i64::from(width - 1) - 19 * i64::from(x)).abs();
                    let nearest = (-8..=11)
                        .filter(|v| *v == 11 || (v + 8) % step == 0)
                        .map(distance)
                        .min()
                        .unwrap();
                    assert_eq!(distance(scale.at(x, width)), nearest);
                }
            }
        }
    }

    #[test]
    fn a_single_value_does_not_take_focus_or_change() {
        let mut d = Driver::new(6, 1);
        d.render(&7, |c| {
            c.component("s", Slider::new(7..=7).value(|v: &i32| *v, |v| v), c.area());
        });
        assert_eq!(d.event(key(KeyCode::Right), &7), EventResult::Ignored);
    }

    #[test]
    fn widget_marks_the_exact_endpoints_even_in_small_allocations() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 7, 3));
        for width in 0..=5 {
            SliderWidget::new(-5..=6, 6)
                .focused(true)
                .render(Rect::new(1, 1, width, 2), &mut buf);
            if width > 0 {
                assert_eq!(buf[(width, 1)].symbol(), "●");
            }
        }
        assert_eq!(buf[(1, 2)].symbol(), " ");
        assert_eq!(buf[(6, 1)].symbol(), " ");
    }

    #[derive(Default)]
    struct State {
        focus: FocusState,
        value: i32,
        disabled: bool,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Focus(FocusState),
        Value(i32),
    }

    fn focus_driver() -> Driver<State, Msg> {
        Driver::with(
            Ratcn::new().focus(|state: &State| &state.focus, Msg::Focus),
            20,
            4,
        )
    }

    /// Disabled is the loudest state: no events, no traversal.
    #[test]
    fn a_disabled_slider_is_inert() {
        let mut driver = focus_driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                "volume",
                Slider::new(0..=10)
                    .disabled(true)
                    .value(|s: &State| s.value, Msg::Value),
                Rect::new(2, 1, 12, 1),
            );
        });

        for event in [
            key(KeyCode::Right),
            key(KeyCode::End),
            mouse(MouseKind::Down(MouseButton::Left), 10, 1),
            mouse(MouseKind::Up(MouseButton::Left), 10, 1),
            key(KeyCode::Tab),
        ] {
            assert_eq!(driver.event(event, &state), EventResult::Ignored);
        }
    }

    /// Tab and Shift+Tab walk past a disabled slider in both directions, so a
    /// settings column with one locked row still traverses as one list.
    #[test]
    fn traversal_skips_a_disabled_slider_both_ways() {
        let mut driver = focus_driver();
        let mut state = State {
            disabled: true,
            ..State::default()
        };
        let render = |driver: &mut Driver<State, Msg>, state: &State| {
            driver.render(state, |ctx| {
                for (id, row) in [("a", 0), ("b", 1), ("c", 2)] {
                    ctx.component(
                        id,
                        Slider::new(0..=10)
                            .disabled(id == "b" && state.disabled)
                            .value(|s: &State| s.value, Msg::Value),
                        Rect::new(0, row, 12, 1),
                    );
                }
            });
        };

        state.focus = FocusState::intent(["a"]);
        render(&mut driver, &state);
        assert_eq!(
            driver.event(key(KeyCode::Tab), &state),
            EventResult::Emit(Msg::Focus(FocusState::intent(["c"])))
        );
        state.focus = FocusState::intent(["c"]);
        render(&mut driver, &state);
        assert_eq!(
            driver.event(key(KeyCode::BackTab), &state),
            EventResult::Emit(Msg::Focus(FocusState::intent(["a"])))
        );
    }

    /// Up and Down are not the slider's keys: they bubble to the app, which
    /// may use them to move between rows.
    #[test]
    fn vertical_keys_pass_through() {
        let mut driver = focus_driver();
        let state = State {
            focus: FocusState::intent(["volume"]),
            value: 5,
            ..State::default()
        };
        driver.render(&state, |ctx| {
            ctx.component(
                "volume",
                Slider::new(0..=10).value(|s: &State| s.value, Msg::Value),
                Rect::new(2, 1, 12, 1),
            );
        });

        for code in [
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Char('j'),
            KeyCode::Char('k'),
        ] {
            assert_eq!(driver.event(key(code), &state), EventResult::Ignored);
        }
        assert_eq!(
            driver.event(key(KeyCode::Right), &state),
            EventResult::Emit(Msg::Value(6)),
            "the slider is focused, so the ignored keys were its to refuse"
        );
    }
}
