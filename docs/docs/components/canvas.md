---
description: "A pixel drawing surface for Ratatui apps: two half-block pixels per cell, each in its own color, with points, lines, rectangles, circles, and pointer events in pixel coordinates."
---

# Canvas

A drawing surface made of pixels. Every cell holds two of them, stacked
vertically and drawn as a half-block (`▀`), each in its own color, so a canvas
40 cells wide and 15 rows tall is a 40 × 30 pixel grid.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 420px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p canvas</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/canvas-demo/index.html" title="ratcn canvas demo"></iframe>
  </div>
</div>

```rust
use ratatui::style::Color;
use ratcn::{
    Canvas, Pixels,
    runtime::{MouseButton, MouseKind},
};

// In draw(), declare the canvas and draw into it from app state:
ctx.component(
    "board",
    Canvas::new(|state: &State, pixels: &mut Pixels| {
        pixels.fill(Color::Rgb(10, 10, 30));
        pixels.fill_circle(state.ball.x, state.ball.y, 3, Color::Rgb(255, 200, 0));
    })
    .on_mouse(|mouse| match mouse.kind {
        MouseKind::Click(MouseButton::Left) => Some(Msg::Clicked(mouse.x, mouse.y)),
        _ => None,
    }),
    area,
);
```

The draw closure runs once per frame with a transparent grid exactly covering
the canvas and the app state to draw from. Nothing carries over from the last
frame: what the canvas shows is whatever your state says it should. An
animation is state that changes over time, plus a host that keeps rendering.

## Drawing

`Pixels` is the whole drawing API. Coordinates start at the top-left pixel,
with `y` growing down, and anything drawn off the grid is clipped, so a shape
can hang over an edge.

| Method | Draws |
|---|---|
| `set(x, y, color)`, `erase(x, y)`, `get(x, y)` | One pixel |
| `line(x0, y0, x1, y1, color)` | A straight line, both ends included |
| `rect(x, y, w, h, color)`, `fill_rect(...)` | A rectangle, outlined or filled |
| `circle(cx, cy, r, color)`, `fill_circle(...)` | A circle, outlined or filled |
| `fill(color)`, `clear()` | Every pixel |

A completely unset cell leaves the underlying glyph and colors intact. Drawing
even one pixel replaces the glyph. Unset pixels in that cell show its previous
background, not the pixels of a canvas below. Draw into one `Pixels` grid for
pixel-by-pixel layering.

Anything declared after the canvas paints over it, so buttons,
dialogs, and toasts layer on a canvas the way they layer on anything else. A
component that only sets a background over a canvas still shows its glyphs; use
ratatui's `Clear` first, as the demo's toolbar does.

There are no sprites, images, text, or collision. Those belong to whatever you
build on top, and `set` is enough to build them.

## The pointer

`.on_mouse(...)` hears every pointer event on the canvas, as a `CanvasMouse`
whose `x` and `y` are pixels from the canvas's top-left corner. Return a
message, or `None` to let the event pass.

A terminal reports the pointer by cell, not by pixel, so `y` is always the
upper of the cell's two pixels.

A press you answer with a message captures the pointer until its release, so a
drag that leaves the canvas keeps reporting, with coordinates past its edges.
A captured press that moves ends as a drag, never a click. When you only want
clicks, leave the press unanswered and answer the click: a pointer that drifts
a cell while pressed still clicks.

The runtime makes the click and the drag's end from the release, and a
release you answer is followed by neither. Answer the release only to end a
stroke you captured; otherwise act on the click or the drag's end.

## Keys and focus

`.on_key(...)` hears keys while the canvas is focused, and makes it focusable.
Return `None` for keys you don't use, so Tab still moves focus on.
To consume a key without changing app state, return a no-op message.

`.on_key_release(...)` hears keys let go, so a game can move while a key is
held and stop when it is released. The terminal has to be asked for releases;
see [Key releases](../concepts/keyboard#key-releases).

A press the canvas answers with a message doesn't also move focus to it. Answer
the click instead, or leave the press unanswered, when a click should focus the
canvas too.

## Paint-only

`CanvasWidget` paints a `Pixels` grid in any ratatui app, with no runtime:

```rust
use ratcn::{CanvasWidget, Pixels};

let mut pixels = Pixels::for_area(area);
pixels.line(0, 0, 20, 10, Color::Red);
frame.render_widget(CanvasWidget::new(&pixels), area);
```

## Limits

- Each pixel dimension must fit in `u16` (at most 32,767 cell rows in half
  blocks). The grid is limited to `Pixels::MAX_PIXELS` (16,777,216 pixels).
  Larger sizes panic before allocation rather than silently dropping pixels.
- Smooth gradients and shaders need a terminal with true color.
- Pixels are as wide as a cell and half as tall, so in most fonts they are
  close to square, but not exactly.

## Full API

See
[`Canvas`](https://docs.rs/ratcn/latest/ratcn/struct.Canvas.html),
[`Pixels`](https://docs.rs/ratcn/latest/ratcn/struct.Pixels.html),
[`CanvasMouse`](https://docs.rs/ratcn/latest/ratcn/struct.CanvasMouse.html),
and [`CanvasWidget`](https://docs.rs/ratcn/latest/ratcn/struct.CanvasWidget.html)
on docs.rs for the full API.
