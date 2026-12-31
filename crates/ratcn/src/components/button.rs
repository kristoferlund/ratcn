use std::fmt;

use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Rect, Size},
    style::{Color, Style},
    text::Line,
    widgets::{Block, Widget},
};

use crate::button_shape::{BOTTOM_CAP, TOP_CAP, cap_row, filled_middle, label_style, shape_width};
use crate::color::{
    away_from, blendable, disabled_fill, disabled_well, line_states, nearest_to, state_colors,
};
use crate::geometry::fixed_height;
use crate::runtime::{
    Component, DeclareCtx, Event, EventCtx, EventResult, KeyCode, MeasuredComponent, MouseButton,
    MouseKind, PaintCtx, PointerShape, ScopeOptions,
};
use crate::theme::resolve_style;
use crate::{BorderStyle, Theme};

/// How tall a button is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ButtonSize {
    /// One row: label only, no room for a border.
    #[default]
    Small,
    /// Three rows: label with a border or fill cap above and below.
    Large,
}

impl ButtonSize {
    /// Rows this size occupies — 1 for `Small`, 3 for `Large`.
    #[must_use]
    pub const fn height(self) -> u16 {
        match self {
            Self::Small => 1,
            Self::Large => 3,
        }
    }
}

/// The visual weight of a button, in the shadcn sense.
///
/// A variant is a shorthand for a set of theme colors, not a behavior: all
/// variants are pressed the same way. Picking one is about how much the button
/// should pull the eye and whether its action is dangerous.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ButtonVariant {
    /// Filled with the theme's primary color. The main action on a screen.
    #[default]
    Default,
    /// Border only, never a fill: focus and hover change the border's color. A
    /// secondary action that should stay quiet. Without a theme every variant
    /// paints as [`ButtonStyle::fallback`], which does fill.
    ///
    /// Use it at [`ButtonSize::Large`]. A `Small` button is a single row with no
    /// space for a border, so there it is plain text that looks the same
    /// focused, hovered and at rest. Pick another variant for a `Small` button:
    /// [`Secondary`](Self::Secondary), or [`Ghost`](Self::Ghost) for a quieter
    /// one.
    Outline,
    /// Filled with the muted secondary color. Less emphasis than `Default`.
    Secondary,
    /// No border, and no fill until focused or hovered. The quietest option.
    Ghost,
    /// Filled with the theme's destructive color. Deleting, discarding.
    Destructive,
}

/// Every color a button can paint, for each interaction state.
///
/// Normally derived for you: [`from_theme`](Self::from_theme) turns a
/// [`Theme`] and a [`ButtonVariant`] into one of these. Build or modify one
/// directly only when a button needs colors the variants do not offer, and pass
/// it through [`Button::style`] or [`ButtonWidget::style`].
///
/// The four sets — base, focused, hovered, disabled — are computed up front, so
/// a custom style names the colors for every state. Disabled style wins first,
/// followed by hovered, focused, and finally the base style.
///
/// A state's `border` decides how that state paints: `Some` draws a border
/// around the label (at [`ButtonSize::Large`]; `Small` has no room for one),
/// `None` fills the button with its background, capped above and below at
/// `Large`. A `Color::Reset` background leaves the surface behind the button
/// untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonStyle {
    /// Label color at rest.
    pub foreground: Color,
    /// Fill color at rest.
    pub background: Color,
    /// Border color at rest, or `None` to fill instead.
    pub border: Option<Color>,
    /// Label color while focused.
    pub focused_foreground: Color,
    /// Fill color while focused.
    pub focused_background: Color,
    /// Border color while focused, or `None` to fill instead.
    pub focused_border: Option<Color>,
    /// Label color while the pointer is over it.
    pub hovered_foreground: Color,
    /// Fill color while hovered.
    pub hovered_background: Color,
    /// Border color while hovered, or `None` to fill instead.
    pub hovered_border: Option<Color>,
    /// Label color while disabled.
    pub disabled_foreground: Color,
    /// Fill color while disabled.
    pub disabled_background: Color,
    /// Border color while disabled, or `None` to fill instead.
    pub disabled_border: Option<Color>,
    /// Which line-drawing characters a border uses, in every state. See
    /// [`BorderStyle`].
    pub border_style: BorderStyle,
}

impl ButtonStyle {
    /// A neutral style using plain ANSI colors, for painting without a
    /// [`Theme`].
    ///
    /// Plain ANSI colors paint on any terminal, including ones without
    /// truecolor. There is one for all the variants, a border at rest and a fill
    /// on focus and hover. Every fallback style in the crate reads the same way: cyan is
    /// focus or the cursor, gray is the pointer, green is selected, and what is
    /// written on those fills is black. Many terminals paint a bright color like
    /// its plain one, so no two states differ by brightness alone. Use [`from_theme`](Self::from_theme) whenever a theme is
    /// available.
    #[must_use]
    pub const fn fallback() -> Self {
        Self {
            foreground: Color::Reset,
            background: Color::Reset,
            border: Some(Color::Gray),
            focused_foreground: Color::Black,
            focused_background: Color::Cyan,
            focused_border: Some(Color::Cyan),
            hovered_foreground: Color::Black,
            hovered_background: Color::Gray,
            hovered_border: Some(Color::Gray),
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
            disabled_border: Some(Color::DarkGray),
            border_style: BorderStyle::Single,
        }
    }

