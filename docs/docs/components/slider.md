---
description: "A whole-number slider for Ratatui apps: a horizontal track you step with the keyboard or drag with the mouse. Built for settings rows."
---

# Slider

A control for a whole number within a range. A one-row track fills the width
it is given, with a thumb at the current value: arrow keys step it, and a click
or drag sets it. It suits settings such as a volume or a column count, where
the position in the range matters as much as the exact number.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 300px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p slider</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/slider-demo/index.html" title="ratcn slider demo"></iframe>
  </div>
</div>

```rust
use ratcn::Slider;

ctx.component(
    "volume",
    Slider::new(0..=100)
        .step(5)
        .value(|state| state.volume, Msg::SetVolume),
    area,
);
```

The value is app-owned and arrives through `.value(read, on_change)`: `read`
returns the value shown each frame, and `on_change` receives the value the user
moved to. Without the binding the Slider paints at its minimum but is not
focusable and answers no events. The Slider shows no number, so paint the
label and the exact value beside it in your app.

## Choosing the scale

Values are whole numbers (`i32`) only; there are no fractional values. For a
decimal setting, slide over a scaled range and convert in your app: cents for
money, basis points for rates, or `0..=100` for a ratio read as
`f64::from(value) / 100.0`.

The step starts at the lower bound. For `0..=12` with `.step(5)`, the stops
are `0`, `5`, `10`, `12`; Left from `12` returns to `10`. The default step is
one. `.page_step(...)` sets how many steps Page Up and Page Down move, ten by
default, so `.page_step(100)` with `.step(5)` covers 500 units. A value outside
the range paints at the nearest end.

## The track

The track is one row high and fills its width. Before the thumb it is a heavy
line, after it a thin one, so the value reads without color. A click jumps to
the nearest stop; a drag keeps following the pointer even past either end of
the track, so it can always reach the limits. On a short track several values
can share a cell, and a click on the thumb's own cell leaves a precise
keyboard value alone.

## Disabled

`.disabled(true)` dims the track, takes it out of Tab order, and ignores
events. Pass the flag from app state, which is in scope while declaring.
Disabling takes effect at the next render
([what an event sees](../concepts/rendering-and-events#what-an-event-sees)).
A range with a single value, or a reversed one, paints and behaves as
disabled.

## Styling

Colors derive from the theme. The thumb fills in on focus and
changes shade further on hover or drag. To recolor one Slider, pass `.style(...)` a closure that
receives the active theme and returns a `SliderStyle`, usually built from
`SliderStyle::from_theme(theme)`.

## Paint-only widget

`SliderWidget` draws the track and thumb across `area`, with no focus, events,
or state:

```rust
use ratcn::SliderWidget;

frame.render_widget(
    SliderWidget::new(0..=100, state.volume).themed(&theme),
    area,
);
```

You supply the interaction states with `.focused(...)`, `.hovered(...)`, and
`.disabled(...)`. Replace `.themed(...)` with `.style(...)` to supply exact
colors; without either, the widget uses `SliderStyle::fallback()`.

## Keyboard and mouse

| Input | Does |
|---|---|
| `←` `h` &nbsp;`Ctrl+P` | Decrease one step |
| `→` `l` &nbsp;`Ctrl+N` | Increase one step |
| `Page Down` / `Page Up` | Decrease / increase by a page (ten steps by default) |
| `Home` / `End` | Minimum / maximum |
| Left click | Nearest stop, set on release |
| Left drag | Live changes, including the release position |

Mouse input needs capture enabled in the host. See [Mouse input](../concepts/mouse).

## Limits

- Slider covers the basic set: one horizontal thumb, whole-number values, and
  an even step. There are no fractional values, two-thumb ranges, vertical
  tracks, tick marks, or labelled stops.
- The glyphs are fixed.
- `Up`, `Down`, and wheel events bubble to the parent.
- A one-cell track accepts keys but not clicks or drags.
- Every change emits at once, including each step of a drag; there is no
  separate commit message. Put expensive work behind an explicit Apply action.

## Full API

See
[`Slider`](https://docs.rs/ratcn/latest/ratcn/struct.Slider.html),
[`SliderWidget`](https://docs.rs/ratcn/latest/ratcn/struct.SliderWidget.html),
and [`SliderStyle`](https://docs.rs/ratcn/latest/ratcn/struct.SliderStyle.html)
on docs.rs for the full API.

## See also

Use [Cycle](./cycle) for a few named steps, such as Small/Medium/Large, or
[Progress](./progress) to show a value the user does not set.
