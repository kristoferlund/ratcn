//! A bounded integer control with keyboard steps and pointer capture.

use std::{fmt, ops::RangeInclusive};

use ratatui::{buffer::Buffer, layout::Rect, style::Style, widgets::Widget};

use crate::{
    Theme,
    geometry::fixed_height,
    linear_nav::{self, Axis},
    runtime::{
        Component, DeclareCtx, DragOptions, DragPhase, Event, EventCtx, EventResult, KeyCode,
        PaintCtx, PointerShape, ScopeOptions, Step,
    },
    theme::resolve_style,
};

/// Track and thumb colors. The unfilled track is a thin line, the filled
/// track a heavy one, so the value remains legible without color.
#[derive(Debug, Clone, Copy)]
pub struct SliderStyle {
    /// Track after the thumb.
    pub track: Style,
    /// Track before the thumb.
    pub fill: Style,
    /// Resting thumb.
    pub thumb: Style,
    /// Thumb during keyboard or pointer interaction.
    pub active: Style,
    /// Unavailable control.
    pub disabled: Style,
}
impl SliderStyle {
    /// Use the theme's primary color for the fill and thumb.
    #[must_use]
    pub fn from_theme(t: &Theme) -> Self {
        let track = Style::default().fg(t.border);
        Self {
            track,
            fill: track.fg(t.primary),
            thumb: track.fg(t.foreground),
            active: track.fg(t.primary),
            disabled: track.fg(t.muted_foreground),
        }
    }
}

// Differences can span the whole signed range, and products include a cell
// count. Widen before subtracting. The final stop is always the upper bound.
#[derive(Clone, Copy, Debug)]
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
        (self.min + index * self.step).clamp(self.min, self.max)
    }
}

/// A one-row Ratatui slider. Values outside the range paint at the nearest
/// endpoint. A reversed or single-value range paints as a disabled track.
#[derive(Clone, Copy, Debug)]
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
            style: SliderStyle::from_theme(&Theme::default_dark()),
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
    /// Replace the default dark style.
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
        for x in 0..track.width {
            let (symbol, style) = match x.cmp(&thumb) {
                std::cmp::Ordering::Less => ("━", self.style.fill),
                std::cmp::Ordering::Greater => ("─", self.style.track),
                std::cmp::Ordering::Equal if !disabled && (self.focused || self.hovered) => {
                    ("●", self.style.active)
                }
                std::cmp::Ordering::Equal => ("○", self.style.thumb),
            };
            if let Some(cell) = buf.cell_mut((track.x + x, track.y)) {
                cell.set_symbol(symbol).set_style(if disabled {
                    self.style.disabled
                } else {
                    style
                });
            }
        }
    }
}

type Binding<S, M> = (Box<dyn Fn(&S) -> i32>, Box<dyn Fn(i32) -> M>);
type StyleFn = Box<dyn Fn(&Theme) -> SliderStyle>;

/// A controlled integer slider. Use the smallest useful unit (e.g. cents).
/// Left/Right step, Page Up/Down add/subtract ten steps, Home/End reach
/// the endpoints. Click to set or drag to scrub, even beyond the track.
///
/// ```
/// use ratcn::Slider;
/// # struct State { discount: i32 }
/// # enum Msg { Discount(i32) }
/// let slider = Slider::new(0..=50).step(5)
///     .value(|s: &State| s.discount, Msg::Discount);
/// ```
pub struct Slider<S, M> {
    range: RangeInclusive<i32>,
    step: u32,
    binding: Option<Binding<S, M>>,
    style: Option<StyleFn>,
    disabled: bool,
}
impl<S, M> fmt::Debug for Slider<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Slider")
            .field("range", &self.range)
            .field("step", &self.step)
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
            .hovered(ctx.hovered() || ctx.pointer_captured())
            .disabled(!self.active())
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
                        if position.x == area.x + scale.position(current, area.width) {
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
                        KeyCode::PageUp => scale.advance(current, Step::Forward, 10),
                        KeyCode::PageDown => scale.advance(current, Step::Backward, 10),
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
        runtime::{Modifiers, MouseButton, MouseKind},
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
}