    /// Derive the full style for `variant` from `theme`.
    ///
    /// Focus and hover colors are computed from the base fill rather than being
    /// separate theme entries, so a custom theme only has to supply the base
    /// colors. Every fill moves by the same contrast in every theme, and a
    /// label that would be hard to read on the moved fill moves with it. An
    /// outline moves its border instead, by at least as much as
    /// [`LINE_FOCUS_STEP`](crate::color::LINE_FOCUS_STEP) and
    /// [`LINE_HOVER_STEP`](crate::color::LINE_HOVER_STEP) where there is room.
    ///
    /// This is what [`Button`] and [`ButtonWidget`] call for you. Call it
    /// directly when you want a variant's colors as a starting point to tweak.
    #[must_use]
    pub fn from_theme(theme: &Theme, variant: ButtonVariant) -> Self {
        // Every fill moves by the same contrast on focus and on hover, in the
        // direction the theme's own polarity gives it. A loud fill (primary,
        // destructive) deepens toward the end the screen sits at, so it reads
        // as pressed; a quiet one (secondary, ghost) climbs away from the
        // screen, so it reads as raised. On a light terminal both are the other
        // way round in absolute terms, which is why the direction comes from
        // the background.
        let pressed = nearest_to(theme.background);
        let raised = away_from(theme.background);
        let quiet_disabled = disabled_well(
            theme.muted_foreground,
            theme.field,
            blendable(theme.surface, theme.background),
        );
        match variant {
            ButtonVariant::Default => Self::filled(
                (theme.primary_foreground, theme.primary),
                pressed,
                disabled_fill(
                    theme.muted_foreground,
                    theme.primary,
                    blendable(theme.surface, theme.background),
                ),
            ),
            // A quiet fill has no hue to keep, so disabled it is the same well
            // as every other disabled control.
            ButtonVariant::Secondary => Self::filled(
                (theme.secondary_foreground, theme.secondary),
                raised,
                quiet_disabled,
            ),
            ButtonVariant::Destructive => Self::filled(
                (theme.destructive_foreground, theme.destructive),
                pressed,
                disabled_fill(
                    theme.muted_foreground,
                    theme.destructive,
                    blendable(theme.surface, theme.background),
                ),
            ),
            // An outline button is its border. That is what answers focus and
            // hover, and the surface behind shows through in every state.
            ButtonVariant::Outline => {
                let [focused, hovered] = line_states(
                    theme.border,
                    theme.primary,
                    blendable(theme.surface, theme.background),
                );
                Self {
                    foreground: theme.foreground,
                    background: Color::Reset,
                    border: Some(theme.border),
                    focused_foreground: theme.foreground,
                    focused_background: Color::Reset,
                    focused_border: Some(focused),
                    hovered_foreground: theme.foreground,
                    hovered_background: Color::Reset,
                    hovered_border: Some(hovered),
                    disabled_foreground: quiet_disabled.0,
                    disabled_background: Color::Reset,
                    disabled_border: Some(theme.border),
                    border_style: BorderStyle::Single,
                }
            }
            ButtonVariant::Ghost => Self {
                foreground: theme.foreground,
                background: Color::Reset,
                disabled_background: Color::Reset,
                ..Self::filled((theme.foreground, theme.secondary), raised, quiet_disabled)
            },
        }
    }

    /// A borderless style from the resting and the disabled `(label, fill)`,
    /// with the resting fill moving `toward` one end on focus and hover.
    fn filled(rest: (Color, Color), toward: Color, disabled: (Color, Color)) -> Self {
        let [focused, hovered] = state_colors(rest.0, rest.1, toward);
        Self {
            foreground: rest.0,
            background: rest.1,
            border: None,
            focused_foreground: focused.0,
            focused_background: focused.1,
            focused_border: None,
            hovered_foreground: hovered.0,
            hovered_background: hovered.1,
            hovered_border: None,
            disabled_foreground: disabled.0,
            disabled_background: disabled.1,
            disabled_border: None,
            border_style: BorderStyle::Single,
        }
    }

    /// The colors and emphasis for one paint pass — the single place
    /// interaction state is turned into style. Precedence: disabled, then
    /// hovered, then focused, then base; hover wins visually when a focused
    /// button is also hovered.
    const fn resolve(&self, focused: bool, hovered: bool, disabled: bool) -> ResolvedButtonStyle {
        if disabled {
            ResolvedButtonStyle {
                foreground: self.disabled_foreground,
                background: self.disabled_background,
                border: self.disabled_border,
            }
        } else if hovered {
            ResolvedButtonStyle {
                foreground: self.hovered_foreground,
                background: self.hovered_background,
                border: self.hovered_border,
            }
        } else if focused {
            ResolvedButtonStyle {
                foreground: self.focused_foreground,
                background: self.focused_background,
                border: self.focused_border,
            }
        } else {
            ResolvedButtonStyle {
                foreground: self.foreground,
                background: self.background,
                border: self.border,
            }
        }
    }
}

/// One paint pass's resolved colors (see `ButtonStyle::resolve`). A `Some`
/// border paints bordered; `None` paints filled, with `background` as the cap
/// fill too.
struct ResolvedButtonStyle {
    foreground: Color,
    background: Color,
    border: Option<Color>,
}

impl ResolvedButtonStyle {
    /// The label style. A `Reset` background is left unset so the surface the
    /// button sits on shows through instead of the terminal default.
    fn content_style(&self) -> Style {
        label_style(self.foreground, self.background)
    }
}

/// A button that only draws — an ordinary ratatui [`Widget`] with no focus,
/// events, or state.
///
/// **Usable in any ratatui app.** Nothing here depends on
/// [`Ratcn`](crate::runtime::Ratcn) or the component layer: hand it to
/// `frame.render_widget(...)` alongside your own widgets and keep managing focus
/// and events however you already do. Take the look without the runtime.
///
/// You tell it what to paint, including whether to draw as focused or hovered,
/// and it paints. Nothing is tracked between frames.
///
/// Use [`Button`] instead when you want a button that joins ratcn's focus
/// traversal and emits a message when pressed; it paints through this widget
/// internally, so both look identical.
///
/// ```
/// use ratatui::{buffer::Buffer, layout::Rect, widgets::Widget};
/// use ratcn::{ButtonWidget, Theme};
///
/// let area = Rect::new(0, 0, 12, 1);
/// let mut buffer = Buffer::empty(area);
/// Widget::render(
///     ButtonWidget::new("Save")
///         .themed(&Theme::default_dark())
///         .focused(true),
///     area,
///     &mut buffer,
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ButtonWidget<'a> {
    label: &'a str,
    focused: bool,
    hovered: bool,
    variant: ButtonVariant,
    /// Colors to derive from at render, with the variant. `None` paints with
    /// [`ButtonStyle::fallback`].
    theme: Option<Theme>,
    /// Exact colors, taking precedence over `theme` and the variant.
    style: Option<ButtonStyle>,
    disabled: bool,
    size: ButtonSize,
}

