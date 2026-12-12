//! A drawing surface of colored pixels, two to a cell.
//!
//! ```text
//! ▀▀▄▄  each cell is a half-block: the upper pixel is the glyph's
//! ▄▄▀▀  foreground, the lower pixel its background
//! ```
//!
//! Every cell shows two pixels stacked vertically, each in its own color, so
//! a 40 × 15 cell area is a 40 × 30 pixel grid. That is all this is: a grid
//! of [`Pixels`] you draw into with points, lines, rectangles, and circles,
//! and a component that paints it and reports the pointer in pixel
//! coordinates. Sprites, collision, and timing belong to whatever is built on
//! top.
//!
//! A fully transparent cell leaves the underlying glyph and colors alone.
//! Drawing any pixel replaces the glyph; unset pixels in that cell show
//! its previous background. For pixel-by-pixel layering, use one grid.
//!
//! Half-blocks are plain characters, so a canvas looks the same in any
//! terminal with true color, over SSH, and in the browser.

use std::fmt;

use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier},
    widgets::Widget,
};

use crate::runtime::{
    Component, DeclareCtx, Event, EventCtx, EventResult, KeyEvent, Modifiers, MouseKind, PaintCtx,
    ScopeOptions,
};

/// A pixel grid: `width` × `height` pixels, each a color or transparent.
///
/// Coordinates start at the top-left pixel, `x` growing right and `y` growing
/// down. They are signed, and anything drawn off the grid is clipped, so a
/// shape may hang over an edge without the caller checking first.
///
/// ```
/// use ratatui::style::Color;
/// use ratcn::Pixels;
///
/// let mut pixels = Pixels::new(20, 10);
/// pixels.fill(Color::Rgb(10, 10, 30));
/// pixels.fill_circle(10, 5, 3, Color::Rgb(255, 200, 0));
/// assert_eq!(pixels.get(10, 5), Some(Color::Rgb(255, 200, 0)));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    width: u16,
    height: u16,
    colors: Vec<Option<Color>>,
}

impl Pixels {
    /// Maximum pixels in one grid, including transparent pixels.
    pub const MAX_PIXELS: usize = 4096 * 4096;

