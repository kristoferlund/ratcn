//! A labeled boolean control: the marker on the left, the label on the right.
//!
//! ```text
//! ■ Vim bindings
//! ```
//!
//! The whole row is one hit target — a click on the label checks the box just
//! as a click on the marker does — and Enter or Space toggles while focused.
//! At rest a checkbox reads as text on the surface it sits on; hover and
//! focus lay the quiet ghost-button fill over the row, so keyboard users can
//! always find it and pointer users can see what they are about to flip.
//!
//! Because the checked and unchecked markers are yours to choose, the same
//! component covers switches and toggles: `[x]`/`[ ]` for an ASCII look, or
//! `[ON]`/`[off]` when the words are the point.
//!
//! State is app-owned. The component reads `checked` from app state through a
//! binding and emits a message each time the user asks to flip it.

use std::{fmt, rc::Rc};

use ratatui::{
    buffer::Buffer,
    layout::{Rect, Size},
    style::{Color, Style},
    text::{Line, Span},
    widgets::Widget,
};

use crate::{
    Theme,
    color::{
        FIELD_FOCUS_STEP, FIELD_HOVER_STEP, TEXT_FLOOR, away_from, blendable, disabled_well,
        readable, state_colors, step,
    },
    runtime::{
        Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, KeyEvent, MeasuredComponent,
        MouseButton, MouseKind, PaintCtx, PointerShape, ScopeOptions,
    },
    selection_indicator::MarkerGlyphs,
    text_width,
    theme::resolve_style,
};

/// The default markers: the boxes a multi-select list ticks its rows with, so
/// a checked box and a selected row speak the same language.
const DEFAULT_MARKERS: MarkerGlyphs<'static> = MarkerGlyphs::checkbox();

/// A checkbox's colors.
///
/// At rest the label carries [`foreground`](Self::foreground), the checked
/// marker [`checked_marker`](Self::checked_marker), and the unchecked marker
/// [`unchecked_marker`](Self::unchecked_marker),
/// all on nothing — the surface shows through. Hover and focus lay their
/// background over the row, the way a small ghost button raises, each with its
/// own label color the way [`ButtonStyle`](crate::ButtonStyle) carries one per
/// state; the marker takes the label's color on the fills, the way a list's
/// marker does on its cursor row. Invalid recolors the label and marker, and
/// disabled dims everything and wins over all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckboxStyle {
    /// Label color at rest.
    pub foreground: Color,
    /// Label color while focused.
    pub focused_foreground: Color,
    /// Background while focused.
    pub focused_background: Color,
    /// Label color while hovered.
    pub hovered_foreground: Color,
    /// Background while hovered.
    pub hovered_background: Color,
    /// Label and marker color while disabled.
    pub disabled_foreground: Color,
    /// Label and marker color at rest while invalid.
    pub invalid_foreground: Color,
    /// Label and marker color while invalid and focused.
    pub focused_invalid_foreground: Color,
    /// Label and marker color while invalid and hovered.
    pub hovered_invalid_foreground: Color,
    /// Checked marker color.
    pub checked_marker: Color,
    /// Unchecked marker color.
    pub unchecked_marker: Color,
}