impl<'a> ButtonWidget<'a> {
    /// A small, default-variant button labelled `label`, using
    /// [`ButtonStyle::fallback`] until [`themed`](Self::themed) or
    /// [`style`](Self::style) says otherwise.
    #[must_use]
    pub const fn new(label: &'a str) -> Self {
        Self {
            label,
            focused: false,
            hovered: false,
            variant: ButtonVariant::Default,
            theme: None,
            style: None,
            disabled: false,
            size: ButtonSize::Small,
        }
    }

    /// Take colors from `theme`, combined with the variant in force at render.
    #[must_use]
    pub const fn themed(mut self, theme: &Theme) -> Self {
        self.theme = Some(*theme);
        self.style = None;
        self
    }

    /// Shorthand for [`ButtonVariant::Outline`].
    #[must_use]
    pub const fn outline(self) -> Self {
        self.variant(ButtonVariant::Outline)
    }

    /// Shorthand for [`ButtonVariant::Secondary`].
    #[must_use]
    pub const fn secondary(self) -> Self {
        self.variant(ButtonVariant::Secondary)
    }

    /// Shorthand for [`ButtonVariant::Ghost`].
    #[must_use]
    pub const fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    /// Shorthand for [`ButtonVariant::Destructive`].
    #[must_use]
    pub const fn destructive(self) -> Self {
        self.variant(ButtonVariant::Destructive)
    }

    /// Set the variant. See [`ButtonVariant`].
    #[must_use]
    pub const fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Use these exact colors, ignoring theme and variant.
    #[must_use]
    pub const fn style(mut self, style: ButtonStyle) -> Self {
        self.style = Some(style);
        self.theme = None;
        self
    }

    /// Paint with the focused colors. The widget has no idea what is actually
    /// focused — pass the answer in.
    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Render the button as hovered (pointer over it). Hover is distinct from
    /// focus and wins visually when both are true.
    #[must_use]
    pub const fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }

    /// Paint with the disabled colors. Purely visual here — a paint widget
    /// receives no events to suppress.
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set the height, one row or three. See [`ButtonSize`].
    ///
    /// A large button needs all three rows to paint. When the supplied area is
    /// taller, only the first three rows are painted. Any nonzero width remains
    /// usable.
    #[must_use]
    pub const fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Columns this button needs: the label in terminal cells, plus two cells
    /// of padding on each side.
    ///
    /// Use it to build layout constraints from the same instance you are about
    /// to render, so the constraint and the paint cannot disagree.
    #[must_use]
    pub fn width(&self) -> u16 {
        shape_width(self.label)
    }

    /// The colors in force: an explicit style, else the variant from the
    /// theme, else the fallback.
    fn resolved_style(&self) -> ButtonStyle {
        match (self.style, self.theme) {
            (Some(style), _) => style,
            (None, Some(theme)) => ButtonStyle::from_theme(&theme, self.variant),
            (None, None) => ButtonStyle::fallback(),
        }
    }
}

impl Widget for ButtonWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        // A button is a fixed-height shape. Rendering into a shorter area
        // produces broken caps/content, so skip instead of drawing a partial
        // button. Flexible widgets can still degrade within smaller areas.
        let height = self.size.height();
        if area.width == 0 || area.height < height {
            return;
        }
        let area = Rect { height, ..area };

        let style = self.resolved_style();
        let resolved = style.resolve(self.focused, self.hovered, self.disabled);
        match resolved.border {
            Some(border) => {
                self.paint_bordered(&resolved, border, style.border_style, area, buf);
            }
            None => self.paint_filled(&resolved, area, buf),
        }
    }
}

impl ButtonWidget<'_> {
    fn paint_filled(self, resolved: &ResolvedButtonStyle, area: Rect, buf: &mut Buffer) {
        let width = area.width as usize;

        if self.size == ButtonSize::Large {
            Line::from(cap_row(resolved.background, TOP_CAP, width))
                .style(Style::default().fg(resolved.background))
                .render(Rect::new(area.x, area.y, area.width, 1), buf);

            Line::from(cap_row(resolved.background, BOTTOM_CAP, width))
                .style(Style::default().fg(resolved.background))
                .render(Rect::new(area.x, area.y + 2, area.width, 1), buf);
        }

        Line::from(filled_middle(self.label, width))
            .style(resolved.content_style())
            .render(
                Rect::new(area.x, area.y + self.content_y_offset(), area.width, 1),
                buf,
            );
    }

    fn paint_bordered(
        self,
        resolved: &ResolvedButtonStyle,
        border: Color,
        border_style: BorderStyle,
        area: Rect,
        buf: &mut Buffer,
    ) {
        let content_style = resolved.content_style();

        if self.size == ButtonSize::Large {
            let block = Block::bordered()
                .border_set(border_style.to_border_set())
                .border_style(Style::default().fg(border));
            let inner = block.inner(area);
            block.render(area, buf);

            Line::from(self.label)
                .alignment(Alignment::Center)
                .style(content_style)
                .render(inner, buf);
            return;
        }

        Line::from(filled_middle(self.label, area.width as usize))
            .alignment(Alignment::Center)
            .style(content_style)
            .render(area, buf);
    }

    const fn content_y_offset(&self) -> u16 {
        match self.size {
            ButtonSize::Small => 0,
            ButtonSize::Large => 1,
        }
    }
}

/// Resolves the button's style from the active theme (the style override).
type StyleFn = Box<dyn Fn(&Theme) -> ButtonStyle>;
/// Builds the message emitted when the button is pressed.
type OnPressFn<M> = Box<dyn Fn() -> M>;

