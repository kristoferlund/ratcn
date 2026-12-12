---
description: "A pixel drawing surface for Ratatui apps: two half-block pixels per cell, each in its own color, with points, lines, rectangles, circles, and pointer events in pixel coordinates."
---

# Canvas

A drawing surface made of pixels. Each cell holds two pixels stacked vertically
as a half-block (`▀`), each with its own color, so a 40 × 15 cell canvas becomes
a 40 × 30 pixel grid.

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
    Canvas,
    runtime::{MouseButton, MouseKind},
};

// In draw(), declare the canvas and draw into it from app state:
ctx.component(
    "board",
    Canvas::new(|state: &State, pixels| {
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

Each frame, the draw closure receives your app state and a fresh transparent
`Pixels` grid sized to the canvas. Nothing carries over from the previous frame,
so the canvas always reflects your current state. Animation is state that
changes over time in a host that keeps rendering.

## Drawing

`Pixels` is the whole drawing API. Coordinates start at the top-left pixel,
with `y` growing down, and anything drawn off the grid is clipped so a shape can
hang over an edge without bounds checks.

| Method | Does |
|---|---|
| `set(x, y, color)`, `erase(x, y)`, `get(x, y)` | Read, color, or clear one pixel |
| `line(x0, y0, x1, y1, color)` | Draw a straight line, both ends included |
| `rect(x, y, w, h, color)`, `fill_rect(...)` | Draw a rectangle, outlined or filled |
| `circle(cx, cy, r, color)`, `fill_circle(...)` | Draw a circle, outlined or filled |
| `fill(color)`, `clear()` | Color or clear every pixel |

Cells whose pixels are all transparent leave whatever was painted beneath them
untouched. Once you draw any pixel in a cell, that cell's glyph is replaced and
its remaining transparent pixel shows the cell's previous background rather than
another canvas underneath. If you need pixel-by-pixel layering, draw everything
into one `Pixels` grid.

Anything declared after the canvas paints over it, so buttons, dialogs, and
toasts layer on top as usual. Because a background color alone leaves the
canvas's half-block glyphs visible underneath, clear the region with Ratatui's
`Clear` widget first, as the demo's toolbar does.

There are no sprites, images, text, or collision. Those belong to whatever you
build on top, and `set` is enough to build them.

## The pointer

`.on_mouse(...)` hears every pointer event on the canvas as a `CanvasMouse`
whose `x` and `y` are pixels from the canvas's top-left corner. Return `Some`
with a message to handle the event, or `None` to let it pass.

Terminals report pointer events by cell rather than by pixel, so `y` is always
the upper of the cell's two pixels.

Answering a press (`MouseKind::Down`) captures the pointer until release, so a
drag that leaves the canvas keeps reporting with coordinates past its edges. A
captured press that moves finishes as a drag (`MouseKind::DragEnd`), never a
click. When you only want clicks, leave `MouseKind::Down` returning `None` and
match `MouseKind::Click` instead; a pointer that drifts a cell while pressed
still registers as a click.

Because the runtime synthesizes `MouseKind::Click` and `MouseKind::DragEnd`
from the button release, answering `MouseKind::Up` consumes the release before
either can fire. Handle `MouseKind::Up` only when ending a captured stroke;
otherwise act on `MouseKind::Click` or `MouseKind::DragEnd`.

## Keys and focus

Adding `.on_key(...)` or `.on_key_release(...)` makes the canvas focusable.
`.on_key(...)` hears keys while the canvas is focused; return `None` for keys
you don't use so Tab still moves focus on, or return a no-op message to consume
a key without changing app state.

`.on_key_release(...)` hears keys let go, so a game can move while a key is
held and stop when it is released. The terminal has to be asked for releases;
see [Key releases](../concepts/keyboard#key-releases).

A mouse press (`MouseKind::Down`) that `on_mouse` answers with a message does
not also move focus to the canvas. Leave the press unanswered and handle
`MouseKind::Click` when clicking should focus the canvas as well.

## Paint-only widget

`CanvasWidget` paints a `Pixels` grid in any Ratatui app, with no runtime:

```rust
use ratatui::style::Color;
use ratcn::{CanvasWidget, Pixels};

let mut pixels = Pixels::for_area(area);
pixels.line(0, 0, 20, 10, Color::Red);
frame.render_widget(CanvasWidget::new(&pixels), area);
```

## Limits

- Each pixel dimension must fit in `u16` (at most 32,767 cell rows in
  half-blocks), and total pixels cannot exceed `Pixels::MAX_PIXELS` (16,777,216).
  Larger sizes panic before allocation rather than silently dropping pixels.
- Smooth gradients and shaders need a terminal with true color.
- A half-block pixel is one cell wide and half a cell tall, so in most fonts it
  is close to square, though not exact.

## Full API

See
[`Canvas`](https://docs.rs/ratcn/latest/ratcn/struct.Canvas.html),
[`Pixels`](https://docs.rs/ratcn/latest/ratcn/struct.Pixels.html),
[`CanvasMouse`](https://docs.rs/ratcn/latest/ratcn/struct.CanvasMouse.html),
and [`CanvasWidget`](https://docs.rs/ratcn/latest/ratcn/struct.CanvasWidget.html)
on docs.rs for the full API.