impl CheckboxStyle {
    /// The no-theme starting point: plain ANSI colors that render on any
    /// terminal. The fills and the label colors under them are the ghost
    /// button's; the marker colors are the list's.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            foreground: Color::Reset,
            focused_foreground: Color::Black,
            focused_background: Color::Cyan,
            hovered_foreground: Color::Black,
            hovered_background: Color::Gray,
            disabled_foreground: Color::DarkGray,
            invalid_foreground: Color::Red,
            focused_invalid_foreground: Color::Black,
            hovered_invalid_foreground: Color::Black,
            checked_marker: Color::Green,
            unchecked_marker: Color::DarkGray,
        }
    }

    /// Colors derived from a theme: the ghost button's raised fills with the
    /// theme's foreground on them, and the theme's primary marking the checked
    /// box.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        let (disabled_foreground, _) = disabled_well(
            theme.muted_foreground,
            theme.field,
            blendable(theme.surface, theme.background),
        );
        let raised = away_from(theme.background);
        let [focused, hovered] = state_colors(theme.foreground, theme.secondary, raised);
        // An error is one color on a form, so this is solved as an input's is.
        let wells =
            [FIELD_FOCUS_STEP, FIELD_HOVER_STEP].map(|ratio| step(theme.field, raised, ratio));
        let invalid_foreground = readable(
            theme.destructive,
            &[theme.surface, theme.field, wells[0], wells[1]],
            TEXT_FLOOR,
        );
        // The same two fills, with the error on them instead of the label.
        let [focused_invalid, hovered_invalid] =
            state_colors(invalid_foreground, theme.secondary, raised);
        Self {
            foreground: theme.foreground,
            focused_foreground: focused.0,
            focused_background: focused.1,
            hovered_foreground: hovered.0,
            hovered_background: hovered.1,
            disabled_foreground,
            invalid_foreground,
            focused_invalid_foreground: focused_invalid.0,
            hovered_invalid_foreground: hovered_invalid.0,
            checked_marker: theme.primary,
            unchecked_marker: theme.muted_foreground,
        }
    }

    /// One paint pass's colors (see [`Self::from_theme`]). Disabled wins over
    /// hover, which wins over focus, which wins over rest — hover beating
    /// focus is what keeps pointing at the box you are on visible.
    #[allow(
        clippy::fn_params_excessive_bools,
        reason = "checked is the content and the others are the independent interaction states every control carries; none combine into an enum"
    )]
    fn resolve(
        self,
        checked: bool,
        focused: bool,
        hovered: bool,
        disabled: bool,
        invalid: bool,
    ) -> ResolvedCheckboxStyle {
        let foreground = if disabled {
            self.disabled_foreground
        } else if invalid && hovered {
            self.hovered_invalid_foreground
        } else if invalid && focused {
            self.focused_invalid_foreground
        } else if hovered {
            self.hovered_foreground
        } else if focused {
            self.focused_foreground
        } else if invalid {
            self.invalid_foreground
        } else {
            self.foreground
        };
        let marker = if disabled {
            self.disabled_foreground
        } else if hovered || focused {
            // Neither marker color is sure to show on the raised fill, and the
            // label's is.
            foreground
        } else if invalid {
            self.invalid_foreground
        } else if checked {
            self.checked_marker
        } else {
            self.unchecked_marker
        };
        let background = if disabled {
            None
        } else if hovered {
            Some(self.hovered_background)
        } else if focused {
            Some(self.focused_background)
        } else {
            None
        };
        ResolvedCheckboxStyle {
            foreground,
            marker,
            background,
        }
    }
}

/// One paint pass's resolved colors (see [`CheckboxStyle::resolve`]). A `None`
/// background leaves the surface behind the checkbox alone.
struct ResolvedCheckboxStyle {
    foreground: Color,
    marker: Color,
    background: Option<Color>,
}

/// A checkbox that only draws — an ordinary ratatui [`Widget`] with no focus,
/// events, or state. One instantiation is one checkbox.
///
/// At rest nothing paints a background; hover and focus fill the row they are
/// given.
#[allow(
    clippy::struct_excessive_bools,
    reason = "checked is the content and the others are the independent interaction states every control carries; none combine into an enum"
)]
#[derive(Debug)]
pub struct CheckboxWidget<'a> {
    label: &'a str,
    checked: bool,
    checked_marker: &'a str,
    unchecked_marker: &'a str,
    focused: bool,
    hovered: bool,
    disabled: bool,
    invalid: bool,
    style: CheckboxStyle,
}

impl<'a> CheckboxWidget<'a> {
    /// A checkbox showing `label`, checked when `checked`.
    #[must_use]
    pub fn new(label: &'a str, checked: bool) -> Self {
        Self {
            label,
            checked,
            checked_marker: DEFAULT_MARKERS.selected,
            unchecked_marker: DEFAULT_MARKERS.unselected,
            focused: false,
            hovered: false,
            disabled: false,
            invalid: false,
            style: CheckboxStyle::fallback(),
        }
    }

    /// Take colors from `theme`.
    #[must_use]
    pub fn themed(mut self, theme: &Theme) -> Self {
        self.style = CheckboxStyle::from_theme(theme);
        self
    }

    /// Use these exact colors, ignoring any theme.
    #[must_use]
    pub const fn style(mut self, style: CheckboxStyle) -> Self {
        self.style = style;
        self
    }

    /// The marker shown while checked.
    ///
    /// Any string works, including multi-character pairs like `[x]`. The
    /// marker column takes the wider of the two markers, so the label holds
    /// still as the state flips.
    #[must_use]
    pub const fn checked_marker(mut self, marker: &'a str) -> Self {
        self.checked_marker = marker;
        self
    }