    /// A transparent grid of `width` × `height` pixels.
    ///
    /// # Panics
    ///
    /// Panics above [`Self::MAX_PIXELS`], before allocating the grid.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Self {
        let len = usize::from(width) * usize::from(height);
        assert!(len <= Self::MAX_PIXELS, "canvas exceeds the pixel limit");
        Self {
            width,
            height,
            colors: vec![None; len],
        }
    }

    /// A transparent grid that exactly covers `area`: one pixel per column,
    /// two per row.
    ///
    /// # Panics
    ///
    /// Panics above 32,767 cell rows or [`Self::MAX_PIXELS`] pixels.
    #[must_use]
    pub fn for_area(area: Rect) -> Self {
        Self::new(
            area.width,
            area.height
                .checked_mul(2)
                .expect("canvas height exceeds u16"),
        )
    }

    /// Pixels across.
    #[must_use]
    pub const fn width(&self) -> u16 {
        self.width
    }

    /// Pixels down: twice the rows the grid covers.
    #[must_use]
    pub const fn height(&self) -> u16 {
        self.height
    }

    /// The color at `(x, y)`, or `None` where it is transparent or off the
    /// grid.
    #[must_use]
    pub fn get(&self, x: i32, y: i32) -> Option<Color> {
        self.index(x, y).and_then(|index| self.colors[index])
    }

    /// Color the pixel at `(x, y)`. Off the grid, nothing happens.
    pub fn set(&mut self, x: i32, y: i32, color: Color) {
        if let Some(index) = self.index(x, y) {
            self.colors[index] = Some(color);
        }
    }

    /// Make the pixel at `(x, y)` transparent again.
    pub fn erase(&mut self, x: i32, y: i32) {
        if let Some(index) = self.index(x, y) {
            self.colors[index] = None;
        }
    }

    /// Color every pixel.
    pub fn fill(&mut self, color: Color) {
        self.colors.fill(Some(color));
    }

    /// Make every pixel transparent.
    pub fn clear(&mut self) {
        self.colors.fill(None);
    }

    /// A straight line from `(x0, y0)` to `(x1, y1)`, both ends included.
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: Color) {
        let (x0, y0, x1, y1) = (i64::from(x0), i64::from(y0), i64::from(x1), i64::from(y1));
        let (width, height) = (i64::from(self.width), i64::from(self.height));
        // One pixel per step along the longer axis, the other coordinate
        // rounded from the exact slope. Each step's pixel depends on nothing
        // but its index, so only the steps on the grid are walked, and a line
        // cut by an edge draws exactly the pixels it would have drawn there.
        if (x1 - x0).abs() >= (y1 - y0).abs() {
            for (x, y) in line_steps((x0, x1, width), (y0, y1)) {
                self.fill_box(x, y, x, y, color);
            }
        } else {
            for (y, x) in line_steps((y0, y1, height), (x0, x1)) {
                self.fill_box(x, y, x, y, color);
            }
        }
    }

    /// The outline of the `width` × `height` rectangle whose top-left pixel is
    /// `(x, y)`. Nothing is drawn unless both sides are positive.
    pub fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Color) {
        if width <= 0 || height <= 0 {
            return;
        }
        let (left, top) = (i64::from(x), i64::from(y));
        let right = left + i64::from(width) - 1;
        let bottom = top + i64::from(height) - 1;
        self.fill_box(left, top, right, top, color);
        self.fill_box(left, bottom, right, bottom, color);
        self.fill_box(left, top, left, bottom, color);
        self.fill_box(right, top, right, bottom, color);
    }

    /// The `width` × `height` rectangle whose top-left pixel is `(x, y)`,
    /// filled. Nothing is drawn unless both sides are positive.
    pub fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Color) {
        let (left, top) = (i64::from(x), i64::from(y));
        self.fill_box(
            left,
            top,
            left + i64::from(width) - 1,
            top + i64::from(height) - 1,
            color,
        );
    }

    /// The outline of the circle of `radius` pixels around `(cx, cy)`: exactly
    /// the edge of what [`fill_circle`](Self::fill_circle) covers.
    pub fn circle(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        let cx = i64::from(cx);
        // Row by row, the edge is whatever part of the row's span pokes out
        // past the narrower of its neighbours' spans — and at least the span's
        // two ends.
        for (y, half, above, below) in circle_rows(cy, radius, self.height) {
            let inner = above.min(below).map_or(-1, |inner| inner.min(half));
            let start = (inner + 1).min(half);
            self.fill_box(cx + start, y, cx + half, y, color);
            self.fill_box(cx - half, y, cx - start, y, color);
        }
    }

    /// The circle of `radius` pixels around `(cx, cy)`, filled.
    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        let cx = i64::from(cx);
        for (y, half, ..) in circle_rows(cy, radius, self.height) {
            self.fill_box(cx - half, y, cx + half, y, color);
        }
    }

    /// Color every pixel from `(left, top)` to `(right, bottom)` inclusive,
    /// clipped to the grid. Wide coordinates, so no caller's sums overflow.
    fn fill_box(&mut self, left: i64, top: i64, right: i64, bottom: i64, color: Color) {
        let left = left.max(0);
        let top = top.max(0);
        let right = right.min(i64::from(self.width) - 1);
        let bottom = bottom.min(i64::from(self.height) - 1);
        let width = usize::from(self.width);
        for y in top..=bottom {
            for x in left..=right {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "clipped to the grid above, so non-negative and within u16"
                )]
                let index = y as usize * width + x as usize;
                self.colors[index] = Some(color);
            }
        }
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let x = u16::try_from(x).ok().filter(|&x| x < self.width)?;
        let y = u16::try_from(y).ok().filter(|&y| y < self.height)?;
        Some(usize::from(y) * usize::from(self.width) + usize::from(x))
    }
}

/// The pixels of a line whose major axis runs from `start` to `end` on a
/// grid `len` long, as `(major, minor)` pairs, walking only the steps whose
/// major coordinate is on the grid.
///
/// Step `i`'s minor coordinate is the exact slope rounded half up, so it is
/// a function of `i` alone. The products need 128 bits: both deltas can be
/// nearly 2³².
fn line_steps(
    (start, end, len): (i64, i64, i64),
    (minor_start, minor_end): (i64, i64),
) -> impl Iterator<Item = (i64, i64)> {
    let steps = (end - start).abs();
    let direction = if end < start { -1 } else { 1 };
    // Steps `i` with `0 <= start + direction * i < len`.
    let (first, last) = if direction > 0 {
        (-start, len - 1 - start)
    } else {
        (start - (len - 1), start)
    };
    let (first, last) = (first.max(0), last.min(steps));
    let minor_delta = i128::from(minor_end - minor_start);
    let denominator = 2 * i128::from(steps.max(1));
    (first..=last).map(move |i| {
        let rounded = (2 * i128::from(i) * minor_delta + i128::from(steps)).div_euclid(denominator);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "lies between minor_start and minor_end"
        )]
        let minor = minor_start + rounded as i64;
        (start + direction * i, minor)
    })
}

/// The grid rows a circle crosses, top to bottom: each row's `y`, the
/// half-width of its span, and the half-widths of the rows above and below
/// (`None` where a neighbour row is outside the circle). A negative radius
/// crosses none.
///
/// A pixel is inside when `dx² + dy² <= r² + r`: the `+ r` rounds the edge
/// out to half a pixel past the radius, so the four poles are not single
/// pixels poking out. Rows off a grid `height` tall are never visited, so the
/// cost is the grid's height whatever the radius.
fn circle_rows(
    cy: i32,
    radius: i32,
    height: u16,
) -> impl Iterator<Item = (i64, i64, Option<i64>, Option<i64>)> {
    let (cy, radius) = (i64::from(cy), i64::from(radius));
    let limit = radius * radius + radius;
    // `u64::isqrt` is exact, where a float square root is not.
    let half_width = move |dy: i64| {
        u64::try_from(limit - dy * dy)
            .ok()
            .map(|left| left.isqrt().cast_signed())
    };
    let top = (cy - radius).max(0);
    let bottom = (cy + radius).min(i64::from(height) - 1);
    (top..=bottom).filter_map(move |y| {
        let dy = y - cy;
        half_width(dy).map(|half| (y, half, half_width(dy - 1), half_width(dy + 1)))
    })
}

