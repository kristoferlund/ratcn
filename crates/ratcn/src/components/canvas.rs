//! A drawing surface of colored pixels, two to a cell.
//!
//! ```text
//! ▀▀▄▄  each cell is a half-block: the upper pixel is the glyph's
//! ▄▄▀▀  foreground, the lower pixel its background
//! ```
//!
//! Every cell shows two pixels stacked vertically, each in its own color, so
//! a 40 × 15 cell area is an 80 × 30 pixel grid. That is all this is: a grid
//! of [`Pixels`] you draw into with points, lines, rectangles, and circles,
//! and a component that paints it and reports the pointer in pixel
//! coordinates. Sprites, collision, and timing belong to whatever is built on
//! top.
//!
//! A pixel left unset is transparent: what was painted beneath shows through,
//! and anything declared after the canvas paints over it, so ordinary
//! components layer on a canvas the way they layer on anything else.
//!
//! Half-blocks are plain characters, so a canvas looks the same in any
//! terminal with true color, over SSH, and in the browser.

use std::{fmt, rc::Rc};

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pixels {
    width: u16,
    height: u16,
    colors: Vec<Option<Color>>,
}

impl Pixels {
    /// A transparent grid of `width` × `height` pixels.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            colors: vec![None; usize::from(width) * usize::from(height)],
        }
    }

    /// A transparent grid that exactly covers `area`: one pixel per column,
    /// two per row.
    #[must_use]
    pub fn for_area(area: Rect) -> Self {
        Self::new(area.width, area.height.saturating_mul(2))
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
        // Bresenham: step along both axes at once, letting the accumulated
        // error decide when the minor axis advances.
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let step_x = if x0 < x1 { 1 } else { -1 };
        let step_y = if y0 < y1 { 1 } else { -1 };
        let (mut x, mut y, mut error) = (x0, y0, dx + dy);
        loop {
            self.set(x, y, color);
            if x == x1 && y == y1 {
                break;
            }
            let doubled = 2 * error;
            if doubled >= dy {
                error += dy;
                x += step_x;
            }
            if doubled <= dx {
                error += dx;
                y += step_y;
            }
        }
    }

    /// The outline of the `width` × `height` rectangle whose top-left pixel is
    /// `(x, y)`. Nothing is drawn unless both sides are positive.
    pub fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Color) {
        if width <= 0 || height <= 0 {
            return;
        }
        let (right, bottom) = (x + width - 1, y + height - 1);
        self.line(x, y, right, y, color);
        self.line(x, bottom, right, bottom, color);
        self.line(x, y, x, bottom, color);
        self.line(right, y, right, bottom, color);
    }

    /// The `width` × `height` rectangle whose top-left pixel is `(x, y)`,
    /// filled.
    pub fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Color) {
        // Clip first, so a huge rectangle costs only the pixels on the grid.
        let left = x.max(0);
        let top = y.max(0);
        let right = x.saturating_add(width).min(i32::from(self.width));
        let bottom = y.saturating_add(height).min(i32::from(self.height));
        for row in top..bottom {
            for column in left..right {
                self.set(column, row, color);
            }
        }
    }

    /// The outline of the circle of `radius` pixels around `(cx, cy)`.
    pub fn circle(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        if radius < 0 {
            return;
        }
        // Midpoint circle: walk one eighth of the arc and mirror it.
        let (mut x, mut y, mut error) = (radius, 0, 1 - radius);
        while x >= y {
            for (px, py) in [(x, y), (y, x), (-y, x), (-x, y)] {
                self.set(cx + px, cy + py, color);
                self.set(cx - px, cy - py, color);
            }
            y += 1;
            if error < 0 {
                error += 2 * y + 1;
            } else {
                x -= 1;
                error += 2 * (y - x) + 1;
            }
        }
    }

    /// The circle of `radius` pixels around `(cx, cy)`, filled.
    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        if radius < 0 {
            return;
        }
        // `+ radius` rounds the edge out to where the outline above runs,
        // rather than leaving single pixels poking out at the four poles.
        let limit = radius * radius + radius;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= limit {
                    self.set(cx + dx, cy + dy, color);
                }
            }
        }
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let x = u16::try_from(x).ok().filter(|&x| x < self.width)?;
        let y = u16::try_from(y).ok().filter(|&y| y < self.height)?;
        Some(usize::from(y) * usize::from(self.width) + usize::from(x))
    }
}

/// [`Pixels`] that only draw — an ordinary ratatui [`Widget`] with no events.
///
/// The grid's top-left pixel lands on the area's top-left cell, and whatever
/// does not fit is cut off. A cell whose two pixels are both transparent is
/// left exactly as it was; a cell with one transparent pixel keeps its
/// background there.
#[derive(Debug, Clone, Copy)]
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
        let area = area.intersection(buf.area);
        let rows = area.height.min(self.pixels.height.div_ceil(2));
        let columns = area.width.min(self.pixels.width);
        for row in 0..rows {
            for column in 0..columns {
                let (x, y) = (i32::from(column), 2 * i32::from(row));
                let upper = self.pixels.get(x, y);
                let lower = self.pixels.get(x, y + 1);
                let Some(cell) = buf.cell_mut(Position::new(area.x + column, area.y + row)) else {
                    continue;
                };
                // The upper pixel is a `▀`'s foreground and the lower its
                // background. A transparent half keeps the cell's background,
                // which is why the lone lower pixel draws as `▄` instead.
                let (symbol, fg, bg) = match (upper, lower) {
                    (None, None) => continue,
                    (Some(upper), Some(lower)) if upper == lower => {
                        (" ", Color::Reset, Some(upper))
                    }
                    (Some(upper), Some(lower)) => ("▀", upper, Some(lower)),
                    (Some(upper), None) => ("▀", upper, None),
                    (None, Some(lower)) => ("▄", lower, None),
                };
                cell.set_symbol(symbol).set_fg(fg);
                cell.modifier = Modifier::empty();
                if let Some(bg) = bg {
                    cell.set_bg(bg);
                }
            }
        }
    }
}