    /// The marker shown while unchecked.
    #[must_use]
    pub const fn unchecked_marker(mut self, marker: &'a str) -> Self {
        self.unchecked_marker = marker;
        self
    }

    /// Paint the focused label color and fill.
    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Paint the hovered label color and fill.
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

    /// Paint the label and marker in the invalid color.
    #[must_use]
    pub const fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// Columns this checkbox paints: the marker column, one space, the label.
    ///
    /// The same in both states — the marker column is the wider of the two
    /// markers — so a layout sized from this never truncates and the label
    /// holds still as the state flips.
    #[must_use]
    pub fn width(&self) -> u16 {
        let column = self.marker_column();
        if self.label.is_empty() {
            return column;
        }
        column
            .saturating_add(1)
            .saturating_add(text_width::display_width_u16(self.label))
    }

    fn marker(&self) -> &'a str {
        if self.checked {
            self.checked_marker
        } else {
            self.unchecked_marker
        }
    }

    /// The columns the marker occupies, whichever state shows: the wider of
    /// the pair, so the label starts in the same column checked or not.
    fn marker_column(&self) -> u16 {
        text_width::display_width_u16(self.checked_marker)
            .max(text_width::display_width_u16(self.unchecked_marker))
    }
}

impl Widget for CheckboxWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        // A checkbox is one row tall: the fill covers exactly the row the
        // component answers events on, and an area too short holds nothing.
        let area = crate::geometry::fixed_height(area, 1);
        if area.width == 0 {
            return;
        }
        let style = self.style.resolve(
            self.checked,
            self.focused,
            self.hovered,
            self.disabled,
            self.invalid,
        );
        let mut marker_style = Style::default().fg(style.marker);
        let mut label_style = Style::default().fg(style.foreground);
        if let Some(background) = style.background {
            marker_style = marker_style.bg(background);
            label_style = label_style.bg(background);
            buf.set_style(area, Style::default().bg(background));
        }

        // The marker column — as wide as the wider marker, so the label holds
        // still as the state flips — one space, then as much label as fits.
        let column = self.marker_column().min(area.width);
        if column > 0 {
            let marker = text_width::truncate_to_width(self.marker(), usize::from(column));
            Line::from(marker)
                .style(marker_style)
                .render(Rect::new(area.x, area.y, column, 1), buf);
        }
        let after = column.saturating_add(1);
        if !self.label.is_empty() && area.width > after {
            let available = area.width - after;
            let label = text_width::truncate_to_width(self.label, usize::from(available));
            Span::raw(label)
                .style(label_style)
                .render(Rect::new(area.x + after, area.y, available, 1), buf);
        }
    }
}

type ReadCheckedFn<S> = Rc<dyn Fn(&S) -> bool>;
type OnToggleFn<M> = Rc<dyn Fn(bool) -> M>;
type StyleFn = Rc<dyn Fn(&Theme) -> CheckboxStyle>;

/// A boolean control: marker left, label right, the whole row one hit target.
///
/// A click anywhere on the row toggles, as do <kbd>Enter</kbd> and
/// <kbd>Space</kbd> while focused. Hover and focus raise the row the way a
/// small ghost button raises, so pointer and keyboard users both always see
/// what they are on.
///
/// The checked state lives in app state and arrives through
/// [`checked`](Self::checked); without that binding the checkbox paints but is
/// not focusable and answers no events. With the markers chosen freely, the
/// same component serves as a switch (`[ON]`/`[off]`) or an ASCII toggle
/// (`[x]`/`[ ]`) — see the [checkbox demo](https://github.com/kristoferlund/ratcn/tree/main/demos/checkbox).
///
/// Its markers answer to `checked`/`unchecked` where the selection controls
/// say `selected`/`unselected`: a checkbox holds one row whose two states are
/// its content, not a choice among many.
pub struct Checkbox<S, M> {
    label: String,
    checked_marker: String,
    unchecked_marker: String,
    checked: Option<(ReadCheckedFn<S>, OnToggleFn<M>)>,
    disabled: bool,
    invalid: bool,
    style: Option<StyleFn>,
}

impl<S, M> fmt::Debug for Checkbox<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Checkbox")
            .field("label", &self.label)
            .field("checked", &self.checked.is_some())
            .field("disabled", &self.disabled)
            .field("style", &self.style.is_some())
            .finish_non_exhaustive()
    }
}

