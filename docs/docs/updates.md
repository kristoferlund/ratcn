---
description: "What is new in ratcn, release by release: the highlights of each version, with a link to the full changelog for every detail."
---

# Updates

The highlights of each ratcn release, newest first. For every API change and
fix, see the [changelog](https://github.com/kristoferlund/ratcn/blob/main/CHANGELOG.md).

## 0.3.0 — December 31, 2026

**Focus and hover you can see, and text you can read, in every theme.**

- Focus and hover stand out by the same contrast in every
  [theme](/docs/concepts/themes), light ones and the one solved from your
  terminal's colors included. Every preset keeps its text at WCAG AA contrast
  in every state.
- Pick the border of every component that has one: set `border_style` in its
  style to `BorderStyle::Single`, `Rounded`, `Double` or `Heavy`.
  [Dialog](/docs/components/dialog#styling), CommandPalette and toasts are now
  rounded unless you say otherwise.
- Components side by side look and behave alike, and disabled controls share one
  look.
- [Select](/docs/components/select) takes a title and an invalid state, and
  [Checkbox](/docs/components/checkbox) an invalid state, as Input does.
- [See a theme on every component](/docs/concepts/themes#seeing-a-theme-on-every-component):
  run `cargo run -p gallery` in the repository.
- Upgrading: components you copied with `cargo ratcn add` need porting, or
  copying again. `Theme::terminal()` is gone, so use `Theme::adaptive`. Most
  component styles have new fields, which matters if you write them out in full.
  The [changelog](https://github.com/kristoferlund/ratcn/blob/main/CHANGELOG.md)
  lists every breaking change.

## 0.2.1 — December 30, 2026

**Four new components, for browsing, acting, adjusting, and finding.**

- [Tree](/docs/components/tree): nested items that fold and unfold, for file
  browsers and other hierarchies. Your app owns which branches are open.
- [Menu](/docs/components/menu): a button that opens actions in cascading
  submenus, with checked items, shortcut hints, and destructive actions.
- [Slider](/docs/components/slider): a whole number on a track, stepped with
  the keyboard or dragged with the mouse.
- [CommandPalette](/docs/components/command-palette): type to rank commands,
  then run one with Enter, inline or in a modal.
- A [List](/docs/components/list) painted without a theme keeps selected rows
  readable on dark terminals.

## 0.2.0 — December 12, 2026

**Draw pixels, and know when a key is let go.**

- [Canvas](/docs/components/canvas) is a drawing surface for games,
  visualizations, and generative art. Draw points, lines, rectangles, and
  circles in full color, two pixels per cell, or eight with octants in
  terminals that support them, and get clicks and drags in pixel coordinates.
  Run `cargo run -p canvas` for fireworks, plasma, and fire.
- Key releases, in terminals that speak the kitty keyboard protocol, so a
  game can tell a held key from a tapped one. See
  [Keyboard](/docs/concepts/keyboard).
- [Cycle](/docs/components/cycle) shows `<` and `>` around its value, so it no
  longer looks like a button. A click on the `<` steps back.
- A [Dialog](/docs/components/dialog) can close on a click outside it, and apps
  can bind their own keys for moving focus.

## 0.1.1 — November 29, 2026

**Tables, and a film.**

- [Table](/docs/components/table): a list with columns, with sorting, frozen
  columns, horizontal scrolling, and single or multi-row selection.
- `ui-f-state`, a short film about how ratcn thinks, ending in a live counter.
  Run `cargo run --release -p ui-f-state`.
- Clicks are steadier: lists, tabs, and selects act only when the press and
  release land on the same item, and closing a popup no longer clicks what is
  under it.

## 0.1.0 — November 11, 2026

**The 0.1 series begins.** From here on, patch releases never break your
build.

- Frames are drawn whole, so large redraws and resizes no longer tear.
- An app can show progress in the terminal's tab or taskbar, set the
  window title, and report whether it is working, blocked, or done.
- Terminals without 24-bit color, such as older macOS Terminal, get the
  nearest colors they can show instead of a dim, stray-colored screen.

## 0.0.6 — October 6, 2026

**Text fields and the clipboard.**

- [Input](/docs/components/input) and [TextArea](/docs/components/textarea),
  single and multi-line text fields with selection and undo.
- Copy, cut, and paste in the terminal and the browser.
- The mouse pointer turns into a hand over things you can press and a text
  beam over fields, in terminals that support it.

## 0.0.5 — October 3, 2026

**Transparent layers.** Popups, modals, and hints cover only what they paint,
so content beneath shows through. Several runtime APIs were simplified, and
scrolling, clicks after a wheel, and focus inside scroll areas got more
reliable.

## 0.0.4 — September 26, 2026

**Polish.** The scroll area's scrollbar can be dragged, Shift+Tab works the
same in every terminal, and keyboard traversal in the showcase feels more
natural.

## 0.0.3 — September 7, 2026

**Try it with no install.** Run `ssh ratcn.com` to explore the live showcase
from any terminal. This release also brought the `cargo ratcn` command for
adding components to a project, rendering into your own buffers for previews,
and the website at [ratcn.com](https://ratcn.com).

## 0.0.2 — August 26, 2026

**A new engine and new components.**

- [Checkbox](/docs/components/checkbox), [Cycle](/docs/components/cycle),
  [Progress](/docs/components/progress), and
  [ScrollArea](/docs/components/scroll-area).
- A terminal session that sets up and restores the terminal for you, even on a
  panic, and themes that follow the terminal's own colors.
- Hover is handled for you, and the engine was reworked around declaring a
  frame once and painting it after, which changed much of the API.

## 0.0.1 — August 11, 2026

The first public release.