/// A button that can be focused and pressed, declared with
/// [`component`](crate::runtime::DeclareCtx::component).
///
/// After [`on_press`](Self::on_press) is set, pressing it — Enter, Space, or a
/// left click — returns the message built by that handler. Without a handler the
/// button is not focusable and ignores activation keys and clicks; use
/// [`ButtonWidget`] when only painting is needed. Right and middle clicks do
/// nothing. Painting is delegated to `ButtonWidget`; this half adds focus and
/// event handling.
///
/// A button holds no state of its own. Its label and disabledness are values you
/// pass at declaration, which means they come from app state and there is
/// nothing to keep in sync. Those declared values also stay in effect for event
/// handling until the next successful render, so a click arriving between an
/// update and a redraw is judged against the button the user actually saw.
///
/// ```
/// use ratcn::Button;
///
/// # struct AppState { can_delete: bool }
/// # enum Msg { Delete }
/// # let state = AppState { can_delete: true };
/// let _button = Button::new("Delete")
///     .destructive()
///     .disabled(!state.can_delete)
///     .on_press(|| Msg::Delete);
/// ```
pub struct Button<M> {
    label: String,
    variant: ButtonVariant,
    size: ButtonSize,
    style: Option<StyleFn>,
    on_press: Option<OnPressFn<M>>,
    disabled: bool,
}

impl<M> fmt::Debug for Button<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Button")
            .field("label", &self.label)
            .field("variant", &self.variant)
            .field("size", &self.size)
            .field("style", &self.style.is_some())
            .field("on_press", &self.on_press.is_some())
            .field("disabled", &self.disabled)
            .finish_non_exhaustive()
    }
}

impl<M> Button<M> {
    /// A default-variant button labelled `label`.
    ///
    /// It does nothing until [`on_press`](Self::on_press) gives it a message to
    /// emit. Without one it is not focusable and ignores activation keys and
    /// clicks. Use [`ButtonWidget`] instead for paint-only presentation.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            variant: ButtonVariant::Default,
            size: ButtonSize::Small,
            style: None,
            on_press: None,
            disabled: false,
        }
    }

    /// What to emit when the button is pressed: Enter, Space, or a left click.
    #[must_use]
    pub fn on_press(mut self, on_press: impl Fn() -> M + 'static) -> Self {
        self.on_press = Some(Box::new(on_press));
        self
    }

    /// Grey the button out and stop it responding.
    ///
    /// A disabled button is not focusable, so Tab skips it, and it ignores
    /// events rather than consuming them. Focus already parked on it stays
    /// there. Pass the value from app state (`.disabled(!state.can_save)`).
    #[must_use]
    pub const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set the visual variant. See [`ButtonVariant`].
    #[must_use]
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Shorthand for [`ButtonVariant::Outline`].
    #[must_use]
    pub fn outline(self) -> Self {
        self.variant(ButtonVariant::Outline)
    }

    /// Shorthand for [`ButtonVariant::Secondary`].
    #[must_use]
    pub fn secondary(self) -> Self {
        self.variant(ButtonVariant::Secondary)
    }

    /// Shorthand for [`ButtonVariant::Ghost`].
    #[must_use]
    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    /// Shorthand for [`ButtonVariant::Destructive`].
    #[must_use]
    pub fn destructive(self) -> Self {
        self.variant(ButtonVariant::Destructive)
    }

    /// Set the height, one row or three. See [`ButtonSize`].
    #[must_use]
    pub const fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Replace the [`ButtonStyle`] the theme and [`variant`](Button::variant)
    /// derive. Resolved from the active theme at render time, so a style built
    /// from `theme` follows theme switches; a fixed style ignores the argument
    /// (`|_| STYLE`).
    ///
    /// ```
    /// use ratcn::{Button, ButtonStyle, ButtonVariant};
    ///
    /// # enum Msg { Archive }
    /// let _button = Button::new("Archive").on_press(|| Msg::Archive).style(|theme| {
    ///     let mut style = ButtonStyle::from_theme(theme, ButtonVariant::Default);
    ///     style.background = theme.accent;
    ///     style
    /// });
    /// ```
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> ButtonStyle + 'static) -> Self {
        self.style = Some(Box::new(style));
        self
    }

    /// Columns this button needs: the label in terminal cells, plus two cells
    /// of padding on each side.
    ///
    /// Build layout constraints from the same instance you are about to
    /// declare, so the constraint and the paint cannot disagree.
    #[must_use]
    pub fn width(&self) -> u16 {
        shape_width(&self.label)
    }
}

impl<S, M> Component<S, M> for Button<M> {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, S, M>) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let area = ctx.area();
        let style = resolve_style(self.style.as_deref(), ctx.theme, |theme| {
            ButtonStyle::from_theme(theme, self.variant)
        });
        // Hover feedback and the hand both say "a click here acts", so both
        // follow the same eligibility as focus.
        let can_act = !self.disabled && self.on_press.is_some();
        let widget = ButtonWidget::new(&self.label)
            .style(style)
            .size(self.size)
            .focused(ctx.focused())
            .hovered(ctx.hovered() && can_act)
            .disabled(self.disabled);
        ctx.widget(widget, area);
        if can_act {
            ctx.set_pointer_shape(PointerShape::Pointer);
        }
    }

    fn handle_event(
        &mut self,
        event: &Event,
        _state: &S,
        _ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        if self.disabled {
            return EventResult::Ignored;
        }
        let Some(on_press) = &self.on_press else {
            return EventResult::Ignored;
        };

        // A press is Enter/Space (unmodified) or a primary mouse Click. Focus on
        // Down is the runtime's job, so the button ignores Down/Up itself.
        let pressed = match event {
            Event::Key(key) if !key.modifiers.any() => {
                matches!(key.code, KeyCode::Enter | KeyCode::Char(' '))
            }
            Event::Mouse(mouse) => {
                matches!(mouse.kind, MouseKind::Click(MouseButton::Left))
            }
            _ => false,
        };
        if !pressed {
            return EventResult::Ignored;
        }
        EventResult::Emit(on_press())
    }

    fn scope_options(&self, _state: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(!self.disabled && self.on_press.is_some())
    }

    fn interaction_area(&self, area: Rect, _state: &S) -> Rect {
        fixed_height(area, self.size.height())
    }
}

impl<S, M> MeasuredComponent<S, M> for Button<M> {
    fn measure(&self) -> Size {
        Size::new(self.width(), self.size.height())
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;
    use crate::runtime::{ChildId, FocusState, Modifiers, MouseEvent, Ratcn};
    use crate::test_support::{Driver, assert_border, key, mouse};

    /// The pointer shape after hovering a button with `disabled` set.
    fn hovered_shape(disabled: bool) -> PointerShape {
        let mut driver = Driver::<(), ()>::new(12, 1);
        let declare = |ctx: &mut DeclareCtx<'_, (), ()>| {
            let button = Button::new("Save").on_press(|| ()).disabled(disabled);
            ctx.component("save", button, Rect::new(0, 0, 8, 1));
        };
        driver.render(&(), declare);
        driver.event(mouse(MouseKind::Moved, 2, 0), &());
        driver.render(&(), declare);
        driver.ratcn.pointer_shape()
    }

