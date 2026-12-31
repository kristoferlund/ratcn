---
description: "A ratcn Theme is a palette of semantic color roles such as background, primary, destructive, border, and ring, with presets and support for authoring your own."
---

# Themes

A `Theme` is a palette of colors named for what they are *for* rather than what
they look like, and it is the only styling most apps ever touch. Every component
picks its default look from these roles, so switching the theme restyles the
whole app.

| Role | Used for |
|---|---|
| `background`, `foreground` | The app canvas |
| `surface` | Raised containers, such as a dialog |
| `field` | Controls that hold a value, such as a list or a select panel |
| `primary`, `secondary`, `accent` | Emphasis, in decreasing weight |
| `destructive`, `warning` | Actions and messages that need caution |
| `border` | Ordinary container edges |
| `ring` | The focus accent: a focused pane's border, the dialog frame |
| `cursor` | A text caret |

Most roles have a foreground companion chosen to contrast with the fill, so text
stays readable whichever role paints behind it.

A theme holds no focus, hover or disabled colors. Components derive those, and
they derive them by contrast, so a control changes as visibly in one theme as in
another:

| State | Contrast |
|---|---|
| Focused, hovered button or tab | 1.25:1, 1.55:1 from its own fill at rest |
| Focused, hovered field | 1.2:1, 1.4:1 from its own fill at rest |
| Focused, hovered border of an outline button | At least 2:1, 3:1 from its own color at rest, where there is room |
| Text and labels, in every state | At least 4.5:1, as WCAG AA asks |
| Borders and rings on the page or a dialog, markers | At least 3:1 |
| Disabled text | At least 3:1 |

The built-in presets and every solved theme hold these numbers. A palette of your
own holds them as far as the colors you pick allow: a field that is already white
cannot get lighter. `ratcn::color` has the helpers, for deriving the same states
in a component of your own.

## Seeing a theme on every component

To see how a theme looks across the library, run the gallery. It lays out the
components side by side, each at rest, focused, hovered, disabled and invalid,
with a dropdown to switch themes:

```sh
git clone https://github.com/kristoferlund/ratcn
cd ratcn
cargo run -p gallery
```

- `←` and `→` step through the themes, and `t` opens the dropdown.
- `↑` and `↓` scroll, `PageUp` and `PageDown` scroll by a page, and `Home` and
  `End` go to the top and the bottom.
- `d` puts a themed page on the `surface` color, as inside a dialog, and back.
- `Ctrl+C` quits.

Besides the presets, it offers *Unthemed*, what the paint-only widgets look like
without a theme, and *This terminal*, the theme
[solved from your terminal's own colors](#solving-one-from-two-colors). That
one is missing if your terminal does not report its colors.

Canvas is not in it, since your app draws what a Canvas shows.

## Using a preset

Choose one built-in preset directly:

```rust
use ratcn::Theme;

let theme = Theme::catppuccin();
let area = frame.area();
ratcn.render(frame, area, &state, &theme, |ctx| {
    // Declare components.
});
```

The presets are `default_dark`, `catppuccin`, `gruvbox`, `nord`, `tokyo_night`,
and `solarized`. `Theme::presets()` returns them as a
`&'static [Theme]` in stable picker order; iterate or index it, and take the
count from the slice itself.

Every preset is dark. For an app that should follow whatever theme the user's
desktop has, light ones included, solve one instead.

## Solving one from two colors

`Theme::adaptive(background, foreground, palette16)` derives a whole palette
from a background and a foreground someone else chose, and the pair carries the
polarity: a light background yields a light theme, with wells sitting darker
than the screen and text darkening from there. `palette16` is the terminal's own
ANSI colors, where the caller has them, and fills three roles: `destructive`,
`warning`, and `accent`. On a terminal, `ratcn::terminal` (feature `termina`) supplies
the pair: it asks the terminal at startup and re-solves as the user flips their
terminal theme underneath the app. See
[Host integration](./host-integration#opening-adaptively) for the session that
does the asking.

## Writing your own

To author a palette, start from a preset and assign the roles you care about.
`Theme` is `#[non_exhaustive]`; its fields are public and the presets are
`const`, so a `const fn` builds one. The display name is a `&'static str`.

```rust
use ratatui::style::Color;
use ratcn::Theme;

const fn operations() -> Theme {
    let mut theme = Theme::default_dark();
    theme.name = "Operations";
    theme.accent = Color::LightCyan;
    theme.warning = Color::LightYellow;
    theme
}

const THEME: Theme = operations();
```

Pass the same theme to runtime rendering and paint-only widgets so both halves
of the library agree. To recolor a single component, use that component's
`.style(|theme| ...)` override, described in each component page's Styling
section.