/// [`Pixels`] that only draw — an ordinary ratatui [`Widget`] with no events.
///
/// **Usable in any ratatui app.** Nothing here depends on
/// [`Ratcn`](crate::runtime::Ratcn) or the component layer — it is an ordinary
/// [`Widget`], so `frame.render_widget(...)` is all it needs.
///
/// The grid's top-left pixel lands on the area's top-left cell, and whatever
/// does not fit is cut off. A cell whose two pixels are both transparent is
/// left exactly as it was; a cell with one transparent pixel keeps its
/// background there.
///
/// ```
/// use ratatui::{buffer::Buffer, layout::Rect, style::Color, widgets::Widget};
/// use ratcn::{CanvasWidget, Pixels};
///
/// let area = Rect::new(0, 0, 20, 5);
/// let mut pixels = Pixels::for_area(area);
/// pixels.line(0, 0, 19, 9, Color::Red);
///
/// let mut buf = Buffer::empty(area);
/// CanvasWidget::new(&pixels).render(area, &mut buf);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasWidget<'a> {
    pixels: &'a Pixels,
}

impl<'a> CanvasWidget<'a> {
    /// Paint `pixels`.
    #[must_use]
    pub const fn new(pixels: &'a Pixels) -> Self {
        Self { pixels }
    }
}

impl Widget for CanvasWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        // The grid's origin stays at the area's corner even where the buffer
        // cuts the area off, so only the visible part is walked.
        let visible = area.intersection(buf.area);
        for cell_y in visible.top()..visible.bottom() {
            for cell_x in visible.left()..visible.right() {
                let x = i32::from(cell_x - area.x);
                let y = 2 * i32::from(cell_y - area.y);
                let Some((symbol, fg, bg)) = half_block(self.pixels, x, y) else {
                    continue;
                };
                let Some(cell) = buf.cell_mut(Position::new(cell_x, cell_y)) else {
                    continue;
                };
                cell.set_char(symbol).set_fg(fg);
                cell.modifier = Modifier::empty();
                if let Some(bg) = bg {
                    cell.set_bg(bg);
                }
            }
        }
    }
}

/// The glyph for the cell whose upper pixel is `(x, y)`: its symbol,
/// foreground, and background, where `None` keeps the cell's own. `None`
/// for a cell whose pixels are both transparent, which is left as it was.
///
/// The upper pixel is a `▀`'s foreground and the lower its background. A
/// transparent half keeps the cell's background, which is why the lone lower
/// pixel draws as `▄` instead.
fn half_block(pixels: &Pixels, x: i32, y: i32) -> Option<(char, Color, Option<Color>)> {
    Some(match (pixels.get(x, y), pixels.get(x, y + 1)) {
        (None, None) => return None,
        (Some(upper), Some(lower)) if upper == lower => (' ', Color::Reset, Some(upper)),
        (Some(upper), Some(lower)) => ('▀', upper, Some(lower)),
        (Some(upper), None) => ('▀', upper, None),
        (None, Some(lower)) => ('▄', lower, None),
    })
}

/// A pointer event on a [`Canvas`], in pixels rather than cells.
///
/// A terminal reports the pointer by cell, and a cell holds two pixels, so
/// `y` is always the upper of the two: even, with `y + 1` under the pointer
/// too. While a press the canvas answered is held, the pointer may leave the
/// canvas, and `x` and `y` follow it off the grid — negative, or past its
/// size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasMouse {
    /// What the pointer did.
    pub kind: MouseKind,
    /// Pixel column, 0 at the canvas's left edge.
    pub x: i32,
    /// Pixel row, 0 at the canvas's top edge. Always even; see above.
    pub y: i32,
    /// Ctrl/Alt/Shift state during the event.
    pub modifiers: Modifiers,
}

type DrawFn<S> = Box<dyn Fn(&S, &mut Pixels)>;
type OnMouseFn<M> = Box<dyn Fn(CanvasMouse) -> Option<M>>;
type OnKeyFn<M> = Box<dyn Fn(KeyEvent) -> Option<M>>;