impl<S, M> Checkbox<S, M> {
    /// Construct a checkbox labelled `label`.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            checked_marker: DEFAULT_MARKERS.selected.to_owned(),
            unchecked_marker: DEFAULT_MARKERS.unselected.to_owned(),
            checked: None,
            disabled: false,
            invalid: false,
            style: None,
        }
    }

    /// The marker shown while checked.
    ///
    /// Any string works, including multi-character pairs like `[x]`; the
    /// marker column takes the wider of the pair, so the label holds still as
    /// the state flips. Pair it with
    /// [`unchecked_marker`](Self::unchecked_marker) so both states read as one
    /// control — `[ON]`/`[off]` is a switch, `[x]`/`[ ]` an ASCII checkbox.
    #[must_use]
    pub fn checked_marker(mut self, marker: impl Into<String>) -> Self {
        self.checked_marker = marker.into();
        self
    }

    /// The marker shown while unchecked.
    #[must_use]
    pub fn unchecked_marker(mut self, marker: impl Into<String>) -> Self {
        self.unchecked_marker = marker.into();
        self
    }

    /// Bind the checked state and the message that flips it.
    ///
    /// `read` runs against current app state during rendering and event
    /// handling. `on_change` receives the requested state — `true` after a
    /// toggle onto checked, `false` after one onto unchecked. Without this
    /// binding the checkbox is not focusable and answers no events.
    #[must_use]
    pub fn checked(
        mut self,
        read: impl Fn(&S) -> bool + 'static,
        on_change: impl Fn(bool) -> M + 'static,
    ) -> Self {
        self.checked = Some((Rc::new(read), Rc::new(on_change)));
        self
    }

    /// Paint dimmed, ignoring every event.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Paint the label and marker in the invalid color. Purely a look: it still
    /// toggles, and what counts as invalid is the app's decision.
    #[must_use]
    pub const fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    /// Supply exact colors, taking precedence over the theme.
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> CheckboxStyle + 'static) -> Self {
        self.style = Some(Rc::new(style));
        self
    }

    fn is_bound(&self) -> bool {
        self.checked.is_some()
    }

    fn can_act(&self) -> bool {
        !self.disabled && self.is_bound()
    }

    /// Columns this checkbox paints: the marker column (the wider of the two
    /// markers), one space, the label — the same in both states, so a row
    /// sized from this holds its label still. See [`CheckboxWidget::width`].
    #[must_use]
    pub fn width(&self) -> u16 {
        CheckboxWidget::new(&self.label, false)
            .checked_marker(&self.checked_marker)
            .unchecked_marker(&self.unchecked_marker)
            .width()
    }

    /// The message that flips the current bound state.
    fn toggle(&self, state: &S) -> EventResult<M> {
        let Some((read, on_change)) = &self.checked else {
            return EventResult::Ignored;
        };
        EventResult::Emit(on_change(!read(state)))
    }

    /// The keys a checkbox answers: its commit keys, and nothing else.
    /// Modified keys belong to the app, so Shift+Enter passes through.
    fn handle_key(&self, key: KeyEvent, state: &S) -> EventResult<M> {
        if key.modifiers.any() {
            return EventResult::Ignored;
        }
        match key.code {
            KeyCode::Enter | KeyCode::Char(' ') => self.toggle(state),
            _ => EventResult::Ignored,
        }
    }
}

impl<S: 'static, M: 'static> Component<S, M> for Checkbox<S, M> {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, S, M>) {
        // Everything a checkbox is lives on its own node: the paint below and
        // the events answered here. There is nothing to declare inside it.
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let style = resolve_style(self.style.as_deref(), ctx.theme, CheckboxStyle::from_theme);
        let checked = self
            .checked
            .as_ref()
            .is_some_and(|(read, _)| read(ctx.state()));
        let widget = CheckboxWidget::new(&self.label, checked)
            .checked_marker(&self.checked_marker)
            .unchecked_marker(&self.unchecked_marker)
            .focused(ctx.focused())
            .hovered(ctx.hovered() && self.can_act())
            .disabled(self.disabled)
            .invalid(self.invalid)
            .style(style);
        ctx.widget(widget, ctx.area());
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
                MouseKind::Click(MouseButton::Left) => self.toggle(state),
                _ => EventResult::Ignored,
            },
            Event::Key(key) => self.handle_key(*key, state),
            _ => EventResult::Ignored,
        }
    }

    fn scope_options(&self, _state: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(self.can_act())
    }

    fn interaction_area(&self, area: Rect, _state: &S) -> Rect {
        // A checkbox is one row tall; a taller declaration must not leave a
        // strip of itself clickable.
        crate::geometry::fixed_height(area, 1)
    }
}

