---
description: "Adjust seat counts and discounts in a live quote in a Ratatui application."
---

# Slider

Adjust a number within a range. Drag either thumb in the quote below,
or Tab between the controls and use the arrows for precise changes.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 370px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p slider</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/slider-demo/index.html" title="Slider demo: calculate a subscription quote"></iframe>
  </div>
</div>

```rust
use ratcn::Slider;

ctx.component("discount", Slider::new(0..=50)
    .step(5)
    .value(|s: &State| s.discount, Msg::Discount), track);
```

In `update`, store the new value. The demo computes the total from seats
and discount each frame. Keep units and labels in the app so both keyboard
and pointer users can see the exact number.

## Choosing the scale

Values are whole numbers (`i32`) only; there are no fractional values. For a
decimal setting, slide over a scaled range and convert in your app: cents for
money, basis points for rates, or `0..=100` for a ratio read as
`f64::from(value) / 100.0`.

The step starts at the lower bound. For `0..=12` with `.step(5)`, the
stops are `0`, `5`, `10`, `12`; Left from `12` returns to `10`.
The default step is one. An unbound, disabled or constant slider skips Tab
traversal. An out-of-range value paints at the nearest end.

The track is one row high and fills its width. Click to jump to a stop,
or drag past either endpoint to reach the limit. On a short track, several
values can share a cell. `.page_step(100)` moves 100 stops at a time,
so a page with `.step(5)` covers 500 units.

## Styling

The thumb changes color on focus and hover. `.style(...)` on `Slider`
receives the current theme. Start from `SliderStyle::from_theme(theme)` and
override the track, fill or thumb colors. The standalone widget defaults to
`SliderStyle::fallback()` for ANSI terminals.

## Paint-only widget

```rust
use ratcn::SliderWidget;

frame.render_widget(SliderWidget::new(0..=50, state.discount)
    .themed(&theme)
    .focused(has_focus), track);
```

## Keyboard and mouse

| Input | Does |
|---|---|
| Left/Right, `h`/`l`, Ctrl+P/N | Decrease/increase one step |
| Page Up/Down | Increase/decrease by a page (ten steps by default) |
| Home/End | Minimum/maximum |
| Press and release | Focus on press; set the nearest stop on release |
| Drag | Send live changes, including the final release position |

## Limits

Slider covers the basic set: one horizontal thumb, whole-number values and an
even step, with fixed glyphs. It does not do fractional values, ranges with
two thumbs, vertical tracks, tick marks or labelled stops. Up/Down and wheel
events bubble to the parent. A one-cell track still accepts keys. Keep labels
and value formatting in the app. Changes are live; use an explicit Apply
action for expensive work. There is no separate commit message.

## Full API

[Slider](https://docs.rs/ratcn/latest/ratcn/struct.Slider.html) · [SliderWidget](https://docs.rs/ratcn/latest/ratcn/struct.SliderWidget.html) · [Demo source](https://github.com/kristoferlund/ratcn/tree/main/demos/slider)