/// A drawing surface: pixels you draw from app state each frame, with the
/// pointer reported in pixel coordinates.
///
/// `draw` receives app state and a fresh transparent [`Pixels`] grid sized to
/// the canvas — one pixel per column, two per row. It runs once per frame, so
/// an animation is app state that changes over time in a host that keeps
/// rendering. The area must fit [`Pixels::for_area`].
///
/// [`on_mouse`](Self::on_mouse) hears every pointer event on the canvas and
/// [`on_key`](Self::on_key) every key while it is focused, and
/// [`on_key_release`](Self::on_key_release) every key let go; each answers
/// with a message or `None`. A canvas takes focus only with a key handler.
///
/// A primary press the canvas answers with a message is the canvas's, and
/// does not also move focus to it. Answer [`MouseKind::Click`] instead where
/// a click should both act and focus.
///
/// ```
/// # use ratatui::{layout::Rect, style::Color};
/// # use ratcn::{Canvas, runtime::{DeclareCtx, MouseButton, MouseKind}};
/// # struct State { ball: (i32, i32) }
/// # enum Msg { Clicked(i32, i32) }
/// # fn declare(ctx: &mut DeclareCtx<'_, State, Msg>, area: Rect) {
/// ctx.component(
///     "board",
///     Canvas::new(|state: &State, pixels| {
///         pixels.fill(Color::Rgb(10, 10, 30));
///         pixels.fill_circle(state.ball.0, state.ball.1, 3, Color::Rgb(255, 200, 0));
///     })
///     .on_mouse(|mouse| match mouse.kind {
///         MouseKind::Click(MouseButton::Left) => Some(Msg::Clicked(mouse.x, mouse.y)),
///         _ => None,
///     }),
///     area,
/// );
/// # }
/// ```
pub struct Canvas<S, M> {
    draw: DrawFn<S>,
    on_mouse: Option<OnMouseFn<M>>,
    on_key: Option<OnKeyFn<M>>,
    on_key_release: Option<OnKeyFn<M>>,
}

impl<S, M> fmt::Debug for Canvas<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Canvas")
            .field("on_mouse", &self.on_mouse.is_some())
            .field("on_key", &self.on_key.is_some())
            .field("on_key_release", &self.on_key_release.is_some())
            .finish_non_exhaustive()
    }
}

impl<S, M> Canvas<S, M> {
    /// A canvas painted by `draw` each frame.
    #[must_use]
    pub fn new(draw: impl Fn(&S, &mut Pixels) + 'static) -> Self {
        Self {
            draw: Box::new(draw),
            on_mouse: None,
            on_key: None,
            on_key_release: None,
        }
    }

    /// Hear the pointer: presses, releases, clicks, drags, motion, and the
    /// wheel, in pixel coordinates. Return `None` to let an event pass.
    ///
    /// A press answered with a message captures the pointer until its
    /// release, so a drag that wanders off the canvas still reports here. A
    /// captured press that moves ends in [`MouseKind::DragEnd`], never a
    /// click; leave the press unanswered and act on the click when the
    /// pointer may drift.
    ///
    /// The runtime makes the click or the drag's end from the release, after
    /// it, and a release answered with a message is followed by neither.
    /// Answer `Up` only where neither is wanted, as when ending a captured
    /// stroke; otherwise act on [`MouseKind::Click`] and
    /// [`MouseKind::DragEnd`].
    #[must_use]
    pub fn on_mouse(mut self, on_mouse: impl Fn(CanvasMouse) -> Option<M> + 'static) -> Self {
        self.on_mouse = Some(Box::new(on_mouse));
        self
    }

    /// Hear keys while the canvas is focused, which this makes it able to be.
    /// Return `None` to let a key pass, so Tab still moves focus on.
    /// To consume a key without changing state, return a no-op message.
    #[must_use]
    pub fn on_key(mut self, on_key: impl Fn(KeyEvent) -> Option<M> + 'static) -> Self {
        self.on_key = Some(Box::new(on_key));
        self
    }

    /// Hear releases of keys pressed while this canvas had focus, even if
    /// focus moves before release. This makes the canvas focusable.
    /// Return `None` to let a release pass.
    ///
    /// Releases arrive only where the backend reports them, which most
    /// terminals do only when asked; see [`Event::KeyRelease`].
    #[must_use]
    pub fn on_key_release(
        mut self,
        on_key_release: impl Fn(KeyEvent) -> Option<M> + 'static,
    ) -> Self {
        self.on_key_release = Some(Box::new(on_key_release));
        self
    }
}