impl<S: 'static, M: 'static> MeasuredComponent<S, M> for Checkbox<S, M> {
    fn measure(&self) -> Size {
        Size::new(self.width(), 1)
    }
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::runtime::{ChildId, FocusState, Modifiers, Ratcn, TabWrap};
    use crate::test_support::{Driver, key, key_with, mouse};

    #[derive(Default)]
    struct State {
        focus: FocusState,
        vim: bool,
        disabled: bool,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Focus(FocusState),
        Vim(bool),
    }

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
                ChildId::Static("vim"),
                Checkbox::new("Vim bindings")
                    .disabled(state.disabled)
                    .checked(|state: &State| state.vim, Msg::Vim),
                Rect::new(2, 2, 20, 1),
            );
        });
    }

    /// The whole row is one hit target: the label toggles as well as the
    /// marker, because a two-cell-wide hit target would be a misery to aim at.
    #[test]
    fn a_click_on_the_label_toggles() {
        let mut driver = driver();
        let state = State::default();
        render(&mut driver, &state);

        let result = driver.event(mouse(MouseKind::Click(MouseButton::Left), 8, 2), &state);
        assert_eq!(result, EventResult::Emit(Msg::Vim(true)));
    }

    #[test]
    fn enter_and_space_toggle_and_modified_keys_pass_through() {
        let mut driver = driver();
        let state = State {
            vim: true,
            ..State::default()
        };
        render(&mut driver, &state);

        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Vim(false))
        );
        assert_eq!(
            driver.event(key(KeyCode::Char(' ')), &state),
            EventResult::Emit(Msg::Vim(false))
        );
        // Modified keys belong to the app.
        assert_eq!(
            driver.event(
                key_with(
                    KeyCode::Enter,
                    Modifiers {
                        shift: true,
                        ..Modifiers::NONE
                    }
                ),
                &state
            ),
            EventResult::Ignored
        );
    }

    #[test]
    fn consecutive_events_use_current_checked_state_without_redraw() {
        let mut driver = driver();
        let mut state = State::default();
        render(&mut driver, &state);

        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Vim(true))
        );
        state.vim = true;
        assert_eq!(
            driver.event(key(KeyCode::Char(' ')), &state),
            EventResult::Emit(Msg::Vim(false))
        );
        state.vim = false;
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 8, 2), &state),
            EventResult::Emit(Msg::Vim(true))
        );
    }

    /// A press is the runtime's gesture, not the checkbox's: the raw Down
    /// focuses and the Up on the same row toggles. Right and Middle never
    /// toggle. Rejects a handler that answers `Down(_)` or any `Click(_)`.
    #[test]
    fn a_primary_press_toggles_and_other_buttons_do_not() {
        let mut driver = driver();
        let mut state = State {
            focus: FocusState::none(),
            ..State::default()
        };
        render(&mut driver, &state);

        let EventResult::Emit(Msg::Focus(focus)) =
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 8, 2), &state)
        else {
            panic!("a primary press should focus the checkbox");
        };
        state.focus = focus;
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 8, 2), &state),
            EventResult::Emit(Msg::Vim(true))
        );

        for button in [MouseButton::Right, MouseButton::Middle] {
            assert_eq!(
                driver.event(mouse(MouseKind::Down(button), 8, 2), &state),
                EventResult::Ignored,
                "{button:?} press"
            );
            assert_eq!(
                driver.event(mouse(MouseKind::Up(button), 8, 2), &state),
                EventResult::Ignored,
                "{button:?} release"
            );
        }
    }

    /// Disabledness is what the last frame declared: an app that disables a
    /// focused checkbox has not disabled it until it renders again, for the
    /// keyboard and the pointer alike. After that render it is inert.
    /// Rejects reading disabledness fresh from state at event time.
    #[test]
    fn retained_disabledness_holds_until_the_next_render() {
        let mut driver = driver();
        let mut state = State {
            focus: FocusState::intent([ChildId::Static("vim")]),
            ..State::default()
        };
        render(&mut driver, &state);
        state.disabled = true;

        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Vim(true))
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 8, 2), &state),
            EventResult::Consumed
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 8, 2), &state),
            EventResult::Emit(Msg::Vim(true))
        );

        render(&mut driver, &state);
        for event in [
            key(KeyCode::Enter),
            mouse(MouseKind::Down(MouseButton::Left), 8, 2),
            mouse(MouseKind::Up(MouseButton::Left), 8, 2),
        ] {
            assert_eq!(driver.event(event, &state), EventResult::Ignored);
        }
    }

    /// The app may refuse a toggle. Nothing may remember the refused value:
    /// the next key asks for the same change again. Rejects a toggle cached
    /// on the retained instance.
    #[test]
    fn a_refused_toggle_is_requested_again() {
        let mut driver = driver();
        let state = State::default();
        render(&mut driver, &state);

        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Vim(true))
        );
        assert_eq!(
            driver.event(key(KeyCode::Char(' ')), &state),
            EventResult::Emit(Msg::Vim(true))
        );
    }

    /// Hover fill, like the hand, says "a click here acts". An unbound
    /// checkbox acts on nothing, so the pointer over it changes neither.
    #[test]
    fn an_unbound_checkbox_under_the_pointer_paints_its_rest() {
        let mut driver = driver();
        let state = State::default();
        let declare = |ctx: &mut DeclareCtx<'_, State, Msg>| {
            ctx.component(
                ChildId::Static("unbound"),
                Checkbox::new("Unbound"),
                Rect::new(2, 2, 20, 1),
            );
        };
        driver.render(&state, declare);
        let rest = driver.cell(8, 2).bg;
        driver.event(mouse(MouseKind::Moved, 8, 2), &state);
        driver.render(&state, declare);

        assert_eq!(driver.cell(8, 2).bg, rest);
        assert_eq!(driver.ratcn.pointer_shape(), PointerShape::Default);
    }

    /// Hover and focus raise the row the ghost-button way: a fill appears
    /// where rest had none. Pinned on the widget, where both are arguments.
    #[test]
    fn hover_and_focus_lay_a_fill_and_rest_does_not() {
        let area = Rect::new(0, 0, 20, 1);
        let theme = Theme::default_dark();

        let mut rest = Buffer::empty(area);
        CheckboxWidget::new("Vim bindings", true)
            .themed(&theme)
            .render(area, &mut rest);
        assert_eq!(
            rest.cell((3, 0)).expect("cell").bg,
            Color::Reset,
            "rest painted a background"
        );

        let mut hovered = Buffer::empty(area);
        CheckboxWidget::new("Vim bindings", true)
            .hovered(true)
            .themed(&theme)
            .render(area, &mut hovered);
        assert_ne!(
            hovered.cell((3, 0)).expect("cell").bg,
            Color::Reset,
            "hover must show what the pointer is about to flip"
        );

        let mut focused = Buffer::empty(area);
        CheckboxWidget::new("Vim bindings", true)
            .focused(true)
            .themed(&theme)
            .render(area, &mut focused);
        assert_ne!(
            focused.cell((3, 0)).expect("cell").bg,
            Color::Reset,
            "focus must be findable by its fill"
        );
    }

    #[test]
    fn a_resting_checkbox_paints_no_background() {
        // Pinned on the widget: the runtime focuses the first focusable
        // control it renders, so a driven frame would already be focused.
        let theme = Theme::default_dark();
        let area = Rect::new(0, 0, 22, 1);
        let mut buffer = Buffer::empty(area);
        CheckboxWidget::new("Vim bindings", true)
            .themed(&theme)
            .render(area, &mut buffer);

        for column in 0..22u16 {
            let cell = buffer.cell((column, 0)).expect("cell");
            assert_eq!(
                cell.bg,
                Color::Reset,
                "column {column} painted a background"
            );
        }
    }

    /// The fill covers exactly the row the component answers events on: a
    /// taller declaration must not show a raised strip that nothing answers.
    #[test]
    fn the_fill_covers_only_the_row_the_checkbox_answers_on() {
        let area = Rect::new(0, 0, 20, 3);
        let theme = Theme::default_dark();
        let mut buffer = Buffer::empty(area);
        CheckboxWidget::new("Vim bindings", true)
            .hovered(true)
            .themed(&theme)
            .render(area, &mut buffer);

        assert_ne!(buffer.cell((3, 0)).expect("cell").bg, Color::Reset);
        for row in 1..3u16 {
            assert_eq!(
                buffer.cell((3, row)).expect("cell").bg,
                Color::Reset,
                "row {row} filled beyond the checkbox's one row"
            );
        }
    }

    /// The no-theme fallback keeps every state legible: under the focus and
    /// hover fills, neither the label nor the marker may vanish into the
    /// background.
    #[test]
    fn the_fallback_states_stay_legible() {
        let area = Rect::new(0, 0, 20, 1);
        for (name, widget) in [
            (
                "focused",
                CheckboxWidget::new("Vim bindings", true).focused(true),
            ),
            (
                "hovered",
                CheckboxWidget::new("Vim bindings", true).hovered(true),
            ),
        ] {
            let mut buffer = Buffer::empty(area);
            widget.render(area, &mut buffer);
            let marker = buffer.cell((0, 0)).expect("cell");
            let label = buffer.cell((3, 0)).expect("cell");
            assert_ne!(marker.fg, marker.bg, "{name}: the marker vanished");
            assert_ne!(label.fg, label.bg, "{name}: the label vanished");
        }
    }

    /// The marker column is the wider of the pair, so an uneven pair like
    /// `[ON]`/`[off]` neither moves the label nor changes the row's width as
    /// the state flips.
    #[test]
    fn an_uneven_marker_pair_holds_the_label_still() {
        let theme = Theme::default_dark();
        let area = Rect::new(0, 0, 24, 1);
        let mut rows = [String::new(), String::new()];
        for (row, checked) in rows.iter_mut().zip([true, false]) {
            let widget = CheckboxWidget::new("Terminal bell", checked)
                .checked_marker("[ON]")
                .unchecked_marker("[off]")
                .themed(&theme);
            assert_eq!(widget.width(), 19, "checked={checked}");
            let mut buffer = Buffer::empty(area);
            widget.render(area, &mut buffer);
            *row = (0..24u16)
                .map(|column| buffer.cell((column, 0)).expect("cell").symbol())
                .collect();
        }
        assert!(rows[0].starts_with("[ON]  Terminal bell"), "{:?}", rows[0]);
        assert!(rows[1].starts_with("[off] Terminal bell"), "{:?}", rows[1]);
    }

    /// The component measures the row it paints — one row tall, the marker
    /// column as wide as the wider marker — so a layout can hug it without
    /// building the widget itself.
    #[test]
    fn the_component_measures_the_row_it_paints() {
        let checkbox: Checkbox<State, Msg> = Checkbox::new("Terminal bell")
            .checked_marker("[ON]")
            .unchecked_marker("[off]");
        assert_eq!(checkbox.width(), 19);
        assert_eq!(checkbox.measure(), Size::new(19, 1));
    }

    #[test]
    fn the_markers_are_yours_to_choose() {
        let theme = Theme::default_dark();
        let area = Rect::new(0, 0, 24, 1);
        let mut buffer = Buffer::empty(area);

        CheckboxWidget::new("Vim bindings", true)
            .checked_marker("[x]")
            .unchecked_marker("[ ]")
            .themed(&theme)
            .render(area, &mut buffer);

        let row: String = (0..24u16)
            .map(|column| buffer.cell((column, 0)).expect("cell").symbol())
            .collect();
        assert!(row.starts_with("[x] Vim bindings"), "{row:?}");
    }

    /// The error shows at rest on both halves. On a fill it gives way, since
    /// the red vanishes into some themes' fills, and disabled wins over it: a
    /// box the user cannot tick must not ask them to fix it.
    #[test]
    fn invalid_recolors_a_checkbox_until_it_is_disabled() {
        let theme = Theme::default_dark();
        let style = CheckboxStyle::from_theme(&theme);
        let area = Rect::new(0, 0, 10, 1);
        let paint = |widget: CheckboxWidget<'_>| {
            let mut buffer = Buffer::empty(area);
            widget
                .themed(&theme)
                .invalid(true)
                .render(area, &mut buffer);
            (buffer[(0, 0)].fg, buffer[(2, 0)].fg)
        };
        let widget = || CheckboxWidget::new("Terms", true);

        let red = style.invalid_foreground;
        assert_eq!(paint(widget()), (red, red));
        let focused = style.focused_invalid_foreground;
        assert_eq!(paint(widget().focused(true)), (focused, focused));
        let hovered = style.hovered_invalid_foreground;
        assert_eq!(paint(widget().hovered(true)), (hovered, hovered));
        assert_ne!(focused, style.focused_foreground, "it still says error");
        let dimmed = style.disabled_foreground;
        assert_eq!(paint(widget().disabled(true)), (dimmed, dimmed));
    }

    /// Disabled is the loudest state: no events, no traversal, and no fill
    /// even while hovered or focused.
    #[test]
    fn a_disabled_checkbox_is_inert_and_paints_muted() {
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("off"),
                Checkbox::new("Off")
                    .disabled(true)
                    .checked(|s: &State| s.vim, Msg::Vim),
                Rect::new(2, 2, 20, 1),
            );
        });

        // Inert to the pointer and the keyboard, and invisible to Tab.
        assert!(matches!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 8, 2), &state),
            EventResult::Ignored
        ));
        assert!(matches!(
            driver.event(key(KeyCode::Char(' ')), &state),
            EventResult::Ignored
        ));
        assert!(matches!(
            driver.event(key(KeyCode::Tab), &state),
            EventResult::Ignored
        ));

        // Muted beats hover and focus in paint.
        let area = Rect::new(0, 0, 20, 1);
        let theme = Theme::default_dark();
        let mut buffer = Buffer::empty(area);
        CheckboxWidget::new("Off", true)
            .hovered(true)
            .focused(true)
            .disabled(true)
            .themed(&theme)
            .render(area, &mut buffer);
        for column in 0..20u16 {
            let cell = buffer.cell((column, 0)).expect("cell");
            assert_eq!(cell.bg, Color::Reset, "column {column} filled while muted");
        }
    }

    #[test]
    fn an_unbound_checkbox_is_not_focusable_and_answers_nothing() {
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("unbound"),
                Checkbox::new("Unbound"),
                Rect::new(2, 2, 20, 1),
            );
        });

        // Nothing here may take or answer focus: were the unbound checkbox
        // focusable, Tab would resolve into it and emit a focus message.
        assert!(matches!(
            driver.event(key(KeyCode::Tab), &state),
            EventResult::Ignored
        ));
        assert!(matches!(
            driver.event(key(KeyCode::Char(' ')), &state),
            EventResult::Ignored
        ));
        assert!(matches!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 8, 2), &state),
            EventResult::Ignored
        ));
    }

    /// Bound checkboxes are first-class traversal stops: Tab walks between
    /// them like between any other controls.
    #[test]
    fn tab_walks_between_bound_checkboxes() {
        let mut driver = Driver::with(
            Ratcn::new()
                .focus(|state: &State| &state.focus, Msg::Focus)
                .tab_wrap(TabWrap::Wrap),
            30,
            6,
        );
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("first"),
                Checkbox::new("First").checked(|s: &State| s.vim, Msg::Vim),
                Rect::new(2, 1, 20, 1),
            );
            ctx.component(
                ChildId::Static("second"),
                Checkbox::new("Second").checked(|s: &State| s.vim, Msg::Vim),
                Rect::new(2, 3, 20, 1),
            );
        });

        let EventResult::Emit(Msg::Focus(focus_after_first)) =
            driver.event(key(KeyCode::Tab), &state)
        else {
            panic!("Tab must reach the first checkbox");
        };
        let state_after_first = State {
            focus: focus_after_first,
            ..State::default()
        };

        let EventResult::Emit(Msg::Focus(_)) = driver.event(key(KeyCode::Tab), &state_after_first)
        else {
            panic!("Tab must walk on to the second checkbox");
        };
    }

    /// Colors come from whichever of `themed` and `style` was called last, as
    /// on every other widget: a later theme is not silently outranked by an
    /// earlier style, and a later style is not by an earlier theme.
    #[test]
    fn the_last_of_themed_and_style_wins() {
        let theme = Theme::default_dark();
        let area = Rect::new(0, 0, 10, 1);
        let paint = |widget: CheckboxWidget<'_>| {
            let mut buffer = Buffer::empty(area);
            widget.focused(true).render(area, &mut buffer);
            buffer
        };
        let themed = paint(CheckboxWidget::new("Wrap", true).themed(&theme));
        let styled = paint(CheckboxWidget::new("Wrap", true).style(CheckboxStyle::fallback()));
        assert_ne!(
            themed, styled,
            "the theme and the fallback must paint apart"
        );

        assert_eq!(
            paint(
                CheckboxWidget::new("Wrap", true)
                    .style(CheckboxStyle::fallback())
                    .themed(&theme)
            ),
            themed,
            "a later themed() replaces an earlier style()"
        );
        assert_eq!(
            paint(
                CheckboxWidget::new("Wrap", true)
                    .themed(&theme)
                    .style(CheckboxStyle::fallback())
            ),
            styled,
            "a later style() replaces an earlier themed()"
        );
    }
}
