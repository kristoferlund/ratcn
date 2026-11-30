---
description: "A slim progress bar for Ratatui apps: a themed take on ratatui's Gauge, with an optional label and percentage above the track, in the composition shadcn/ui made familiar."
---

# Progress

A slim bar showing how far a task has come: the fill's share of the track is
the work done. It builds on
[ratatui's `Gauge`](https://docs.rs/ratatui/latest/ratatui/widgets/struct.Gauge.html),
which does the drawing down to the fractional block that moves the fill in
eighths of a cell, and adds theme colors and an optional label and percentage
above the track. A progress bar only paints, so it works like any other Ratatui
widget, with no runtime required.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 300px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p progress</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/progress-demo/index.html" title="ratcn progress demo"></iframe>
  </div>
</div>

::: info Built on Ratatui's `Gauge`
The drawing is [Ratatui's `Gauge`](https://docs.rs/ratatui/latest/ratatui/widgets/struct.Gauge.html). ratcn adds the theme colors, label, and value.
:::

```rust
use ratcn::ProgressWidget;

frame.render_widget(ProgressWidget::new(0.33).themed(&theme), area);
```

The ratio runs from `0.0` (empty) to `1.0` (full) and is clamped on the way
in, so a division that briefly misbehaves cannot smear the bar off its track.

## Label and value

`.label(...)` names the task, flush left above the track, and
`.show_value(true)` prints the percentage, flush right on that same row. It is
the composition shadcn/ui reaches by stacking `ProgressLabel` and
`ProgressValue` over `ProgressTrack`:

```rust
use ratcn::ProgressWidget;

frame.render_widget(
    ProgressWidget::new(state.uploaded / state.total)
        .label("Uploading notes.md")
        .show_value(true)
        .themed(&theme),
    area,
);
```

The header costs one extra row. `.height()` returns `2` when either option
shows and `1` when neither does, so a layout can ask the bar how tall it is.

## Styling

`.themed(&theme)` derives four color roles from the theme: `fill` takes the
primary, `track` the inset well the other control surfaces use, `label` the
muted foreground, and `value` the ordinary foreground. `.style(...)` takes a
`ProgressStyle` with exact colors for the same four roles instead.

## Progress in the terminal

Many terminals can also show progress in their own chrome: a bar along the
window, the tab, or the Windows taskbar. There is one indicator per tab, so the
app sets it, not the widget. In an app on a `Session`, hand it your progress
after each frame:

```rust
use ratcn::terminal::TerminalProgress;

let percent = (state.uploaded / state.total * 100.0).round() as u8;
session.set_progress(TerminalProgress::Normal(percent))?;
```

It writes only when the indicator changes, and the session clears it on exit.
`TerminalProgress` also has `Error`, `Paused`, `Indeterminate`, and `Hidden`.
iTerm2, kitty, Windows Terminal, and Ghostty 1.2+ show it, over SSH too; the
browser has no equivalent, and herdr does not pass it on to the terminal
outside. A terminal that reads plain OSC 9 as a desktop notification, and
does not know this form of it, shows a notification on every change instead.
The progress demo shows its middle row in the indicator when run in a terminal.

## Limits

- The bar is always one row of track. Given a single row, it keeps the row and
  drops the header; given more rows than it needs, it leaves the rest alone.
- The percentage and the fill round independently (the gauge rounds its last
  cell in eighths), so at a width's rounding edge the number can sit one eighth
  of a cell away from the bar it describes.

## Full API

See
[`ProgressWidget`](https://docs.rs/ratcn/latest/ratcn/struct.ProgressWidget.html)
and [`ProgressStyle`](https://docs.rs/ratcn/latest/ratcn/struct.ProgressStyle.html)
on docs.rs for the full API.

## See also

[BarChartWidget](./barchart) compares several values at once; a Progress
follows one value over time. For a step counter that never animates, such as
three of five files migrated, plain text in a [List](./list) row may say it best.