impl<S: 'static, M: 'static> Component<S, M> for Canvas<S, M> {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, S, M>) {
        // A canvas is one node: the pixels it paints and the events it hears.
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let area = ctx.area();
        let mut pixels = Pixels::for_area(area);
        (self.draw)(ctx.state(), &mut pixels);
        // A clipped layer provides only the visible buffer. Keep the same
        // origin as the pointer, even when the top or left edge is hidden.
        ctx.with_buffer(area, |_, buf| CanvasWidget::new(&pixels).render(area, buf));
    }

    fn handle_event(
        &mut self,
        event: &Event,
        _state: &S,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        let message = match event {
            Event::Mouse(mouse) => {
                let Some(on_mouse) = &self.on_mouse else {
                    return EventResult::Ignored;
                };
                let area = ctx.area();
                let message = on_mouse(CanvasMouse {
                    kind: mouse.kind,
                    x: i32::from(mouse.column) - i32::from(area.x),
                    y: 2 * (i32::from(mouse.row) - i32::from(area.y)),
                    modifiers: mouse.modifiers,
                });
                // A press the app answered starts a stroke it wants to follow,
                // off the canvas if need be. One it let pass is left to the
                // runtime: still a click if it drifts, still a drag for an
                // ancestor that wants one.
                if let MouseKind::Down(button) = mouse.kind
                    && message.is_some()
                {
                    ctx.capture_pointer(button);
                }
                message
            }
            Event::Key(key) => self.on_key.as_ref().and_then(|on_key| on_key(*key)),
            Event::KeyRelease(key) => self
                .on_key_release
                .as_ref()
                .and_then(|on_key_release| on_key_release(*key)),
            _ => None,
        };
        message.map_or(EventResult::Ignored, EventResult::Emit)
    }

    fn scope_options(&self, _state: &S) -> ScopeOptions {
        ScopeOptions::default()
            .focusable(self.on_key.is_some() || self.on_key_release.is_some())
            .key_releases(self.on_key_release.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{FocusState, KeyCode, MouseButton, Ratcn};
    use crate::test_support::{Driver, key, mouse, release};

    const RED: Color = Color::Rgb(255, 0, 0);
    const BLUE: Color = Color::Rgb(0, 0, 255);

    /// The grid as rows of `#` (colored) and `.` (transparent), so a shape's
    /// outline can be read straight off the assertion.
    fn picture(pixels: &Pixels) -> Vec<String> {
        (0..i32::from(pixels.height()))
            .map(|y| {
                (0..i32::from(pixels.width()))
                    .map(|x| if pixels.get(x, y).is_some() { '#' } else { '.' })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_grid_covering_an_area_has_two_pixels_per_row() {
        let pixels = Pixels::for_area(Rect::new(3, 4, 10, 5));
        assert_eq!((pixels.width(), pixels.height()), (10, 10));
    }

    #[test]
    #[should_panic(expected = "canvas height exceeds u16")]
    fn an_unrepresentable_grid_is_rejected_instead_of_losing_rows() {
        let _ = Pixels::for_area(Rect::new(0, 0, 1, 32_768));
    }

    #[test]
    #[should_panic(expected = "canvas exceeds the pixel limit")]
    fn an_oversized_grid_is_rejected_before_allocation() {
        let _ = Pixels::new(4096, 4097);
    }

    #[test]
    fn a_clipped_layer_draws_the_pixel_reported_by_the_pointer() {
        let area = Rect::new(0, 0, 6, 3);
        let frame = Rect::new(2, 1, 4, 2);
        let mut buf = Buffer::empty(frame);
        let mut ui = Ratcn::new();
        ui.render_into(&mut buf, frame, &(), &crate::Theme::default_dark(), |ctx| {
            let canvas = Canvas::new(|(): &(), pixels| {
                pixels.set(0, 0, RED);
                pixels.set(2, 2, BLUE);
            })
            .on_mouse(|m| Some((m.x, m.y)));
            ctx.modal("canvas", canvas, area);
        });
        assert_eq!(buf[(2, 1)].fg, BLUE);
        assert_eq!(
            ui.handle_event(mouse(MouseKind::Moved, 2, 1), &()),
            EventResult::Emit((2, 2))
        );
    }

    #[test]
    fn drawing_off_the_grid_is_clipped_rather_than_an_error() {
        // Games move things past the edges; the grid must take that quietly.
        let mut pixels = Pixels::new(4, 4);
        pixels.set(-1, 0, RED);
        pixels.set(4, 0, RED);
        pixels.set(0, i32::MAX, RED);
        pixels.fill_rect(-10, -10, 12, 11, RED);
        pixels.line(-5, 3, 10, 3, RED);
        assert_eq!(picture(&pixels), ["##..", "....", "....", "####"]);
        assert_eq!(pixels.get(-1, 0), None);
    }

    #[test]
    fn a_line_includes_both_ends_in_either_direction() {
        let mut forward = Pixels::new(5, 3);
        forward.line(0, 0, 4, 2, RED);
        let mut backward = Pixels::new(5, 3);
        backward.line(4, 2, 0, 0, RED);
        assert_eq!(picture(&forward), ["#....", ".##..", "...##"]);
        // The same pixels whichever end the line starts from.
        assert_eq!(picture(&backward), picture(&forward));
    }

    #[test]
    fn rectangles_outline_or_fill_exactly_their_size() {
        let mut pixels = Pixels::new(6, 5);
        pixels.rect(1, 1, 4, 3, RED);
        assert_eq!(
            picture(&pixels),
            ["......", ".####.", ".#..#.", ".####.", "......"]
        );
        pixels.clear();
        pixels.fill_rect(1, 1, 2, 2, RED);
        pixels.rect(0, 0, 0, 3, RED);
        assert_eq!(
            picture(&pixels),
            ["......", ".##...", ".##...", "......", "......"]
        );
    }

    #[test]
    fn circles_are_symmetric() {
        let mut outline = Pixels::new(9, 9);
        outline.circle(4, 4, 3, RED);
        let rows = picture(&outline);
        let flipped: Vec<String> = rows.iter().rev().cloned().collect();
        let mirrored: Vec<String> = rows.iter().map(|row| row.chars().rev().collect()).collect();
        assert_eq!(rows, flipped);
        assert_eq!(rows, mirrored);
        assert_eq!(rows[1], "...###...");
    }

    #[test]
    fn each_cell_paints_its_upper_and_lower_pixel_and_keeps_transparent_halves() {
        let mut pixels = Pixels::new(4, 2);
        pixels.set(0, 0, RED); // upper only
        pixels.set(1, 1, BLUE); // lower only
        pixels.set(2, 0, RED); // both, different
        pixels.set(2, 1, BLUE);
        pixels.set(3, 0, BLUE); // both, same
        pixels.set(3, 1, BLUE);

        let area = Rect::new(0, 0, 5, 1);
        let mut buffer = Buffer::empty(area);
        buffer.set_string(
            0,
            0,
            "abcde",
            ratatui::style::Style::default().bg(Color::Green),
        );
        CanvasWidget::new(&pixels).render(area, &mut buffer);

        let cell = |x: u16| buffer.cell((x, 0)).expect("cell");
        assert_eq!(
            (cell(0).symbol(), cell(0).fg, cell(0).bg),
            ("▀", RED, Color::Green)
        );
        assert_eq!(
            (cell(1).symbol(), cell(1).fg, cell(1).bg),
            ("▄", BLUE, Color::Green)
        );
        assert_eq!((cell(2).symbol(), cell(2).fg, cell(2).bg), ("▀", RED, BLUE));
        assert_eq!((cell(3).symbol(), cell(3).bg), (" ", BLUE));
        // Past the grid, and anywhere both pixels are transparent, the cell
        // is what was there.
        assert_eq!((cell(4).symbol(), cell(4).bg), ("e", Color::Green));
    }

    #[test]
    fn a_pixel_clears_the_styling_of_the_cell_it_lands_on() {
        // Reversed or bold text beneath would swap or distort the pixel's
        // colors.
        let mut pixels = Pixels::new(1, 2);
        pixels.set(0, 0, RED);
        let area = Rect::new(0, 0, 1, 1);
        let mut buffer = Buffer::empty(area);
        buffer.set_style(
            area,
            ratatui::style::Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD),
        );
        CanvasWidget::new(&pixels).render(area, &mut buffer);
        assert_eq!(
            buffer.cell((0, 0)).expect("cell").modifier,
            Modifier::empty()
        );
    }

    #[test]
    fn extreme_coordinates_neither_overflow_nor_cost_their_size() {
        // "Hang over an edge without checking" has to hold for any i32. Each
        // of these overflowed in i32 arithmetic, or walked every off-grid
        // pixel, which at these sizes would never finish.
        let mut pixels = Pixels::new(8, 6);
        pixels.line(i32::MIN, 0, i32::MAX, 0, RED);
        pixels.line(i32::MIN, i32::MIN, i32::MAX, i32::MAX, RED);
        pixels.rect(i32::MAX, 0, i32::MAX, 2, RED);
        pixels.rect(i32::MIN, i32::MIN, i32::MAX, i32::MAX, RED);
        pixels.fill_rect(i32::MIN, i32::MIN, i32::MAX, i32::MAX, RED);
        pixels.circle(i32::MAX, 0, i32::MAX, RED);
        pixels.circle(4, 3, i32::MAX, RED);
        pixels.fill_circle(i32::MIN, i32::MIN, i32::MAX, RED);
        // The first line runs along row 0 across the whole grid.
        assert_eq!(picture(&pixels)[0], "########");
    }

    #[test]
    fn an_edge_cutting_a_line_never_moves_the_pixels_left_on_the_grid() {
        // In an animation, an end crossing an edge must not make the rest of
        // the line jump or flicker. Compare against the same lines drawn on a
        // grid large enough that nothing is cut, then cropped.
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        let mut coordinate = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            i32::try_from(seed % 61).expect("small") - 30
        };
        for _ in 0..5_000 {
            let (x0, y0, x1, y1) = (coordinate(), coordinate(), coordinate(), coordinate());
            let mut cut = Pixels::new(10, 8);
            cut.line(x0, y0, x1, y1, RED);
            let mut whole = Pixels::new(80, 80);
            whole.line(x0 + 35, y0 + 35, x1 + 35, y1 + 35, RED);
            for y in 0..8 {
                for x in 0..10 {
                    assert_eq!(
                        cut.get(x, y),
                        whole.get(x + 35, y + 35),
                        "line ({x0}, {y0}) -> ({x1}, {y1}) at ({x}, {y})"
                    );
                }
            }
        }
    }

    #[test]
    fn a_filled_circle_stays_inside_its_outline() {
        // A filled disc with a rim in another color must not grow corner
        // nubs past the rim: the fill is exactly the outline plus what it
        // encloses.
        for radius in 0..30 {
            let size = u16::try_from(2 * radius + 3).expect("small radius");
            let center = radius + 1;
            let mut outline = Pixels::new(size, size);
            outline.circle(center, center, radius, RED);
            let mut filled = Pixels::new(size, size);
            filled.fill_circle(center, center, radius, RED);
            for y in 0..i32::from(size) {
                for x in 0..i32::from(size) {
                    let on_rim = outline.get(x, y).is_some();
                    let in_fill = filled.get(x, y).is_some();
                    assert!(
                        !on_rim || in_fill,
                        "r={radius}: rim ({x}, {y}) outside the fill"
                    );
                    if in_fill && !on_rim {
                        let enclosed = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                            .iter()
                            .all(|(dx, dy)| filled.get(x + dx, y + dy).is_some());
                        assert!(enclosed, "r={radius}: fill ({x}, {y}) past the rim");
                    }
                }
            }
        }
    }

    #[test]
    fn a_widget_cut_off_by_the_buffer_keeps_its_origin_at_the_area_corner() {
        // Rendering into a sub-buffer that starts inside the area must cut
        // the grid off, not slide it over.
        let mut pixels = Pixels::new(4, 4);
        pixels.set(2, 2, RED);
        let mut buffer = Buffer::empty(Rect::new(2, 1, 4, 4));
        CanvasWidget::new(&pixels).render(Rect::new(0, 0, 4, 2), &mut buffer);
        assert_eq!(buffer.cell((2, 1)).expect("cell").fg, RED);
        assert_eq!(buffer.cell((3, 1)).expect("cell").symbol(), " ");
    }

    #[derive(Default)]
    struct State {
        focus: FocusState,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Focus(FocusState),
        Mouse(CanvasMouse),
        Key(KeyCode),
        Released(KeyCode),
    }

    fn driver() -> Driver<State, Msg> {
        Driver::with(
            Ratcn::new().focus(|state: &State| &state.focus, Msg::Focus),
            20,
            10,
        )
    }

    /// Where the tests' canvas sits: 6 × 3 cells at (4, 2).
    const AREA: Rect = Rect::new(4, 2, 6, 3);

    /// A canvas at [`AREA`] that hears the pointer and, with `keys`, only
    /// character keys.
    fn render(driver: &mut Driver<State, Msg>, state: &State, keys: bool) {
        driver.render(state, |ctx| {
            let mut canvas = Canvas::new(|_: &State, pixels: &mut Pixels| {
                // Mark the corners, proving the grid is sized to the area.
                let (right, bottom) = (
                    i32::from(pixels.width()) - 1,
                    i32::from(pixels.height()) - 1,
                );
                pixels.set(0, 0, RED);
                pixels.set(right, bottom, BLUE);
            })
            .on_mouse(|mouse| Some(Msg::Mouse(mouse)));
            if keys {
                canvas = canvas.on_key(|key| match key.code {
                    KeyCode::Char(_) => Some(Msg::Key(key.code)),
                    _ => None,
                });
            }
            ctx.component("canvas", canvas, AREA);
        });
    }

    fn pointer(message: EventResult<Msg>) -> (MouseKind, i32, i32) {
        match message {
            EventResult::Emit(Msg::Mouse(mouse)) => (mouse.kind, mouse.x, mouse.y),
            other => panic!("expected a canvas mouse message, got {other:?}"),
        }
    }

    #[test]
    fn draw_gets_a_grid_exactly_covering_the_canvas() {
        let mut driver = driver();
        let state = State::default();
        render(&mut driver, &state, false);
        assert_eq!(
            (driver.cell(4, 2).symbol(), driver.cell(4, 2).fg),
            ("▀", RED)
        );
        assert_eq!(
            (driver.cell(9, 4).symbol(), driver.cell(9, 4).fg),
            ("▄", BLUE)
        );
    }

    #[test]
    fn the_pointer_arrives_in_pixels_relative_to_the_canvas() {
        let mut driver = driver();
        let state = State::default();
        render(&mut driver, &state, false);
        let left = MouseButton::Left;
        assert_eq!(
            pointer(driver.event(mouse(MouseKind::Moved, 6, 3), &state)),
            (MouseKind::Moved, 2, 2)
        );
        assert_eq!(
            pointer(driver.event(mouse(MouseKind::Down(left), 4, 2), &state)),
            (MouseKind::Down(left), 0, 0)
        );
        assert_eq!(
            pointer(driver.event(mouse(MouseKind::Up(left), 4, 2), &state)),
            (MouseKind::Up(left), 0, 0)
        );
        assert_eq!(
            pointer(driver.event(mouse(MouseKind::Click(left), 4, 2), &state)),
            (MouseKind::Click(left), 0, 0)
        );
    }

    #[test]
    fn a_drag_that_leaves_the_canvas_keeps_reporting_past_its_edges() {
        // A stroke or an aim that overshoots the canvas must not go silent.
        let mut driver = driver();
        let state = State::default();
        render(&mut driver, &state, false);
        let left = MouseButton::Left;
        let _ = driver.event(mouse(MouseKind::Down(left), 5, 3), &state);
        assert_eq!(
            pointer(driver.event(mouse(MouseKind::Moved, 1, 0), &state)),
            (MouseKind::Drag(left), -3, -4)
        );
        assert_eq!(
            pointer(driver.event(mouse(MouseKind::Up(left), 15, 8), &state)),
            (MouseKind::Up(left), 11, 12)
        );
    }

    #[test]
    fn a_press_left_unanswered_is_not_captured_and_still_clicks_after_drifting() {
        // Capture is for strokes the app follows. A press it let pass must
        // behave as anywhere else: a release after a small drift is a click.
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            let canvas = Canvas::new(|_: &State, _: &mut Pixels| {}).on_mouse(|mouse| {
                matches!(mouse.kind, MouseKind::Click(_)).then_some(Msg::Mouse(mouse))
            });
            ctx.component("canvas", canvas, AREA);
        });
        let left = MouseButton::Left;
        assert_eq!(
            driver.event(mouse(MouseKind::Down(left), 5, 3), &state),
            EventResult::Ignored
        );
        let _ = driver.event(mouse(MouseKind::Moved, 6, 3), &state);
        // The runtime synthesizes the click from the release.
        assert_eq!(
            pointer(driver.event(mouse(MouseKind::Up(left), 6, 3), &state)),
            (MouseKind::Click(left), 2, 2)
        );
    }

    #[test]
    fn keys_reach_a_focused_canvas_and_unanswered_keys_pass() {
        let mut driver = driver();
        let state = State::default();
        // The default focus lands on the first focusable component, which a
        // canvas is once it hears keys.
        render(&mut driver, &state, true);
        assert_eq!(
            driver.event(key(KeyCode::Char('x')), &state),
            EventResult::Emit(Msg::Key(KeyCode::Char('x')))
        );
        assert_eq!(driver.event(key(KeyCode::Up), &state), EventResult::Ignored);
    }

    #[test]
    fn releases_reach_only_their_own_handler_and_unanswered_releases_pass() {
        // A held key is tracked from its press to its release, so a release
        // must never pass for a press: a canvas hearing only presses ignores
        // it, and one hearing releases tells it apart.
        let mut driver = driver();
        let state = State::default();
        render(&mut driver, &state, true);
        let _ = driver.event(key(KeyCode::Char('x')), &state);
        assert_eq!(
            driver.event(release(KeyCode::Char('x')), &state),
            EventResult::Ignored
        );

        driver.render(&state, |ctx| {
            let canvas = Canvas::new(|_: &State, _: &mut Pixels| {})
                .on_key(|key| Some(Msg::Key(key.code)))
                .on_key_release(|key| match key.code {
                    KeyCode::Char(_) => Some(Msg::Released(key.code)),
                    _ => None,
                });
            ctx.component("canvas", canvas, Rect::new(4, 2, 6, 3));
        });
        assert_eq!(
            driver.event(key(KeyCode::Char('w')), &state),
            EventResult::Emit(Msg::Key(KeyCode::Char('w')))
        );
        assert_eq!(
            driver.event(release(KeyCode::Char('w')), &state),
            EventResult::Emit(Msg::Released(KeyCode::Char('w')))
        );
        let _ = driver.event(key(KeyCode::Up), &state);
        assert_eq!(
            driver.event(release(KeyCode::Up), &state),
            EventResult::Ignored
        );
    }

    #[test]
    fn a_release_handler_alone_makes_a_canvas_focusable() {
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            let canvas = Canvas::new(|_: &State, _: &mut Pixels| {})
                .on_key_release(|key| Some(Msg::Released(key.code)));
            ctx.component("canvas", canvas, Rect::new(4, 2, 6, 3));
        });
        assert_eq!(
            driver.event(key(KeyCode::Char('w')), &state),
            EventResult::Ignored
        );
        assert_eq!(
            driver.event(release(KeyCode::Char('w')), &state),
            EventResult::Emit(Msg::Released(KeyCode::Char('w')))
        );
    }

    #[test]
    fn without_handlers_a_canvas_is_neither_focusable_nor_heard() {
        let mut driver = driver();
        let state = State::default();
        driver.render(&state, |ctx| {
            ctx.component(
                "canvas",
                Canvas::new(|_: &State, _: &mut Pixels| {}),
                Rect::new(0, 0, 4, 2),
            );
        });
        assert_eq!(
            driver.event(key(KeyCode::Tab), &state),
            EventResult::Ignored
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 1, 1), &state),
            EventResult::Ignored
        );
    }
}