/// A pointer event on a [`Canvas`], in pixels rather than cells.
///
/// A terminal reports the pointer by cell, and a cell holds two pixels, so
/// `y` is always the upper of the two: even, with `y + 1` under the pointer
/// too. While a press the canvas captured is held, the pointer may leave the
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

type DrawFn<S> = Rc<dyn Fn(&S, &mut Pixels)>;
type OnMouseFn<M> = Rc<dyn Fn(CanvasMouse) -> Option<M>>;
type OnKeyFn<M> = Rc<dyn Fn(KeyEvent) -> Option<M>>;

/// A drawing surface: pixels you draw from app state each frame, with the
/// pointer reported in pixel coordinates.
///
/// `draw` receives a transparent [`Pixels`] grid exactly covering the canvas
/// — one pixel per column, two per row — and app state to draw from. It runs
/// once per frame, so an animation is app state that changes over time and a
/// host that keeps rendering.
///
/// [`on_mouse`](Self::on_mouse) hears every pointer event on the canvas and
/// [`on_key`](Self::on_key) every key while it is focused; each answers with a
/// message or `None`. A canvas takes focus only with an `on_key` handler.
///
/// A primary press the canvas answers with a message is the canvas's, and
/// does not also move focus to it. Answer [`MouseKind::Click`] instead where
/// a click should both act and focus.
pub struct Canvas<S, M> {
    draw: DrawFn<S>,
    on_mouse: Option<OnMouseFn<M>>,
    on_key: Option<OnKeyFn<M>>,
}

impl<S, M> fmt::Debug for Canvas<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Canvas")
            .field("on_mouse", &self.on_mouse.is_some())
            .field("on_key", &self.on_key.is_some())
            .finish_non_exhaustive()
    }
}

impl<S, M> Canvas<S, M> {
    /// A canvas painted by `draw` each frame.
    #[must_use]
    pub fn new(draw: impl Fn(&S, &mut Pixels) + 'static) -> Self {
        Self {
            draw: Rc::new(draw),
            on_mouse: None,
            on_key: None,
        }
    }

    /// Hear the pointer: presses, releases, clicks, drags, motion, and the
    /// wheel, in pixel coordinates. Return `None` to let an event pass.
    ///
    /// A press on the canvas captures the pointer until its release, so a
    /// drag that wanders off the canvas still reports here.
    #[must_use]
    pub fn on_mouse(mut self, on_mouse: impl Fn(CanvasMouse) -> Option<M> + 'static) -> Self {
        self.on_mouse = Some(Rc::new(on_mouse));
        self
    }

    /// Hear keys while the canvas is focused, which this makes it able to be.
    /// Return `None` to let a key pass, so Tab still moves focus on.
    #[must_use]
    pub fn on_key(mut self, on_key: impl Fn(KeyEvent) -> Option<M> + 'static) -> Self {
        self.on_key = Some(Rc::new(on_key));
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
        ctx.widget(CanvasWidget::new(&pixels), area);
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
                if let MouseKind::Down(button) = mouse.kind {
                    ctx.capture_pointer(button);
                }
                let area = ctx.area();
                on_mouse(CanvasMouse {
                    kind: mouse.kind,
                    x: i32::from(mouse.column) - i32::from(area.x),
                    y: 2 * (i32::from(mouse.row) - i32::from(area.y)),
                    modifiers: mouse.modifiers,
                })
            }
            Event::Key(key) => self.on_key.as_ref().and_then(|on_key| on_key(*key)),
            _ => None,
        };
        message.map_or(EventResult::Ignored, EventResult::Emit)
    }

    fn scope_options(&self, _state: &S) -> ScopeOptions {
        ScopeOptions::default().focusable(self.on_key.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{FocusState, KeyCode, MouseButton, Ratcn};
    use crate::test_support::{Driver, key, mouse};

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
        assert_eq!(forward.get(0, 0), Some(RED));
        assert_eq!(backward.get(4, 2), Some(RED));
        assert_eq!(picture(&backward).concat().matches('#').count(), 5);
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
    fn circles_are_symmetric_and_the_fill_covers_the_outline() {
        let mut outline = Pixels::new(9, 9);
        outline.circle(4, 4, 3, RED);
        let rows = picture(&outline);
        let flipped: Vec<String> = rows.iter().rev().cloned().collect();
        let mirrored: Vec<String> = rows.iter().map(|row| row.chars().rev().collect()).collect();
        assert_eq!(rows, flipped);
        assert_eq!(rows, mirrored);
        assert_eq!(rows[1], "...###...");

        let mut filled = Pixels::new(9, 9);
        filled.fill_circle(4, 4, 3, RED);
        for y in 0..9 {
            for x in 0..9 {
                if outline.get(x, y).is_some() {
                    assert!(
                        filled.get(x, y).is_some(),
                        "outline pixel ({x}, {y}) unfilled"
                    );
                }
            }
        }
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

    #[derive(Default)]
    struct State {
        focus: FocusState,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Focus(FocusState),
        Mouse(CanvasMouse),
        Key(KeyCode),
    }

    fn driver() -> Driver<State, Msg> {
        Driver::with(
            Ratcn::new().focus(|state: &State| &state.focus, Msg::Focus),
            20,
            10,
        )
    }

    /// A 6 × 3 cell canvas at (4, 2), hearing everything but arrow-free keys.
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
            ctx.component("canvas", canvas, Rect::new(4, 2, 6, 3));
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