    /// A hand says "this presses"; a disabled button would be lying with one.
    #[test]
    fn a_hovered_button_shows_a_hand_unless_disabled() {
        assert_eq!(hovered_shape(false), PointerShape::Pointer);
        assert_eq!(hovered_shape(true), PointerShape::Default);
    }

    /// Hover fill, like the hand, says "this presses". A button with no
    /// `on_press` presses nothing, so the pointer over it changes neither.
    #[test]
    fn a_button_without_on_press_under_the_pointer_paints_its_rest() {
        let mut driver = Driver::<(), ()>::new(12, 1);
        let declare = |ctx: &mut DeclareCtx<'_, (), ()>| {
            ctx.component("save", Button::<()>::new("Save"), Rect::new(0, 0, 8, 1));
        };
        driver.render(&(), declare);
        let rest = driver.cell(2, 0).bg;
        driver.event(mouse(MouseKind::Moved, 2, 0), &());
        driver.render(&(), declare);

        assert_eq!(driver.cell(2, 0).bg, rest);
        assert_eq!(driver.ratcn.pointer_shape(), PointerShape::Default);
    }

    #[test]
    fn message_factory_runs_for_each_accepted_press_with_non_clone_message() {
        #[derive(Debug, PartialEq, Eq)]
        struct Msg(usize, String);

        let calls = Rc::new(Cell::new(0));
        let factory_calls = Rc::clone(&calls);
        let mut component = Button::new("Press").on_press(move || {
            let activation = factory_calls.get() + 1;
            factory_calls.set(activation);
            Msg(activation, "pressed".to_string())
        });
        let click = |button| {
            Event::Mouse(MouseEvent {
                kind: MouseKind::Click(button),
                column: 0,
                row: 0,
                modifiers: Modifiers::NONE,
            })
        };

        for button in [MouseButton::Right, MouseButton::Middle] {
            assert_eq!(
                component.handle_event(&click(button), &(), &mut EventCtx::default()),
                EventResult::Ignored
            );
        }
        assert_eq!(
            component.handle_event(&click(MouseButton::Left), &(), &mut EventCtx::default()),
            EventResult::Emit(Msg(1, "pressed".to_string()))
        );
        assert_eq!(
            component.handle_event(
                &Event::Key(crate::runtime::KeyEvent::new(KeyCode::Enter)),
                &(),
                &mut EventCtx::default()
            ),
            EventResult::Emit(Msg(2, "pressed".to_string()))
        );
        assert_eq!(
            component.handle_event(
                &Event::Key(crate::runtime::KeyEvent::new(KeyCode::Char(' '))),
                &(),
                &mut EventCtx::default()
            ),
            EventResult::Emit(Msg(3, "pressed".to_string()))
        );
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn handlerless_button_is_not_focusable_and_ignores_activation() {
        let mut button = Button::<()>::new("Presentational");
        let click = Event::Mouse(MouseEvent {
            kind: MouseKind::Click(MouseButton::Left),
            column: 0,
            row: 0,
            modifiers: Modifiers::NONE,
        });

        assert!(!Component::<(), ()>::scope_options(&button, &()).focusable);
        for event in [
            Event::Key(crate::runtime::KeyEvent::new(KeyCode::Enter)),
            Event::Key(crate::runtime::KeyEvent::new(KeyCode::Char(' '))),
            click,
        ] {
            assert_eq!(
                button.handle_event(&event, &(), &mut EventCtx::default()),
                EventResult::Ignored
            );
        }
    }

    #[test]
    fn disabled_widget_uses_disabled_style() {
        let style = ButtonStyle {
            foreground: Color::White,
            background: Color::Black,
            border: Some(Color::White),
            focused_foreground: Color::Black,
            focused_background: Color::Cyan,
            focused_border: Some(Color::Cyan),
            hovered_foreground: Color::Black,
            hovered_background: Color::LightCyan,
            hovered_border: Some(Color::LightCyan),
            disabled_foreground: Color::Yellow,
            disabled_background: Color::Blue,
            disabled_border: Some(Color::Red),
            border_style: BorderStyle::Single,
        };
        let area = Rect::new(0, 0, 6, ButtonSize::Large.height());
        let mut buffer = Buffer::empty(area);

        ButtonWidget::new("OK")
            .style(style)
            .size(ButtonSize::Large)
            .focused(true)
            .disabled(true)
            .render(area, &mut buffer);

        let content = buffer.cell((2, 1)).expect("button content cell");
        let border = buffer.cell((0, 0)).expect("button border cell");

        assert_eq!(content.fg, Color::Yellow);
        assert_eq!(content.bg, Color::Blue);
        assert_eq!(border.fg, Color::Red);
    }

    #[test]
    fn hover_wins_over_focus_so_focused_buttons_still_react_to_pointer() {
        let style = ButtonStyle {
            foreground: Color::White,
            background: Color::Blue,
            border: None,
            focused_foreground: Color::White,
            focused_background: Color::Cyan,
            focused_border: None,
            hovered_foreground: Color::White,
            hovered_background: Color::Green,
            hovered_border: None,
            disabled_foreground: Color::DarkGray,
            disabled_background: Color::Reset,
            disabled_border: None,
            border_style: BorderStyle::Single,
        };
        let area = Rect::new(0, 0, 6, ButtonSize::Small.height());
        let mut buffer = Buffer::empty(area);

        ButtonWidget::new("OK")
            .style(style)
            .focused(true)
            .hovered(true)
            .render(area, &mut buffer);

        let content = buffer.cell((2, 0)).expect("button content cell");

        assert_eq!(content.bg, Color::Green);
    }

    // Emphasis is carried entirely by color now that the bold modifier is gone,
    // so every variant must change something visible on focus and on hover. For
    // `Outline` that is its border, which only a `Large` button draws.
    #[test]
    fn every_variant_changes_color_on_focus_and_hover() {
        let theme = Theme::default_dark();
        for variant in [
            ButtonVariant::Default,
            ButtonVariant::Outline,
            ButtonVariant::Secondary,
            ButtonVariant::Ghost,
            ButtonVariant::Destructive,
        ] {
            let style = ButtonStyle::from_theme(&theme, variant);
            let resting = style.resolve(false, false, false);
            let focused = style.resolve(true, false, false);
            let hovered = style.resolve(false, true, false);

            assert!(
                (focused.border, focused.background) != (resting.border, resting.background),
                "{variant:?} is indistinguishable when focused"
            );
            assert!(
                (hovered.border, hovered.background) != (resting.border, resting.background),
                "{variant:?} is indistinguishable when hovered"
            );
        }
    }

    #[test]
    fn variant_chosen_after_themed_still_resolves_from_the_theme() {
        let theme = Theme::default_dark();
        let area = Rect::new(0, 0, 6, ButtonSize::Small.height());
        let mut buffer = Buffer::empty(area);

        ButtonWidget::new("OK")
            .themed(&theme)
            .secondary()
            .render(area, &mut buffer);

        assert_eq!(
            buffer.cell((2, 0)).expect("button content cell").bg,
            theme.secondary
        );
    }

    #[test]
    fn an_outline_shows_its_state_in_the_border_and_never_fills() {
        for theme in Theme::presets() {
            let style = ButtonStyle::from_theme(theme, ButtonVariant::Outline);
            for size in [ButtonSize::Small, ButtonSize::Large] {
                for (focused, hovered, border) in [
                    (false, false, style.border),
                    (true, false, style.focused_border),
                    (false, true, style.hovered_border),
                ] {
                    let area = Rect::new(0, 0, 8, size.height());
                    let mut buffer = Buffer::empty(area);
                    buffer.set_style(area, Style::default().bg(theme.surface));
                    ButtonWidget::new("Save")
                        .themed(theme)
                        .outline()
                        .size(size)
                        .focused(focused)
                        .hovered(hovered)
                        .render(area, &mut buffer);

                    let state = format!("{} {size:?} {focused} {hovered}", theme.name);
                    for cell in buffer.content() {
                        assert_eq!(cell.bg, theme.surface, "{state} fills");
                    }
                    if size == ButtonSize::Large {
                        assert_eq!(Some(buffer[(0, 0)].fg), border, "{state}");
                    }
                }
            }
        }
    }

    #[test]
    fn quiet_variants_at_rest_leave_the_surface_beneath_them_alone() {
        // Outline and Ghost sit on whatever surface holds them — a dialog, a
        // pane — and must not stamp the theme background over it.
        for theme in Theme::presets() {
            for variant in [ButtonVariant::Outline, ButtonVariant::Ghost] {
                for size in [ButtonSize::Small, ButtonSize::Large] {
                    for disabled in [false, true] {
                        let area = Rect::new(0, 0, 6, size.height());
                        let mut buffer = Buffer::empty(area);
                        buffer.set_style(area, Style::default().bg(theme.surface));

                        ButtonWidget::new("OK")
                            .themed(theme)
                            .variant(variant)
                            .size(size)
                            .disabled(disabled)
                            .render(area, &mut buffer);

                        let label = format!("{variant:?} {size:?} disabled={disabled}");
                        for cell in buffer.content() {
                            assert_eq!(cell.bg, theme.surface, "{label} painted over the surface");
                        }
                        if variant == ButtonVariant::Ghost {
                            for y in 0..size.height() {
                                assert_eq!(
                                    buffer.cell((0, y)).expect("edge cell").symbol(),
                                    " ",
                                    "{label} painted a cap or fill glyph"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn widget_does_not_render_partial_height() {
        let area = Rect::new(0, 0, 6, ButtonSize::Large.height() - 1);
        let mut buffer = Buffer::empty(area);

        ButtonWidget::new("OK")
            .size(ButtonSize::Large)
            .render(area, &mut buffer);

        let cell = buffer.cell((0, 0)).expect("button area cell");
        assert_eq!(cell.symbol(), " ");
        assert_eq!(cell.fg, Color::Reset);
        assert_eq!(cell.bg, Color::Reset);
    }

    #[test]
    fn the_widget_does_not_paint_excess_height() {
        let area = Rect::new(0, 0, 6, 5);

        for border in [None, Some(Color::Gray)] {
            let mut style = ButtonStyle::fallback();
            style.border = border;
            style.background = Color::Blue;
            let mut buffer = Buffer::empty(area);

            ButtonWidget::new("OK")
                .style(style)
                .size(ButtonSize::Large)
                .render(area, &mut buffer);

            assert_ne!(
                buffer.cell((0, 0)).expect("button pixel").symbol(),
                " ",
                "border {border:?} must paint within the fixed-height button"
            );
            for y in ButtonSize::Large.height()..area.height {
                for x in 0..area.width {
                    let cell = buffer.cell((x, y)).expect("excess-area cell");
                    assert_eq!(cell.symbol(), " ", "border {border:?} painted ({x}, {y})");
                    assert_eq!(cell.fg, Color::Reset, "border {border:?} styled ({x}, {y})");
                    assert_eq!(cell.bg, Color::Reset, "border {border:?} filled ({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn width_counts_label_cells_not_chars_or_bytes() {
        assert_eq!(ButtonWidget::new("OK").width(), 6);
        assert_eq!(ButtonWidget::new("åβ").width(), 6);
        assert_eq!(Button::<()>::new("åβ").width(), 6);
        assert_eq!(
            ButtonWidget::new("日本").width(),
            8,
            "CJK chars are 2 cells"
        );
        assert_eq!(ButtonWidget::new("🚀").width(), 6, "emoji are 2 cells");
        assert_eq!(
            ButtonWidget::new("e\u{301}").width(),
            5,
            "combining mark adds no cell"
        );
        assert_eq!(
            ButtonWidget::new("👩\u{200d}👩\u{200d}👦").width(),
            6,
            "a ZWJ sequence is one 2-cell glyph, not its char count"
        );
    }

    #[test]
    fn filled_middle_row_centers_wide_label_by_cells() {
        let style = ButtonStyle {
            background: Color::Blue,
            border: None,
            ..ButtonStyle::fallback()
        };
        // "日本" is 4 cells wide, so at the natural width (label + 4) the
        // label starts 2 cells in and the fill runs to the last cell.
        let area = Rect::new(0, 0, ButtonWidget::new("日本").width(), 1);
        let mut buffer = Buffer::empty(area);

        ButtonWidget::new("日本")
            .style(style)
            .render(area, &mut buffer);

        assert_eq!(buffer.cell((2, 0)).expect("label start").symbol(), "日");
        assert_eq!(buffer.cell((4, 0)).expect("label middle").symbol(), "本");
        for x in [0, 1, 6, 7] {
            let pad = buffer.cell((x, 0)).expect("padding cell");
            assert_eq!(pad.symbol(), " ", "pad at {x}");
            assert_eq!(pad.bg, Color::Blue, "fill spans the button at {x}");
        }
    }

    #[test]
    fn filled_background_spans_the_row_even_just_under_natural_width() {
        // The padding string is what carries the fill. At width label + 2
        // (below the natural label + 4) the fill must still reach the last
        // cell instead of leaving a hole after the label.
        let mut style = ButtonStyle::fallback();
        style.border = None;
        style.background = Color::Blue;
        let area = Rect::new(0, 0, 4, 1);
        let mut buffer = Buffer::empty(area);

        ButtonWidget::new("OK")
            .style(style)
            .render(area, &mut buffer);

        for x in 0..4 {
            assert_eq!(
                buffer.cell((x, 0)).expect("row cell").bg,
                Color::Blue,
                "fill missing at {x}"
            );
        }
    }

    #[test]
    fn filled_middle_row_centers_combining_mark_label_by_cells() {
        // "Cafe\u{301}" is 5 chars but 4 cells: a char count would place the
        // label one cell left of center at the natural width of 8.
        let theme = Theme::default_dark();
        let style = ButtonStyle::from_theme(&theme, ButtonVariant::Default);
        let label = "Cafe\u{301}";
        let area = Rect::new(0, 0, ButtonWidget::new(label).width(), 1);
        assert_eq!(area.width, 8);
        let mut buffer = Buffer::empty(area);

        ButtonWidget::new(label)
            .style(style)
            .render(area, &mut buffer);

        assert_eq!(buffer.cell((2, 0)).expect("label start").symbol(), "C");
        assert_eq!(
            buffer.cell((5, 0)).expect("label end").symbol(),
            "e\u{301}",
            "the accent shares its base char's cell"
        );
        for x in [0, 1, 6, 7] {
            assert_eq!(
                buffer.cell((x, 0)).expect("padding cell").symbol(),
                " ",
                "pad at {x}"
            );
        }
    }

    #[test]
    fn undersized_area_never_paints_outside_it() {
        // The buffer is wider than the button's area; a wide label that
        // cannot fit must clip inside the area, not spill past it.
        let surround = Rect::new(0, 0, 10, 1);
        let area = Rect::new(2, 0, 3, 1);
        let mut buffer = Buffer::empty(surround);

        ButtonWidget::new("日本語").render(area, &mut buffer);

        for x in [0, 1, 5, 6, 7, 8, 9] {
            let outside = buffer.cell((x, 0)).expect("cell outside the area");
            assert_eq!(outside.symbol(), " ", "outside cell {x} written");
            assert_eq!(outside.bg, Color::Reset, "outside cell {x} styled");
        }

        // Zero-sized areas are a no-op, not a panic.
        let before = buffer.clone();
        ButtonWidget::new("日本語").render(Rect::new(2, 0, 0, 1), &mut buffer);
        ButtonWidget::new("日本語").render(Rect::new(2, 0, 3, 0), &mut buffer);
        assert_eq!(buffer, before);
    }

    #[test]
    fn interaction_area_requires_full_height_and_crops_excess_rows() {
        let small = Button::<()>::new("OK");
        let large = Button::<()>::new("OK").size(ButtonSize::Large);

        assert_eq!(
            Component::<(), ()>::interaction_area(&small, Rect::new(2, 3, 1, 4), &()),
            Rect::new(2, 3, 1, 1)
        );
        assert_eq!(
            Component::<(), ()>::interaction_area(&large, Rect::new(0, 0, 4, 2), &()),
            Rect::default()
        );
        assert_eq!(
            Component::<(), ()>::interaction_area(&large, Rect::new(0, 0, 0, 3), &()),
            Rect::default()
        );
        assert_eq!(
            Component::<(), ()>::interaction_area(&large, Rect::new(2, 3, 1, 5), &()),
            Rect::new(2, 3, 1, 3)
        );
    }

    #[test]
    fn filled_button_with_reset_background_uses_blank_caps() {
        let style = ButtonStyle {
            background: Color::Reset,
            border: None,
            ..ButtonStyle::fallback()
        };
        let area = Rect::new(0, 0, 6, ButtonSize::Large.height());
        let mut buffer = Buffer::empty(area);

        ButtonWidget::new("OK")
            .style(style)
            .size(ButtonSize::Large)
            .render(area, &mut buffer);

        assert_eq!(buffer.cell((0, 0)).expect("top cap").symbol(), " ");
        assert_eq!(buffer.cell((0, 2)).expect("bottom cap").symbol(), " ");
    }

    #[test]
    fn from_theme_derives_focus_and_disabled_fills_from_the_base() {
        let theme = Theme::default_dark();

        // The focused fill is derived by moving the base rather than stored
        // on the theme. This theme's background is dark, so a loud fill deepens
        // toward it.
        let default = ButtonStyle::from_theme(&theme, ButtonVariant::Default);
        let (Color::Rgb(br, bg, bb), Color::Rgb(fr, fg, fb)) =
            (default.background, default.focused_background)
        else {
            panic!("expected rgb fills");
        };
        assert_ne!(default.focused_background, default.background);
        assert!(
            fr <= br && fg <= bg && fb <= bb,
            "focus should deepen a loud fill toward a dark theme's background"
        );

        // Disabled dims toward the surface but keeps the variant's hue, so a
        // disabled destructive button still reads as destructive.
        let destructive = ButtonStyle::from_theme(&theme, ButtonVariant::Destructive);
        let Color::Rgb(r, g, b) = destructive.disabled_background else {
            panic!("expected an rgb color");
        };
        assert!(
            r > g && r > b,
            "dimmed destructive should remain red-ish: {r},{g},{b}"
        );
    }

    #[test]
    fn style_override_replaces_the_variant_style() {
        let theme = Theme::default_dark();
        // Built inside the declaration closure. No `on_press`, so the button
        // is not a focus candidate and this paints in its base state.
        let button = || {
            Button::<()>::new("OK").style(|theme| {
                let mut style = ButtonStyle::from_theme(theme, ButtonVariant::Default);
                style.background = theme.accent;
                style
            })
        };

        let mut driver = Driver::new(10, 3);
        let area = driver.area();
        driver.render(&(), |ctx| {
            ctx.component(ChildId::Static("button"), button(), area);
        });

        assert_eq!(driver.cell(1, 0).bg, theme.accent);
    }

    #[test]
    fn retained_disabledness_controls_click_focus_and_press_eligibility() {
        #[derive(Default)]
        struct State {
            focus: FocusState,
            disabled: bool,
        }

        #[derive(Debug, Clone, PartialEq)]
        enum Msg {
            Focus(FocusState),
            Pressed,
        }

        let mut state = State {
            focus: FocusState::intent([ChildId::Static("other")]),
            ..State::default()
        };
        let mut driver = Driver::with(
            Ratcn::new().focus(|state: &State| &state.focus, Msg::Focus),
            20,
            1,
        );
        let render = |driver: &mut Driver<State, Msg>, state: &State| {
            let area = driver.area();
            driver.render(state, |ctx| {
                ctx.component(
                    ChildId::Static("other"),
                    Button::<Msg>::new("Other").on_press(|| Msg::Pressed),
                    Rect::new(0, 0, 10, 1),
                );
                ctx.component(
                    ChildId::Static("button"),
                    Button::new("Save")
                        .disabled(state.disabled)
                        .on_press(|| Msg::Pressed),
                    Rect::new(10, 0, area.width.saturating_sub(10), 1),
                );
            });
        };
        let mouse = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                column: 11,
                row: 0,
                modifiers: Modifiers::NONE,
            })
        };

        render(&mut driver, &state);
        state.disabled = true;
        let EventResult::Emit(Msg::Focus(focus)) =
            driver.event(mouse(MouseKind::Down(MouseButton::Left)), &state)
        else {
            panic!("retained enabled button should focus on press");
        };
        state.focus = focus;
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left)), &state),
            EventResult::Emit(Msg::Pressed)
        );
        // The keyboard sees the same retained eligibility as the pointer.
        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Emit(Msg::Pressed)
        );

        render(&mut driver, &state);
        assert_eq!(
            driver.event(key(KeyCode::Enter), &state),
            EventResult::Ignored,
            "focus parked on the now-disabled button must not press it"
        );
        state.disabled = false;
        state.focus = FocusState::intent([ChildId::Static("other")]);
        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left)), &state),
            EventResult::Ignored
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left)), &state),
            EventResult::Ignored
        );
    }

    #[test]
    fn excess_allocated_rows_do_not_focus_or_press_the_button() {
        #[derive(Default)]
        struct State {
            focus: FocusState,
        }

        #[derive(Debug, PartialEq)]
        enum Msg {
            Focus(FocusState),
            Pressed,
        }

        let mut state = State {
            focus: FocusState::intent([ChildId::Static("other")]),
        };
        let mut driver = Driver::with(
            Ratcn::new().focus(|state: &State| &state.focus, Msg::Focus),
            20,
            4,
        );
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("other"),
                Button::<Msg>::new("Other").on_press(|| Msg::Pressed),
                Rect::new(0, 0, 8, 1),
            );
            ctx.component(
                ChildId::Static("button"),
                Button::new("Save").on_press(|| Msg::Pressed),
                Rect::new(10, 0, 10, 4),
            );
        });
        let mouse = |kind, row| {
            Event::Mouse(MouseEvent {
                kind,
                column: 11,
                row,
                modifiers: Modifiers::NONE,
            })
        };

        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 2), &state),
            EventResult::Ignored
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 2), &state),
            EventResult::Ignored
        );

        let EventResult::Emit(Msg::Focus(focus)) =
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 0), &state)
        else {
            panic!("the painted button row should focus");
        };
        state.focus = focus;
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 0), &state),
            EventResult::Emit(Msg::Pressed)
        );
    }

    /// The style picks the glyphs of an outline's border in every state, drawn
    /// by the widget and the component alike. Left alone it stays a single
    /// line.
    #[test]
    fn the_style_picks_the_border_glyphs() {
        let theme = Theme::default_dark();
        let area = Rect::new(0, 0, 8, ButtonSize::Large.height());
        let outline = ButtonStyle::from_theme(&theme, ButtonVariant::Outline);
        for (style, border) in [
            (ButtonStyle::fallback(), BorderStyle::Single),
            (outline, BorderStyle::Single),
            (
                ButtonStyle {
                    border_style: BorderStyle::Rounded,
                    ..outline
                },
                BorderStyle::Rounded,
            ),
        ] {
            for (focused, hovered, disabled) in [
                (false, false, false),
                (true, false, false),
                (false, true, false),
                (false, false, true),
            ] {
                let mut buffer = Buffer::empty(area);
                ButtonWidget::new("Save")
                    .size(ButtonSize::Large)
                    .style(style)
                    .focused(focused)
                    .hovered(hovered)
                    .disabled(disabled)
                    .render(area, &mut buffer);
                assert_border(&buffer, area, border);
            }
        }

        let mut driver = Driver::<(), ()>::new(area.width, area.height);
        driver.render(&(), |ctx| {
            let button = Button::<()>::new("Save")
                .size(ButtonSize::Large)
                .style(|theme| ButtonStyle {
                    border_style: BorderStyle::Double,
                    ..ButtonStyle::from_theme(theme, ButtonVariant::Outline)
                });
            ctx.component("save", button, area);
        });
        assert_border(driver.buffer(), area, BorderStyle::Double);
    }
}
