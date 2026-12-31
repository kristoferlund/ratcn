---
description: "Every ratcn demo, what it shows, and how to run it, from single-component examples to three full applications you can read end to end."
---

# Demos

Every demo in the repository runs in your terminal, and all but
[the film](#watch-the-film) and [the gallery](#see-every-component-at-once) run
in the browser from the same source. Start with
the live showcase, then explore the code behind it.

## Try the live showcase

Open your terminal and run:

```sh
ssh ratcn.com
```

No Rust installation or account needed. Browse the component catalog, switch
themes, drag cards across the Kanban board, and try the larger demo apps with
your keyboard and mouse. The showcase runs real Ratatui interfaces remotely
and displays them in your terminal.

The hosted sandbox leaves out the network-dependent Effects demo. Run the
showcase locally or use the browser demos to explore the complete collection.

## Run a demo locally

Clone the repository and run any demo by name:

```sh
git clone https://github.com/kristoferlund/ratcn
cd ratcn
cargo run -p ledger93
```

The live previews on the component pages are these same demos, compiled to
WebAssembly.

## Watch the film

`ui-f-state` is a short film about the idea ratcn is built on, with a
synthesized soundtrack. It runs in the terminal only:

```sh
cargo run --release -p ui-f-state
```

Its only state is the film clock, so every frame is a function of that one
number, and the timeline on the bottom row scrubs it. When the film ends, the
counter it has been drawing becomes a live one.

- Space pauses, ←/→ skip five seconds, R replays, and M toggles the sound.
- The film stands still for two seconds at the end of each section, to be read.
  `-- --pause <seconds>` changes that, and `-- --pause 0` plays straight through.
- Sound plays through `pw-play`, `paplay`, `aplay`, `afplay`, or `ffplay`,
  whichever is installed. Without one the film is silent, as it is with
  `-- --mute`.
- It is laid out for about 130×42 cells, and 80×24 is the minimum.

## See every component at once

`gallery` lays out the components side by side in their states, with a dropdown to
switch themes. It runs in the terminal only:

```sh
cargo run -p gallery
```

See [Themes](./concepts/themes#seeing-a-theme-on-every-component) for its keys.

## Browsing them all

```sh
cargo run -p showcase
```

The showcase brings the site into your terminal in three views: the landing
page, a scrolling Getting started guide, and a catalog that runs the selected
demo beside its navigation list. It embeds the demo crates rather than
reimplementing them.

### Reading the source

- Start with a small demo such as [`select/src/lib.rs`](https://github.com/kristoferlund/ratcn/blob/main/demos/select/src/lib.rs) for state, messages, and component declarations.
- [`demos/shared/src/lib.rs`](https://github.com/kristoferlund/ratcn/blob/main/demos/shared/src/lib.rs) defines the `Demo::draw(&mut Buffer, area, theme)` contract every demo implements, and the native and browser host they share. The host supplies the frame's buffer and area, routes events, and schedules redraws and wakeups.
- [`showcase/src/main.rs`](https://github.com/kristoferlund/ratcn/blob/main/crates/showcase/src/main.rs) shows one app hosting many: it owns view navigation, scrolling, and which part of the screen gets input. [`catalog.rs`](https://github.com/kristoferlund/ratcn/blob/main/crates/showcase/src/catalog.rs) builds each demo the first time it is shown, and every demo keeps its own state and runtime.
- The Getting started view renders [`getting_started.md`](https://github.com/kristoferlund/ratcn/blob/main/crates/showcase/getting_started.md) with `tui-markdown` inside a `ScrollArea`.

Catalog demos draw directly into their pane. Interactive demos pass that area to
`Ratcn::render_into`, and paint-only demos use ordinary widgets.

## Full applications

Start here if you want to see how the pieces fit together at real size. All
three are worth reading as source, not just running.

| Demo | Shows |
|---|---|
| `ledger93` | A nineties double-entry bookkeeping terminal. The largest example: several screens, per-screen state and messages, and a keyboard-first workflow. |
| `landing` | A responsive grid of live components, and how one app splits state and messages across independent tiles. This is the demo embedded on the [home page](/). |
| `wizard` | A four-step wizard that walks through starting a ratcn app. Buttons that move between steps, a select and a list that record choices, and one screen module per step. This is the demo embedded on [Getting started](./getting-started). |

## Patterns

Each of these shows one technique end to end.

| Demo | Shows |
|---|---|
| `kanban` | Drag and drop between columns, with cards keeping their identity as they move. See [Dragging](./concepts/dragging). |
| `drag` | The smallest possible drag: one block, moved anywhere inside the frame. |
| `panels` | Two focusable panels, each grouping its own children: scopes and Tab boundaries. See [Structuring a larger app](./concepts/composition). |
| `effects` | Fetching data without blocking the UI, and feeding the result back in as a message. See [State and messages](./concepts/state-and-messages#effects-and-result-messages). |
| `program-status` | Telling the terminal what the app is doing: one button runs a made-up job that stops halfway to ask, reported as the terminal's own progress and [program status](./concepts/host-integration#program-status) when run in a terminal (`cargo run -p program-status`). |
## Components

One demo per feature, so a docs page can show several side by side. These are
the previews embedded on the [component pages](./components/button).

| Component | Demos |
|---|---|
| [Button](./components/button) | `button-small`, `button-large`: the five variants at each size |
| [Input](./components/input) | `input` (a sign-up form: a validated email, a masked password, Enter to submit), `input-adornments` (prefixes and suffixes) |
| [TextArea](./components/textarea) | `textarea`: a wrapping notes field with a live count and a Save button |
| [List](./components/list) | `list` (cursor and selection kept separate), `list-multi` (checkbox multi-selection), `list-people` (two-line custom rows) |
| [ScrollArea](./components/scroll-area) | `scroll-area`: ten buttons in a viewport three of them tall |
| [Select](./components/select) | `select`: the dropdown panel |
| [Table](./components/table) | `table` (sortable transactions, keyed row selection, column focus), `table-multi` (checkbox multi-selection with live total), `table-frozen` (wide ledger with a frozen column and horizontal scrolling) |
| [Tabs](./components/tabs) | `tabs-basic` (manual activation), `tabs-automatic` (focus selects), `tabs-disabled` (skipped by traversal), `tabs-large` |
| [Dialog](./components/dialog) | `dialog`: a modal layer with actions, draggable by its border |
| [Toast](./components/toast) | `toast`: transient notifications your app owns |
| [Tooltip](./components/tooltip) | `tooltip`: hover or Tab to a button and its bubble floats above |
| [Canvas](./components/canvas) | `canvas`: fireworks, a plasma shader, and fire, drawn in pixels under a toolbar of ordinary controls |
| [Checkbox](./components/checkbox) | `checkbox`: one component as checkbox, ASCII checklist, and switch |
| [Cycle](./components/cycle) | `cycle`: settings rows with the value cycling in place |
| [Tree](./components/tree) | `tree`: a file browser that keeps the opened file selected while folders fold |
| [Menu](./components/menu) | `menu`: a ticket's actions in nested submenus, with checked and disabled items |
| [Slider](./components/slider) | `slider`: settings rows with a whole-number value on a track |
| [CommandPalette](./components/command-palette) | `command-palette`: filter and sort a release queue from a command search |
| [Progress](./components/progress) | `progress`: a bare bar, a downloading label-and-percentage pair, and a finished one |
| [BarChart](./components/barchart) | `barchart`, `barchart-horizontal`: a paint-only widget, no runtime needed |

## Running them in the browser

The demos are also the source of the previews on this site. Building them needs
[Trunk](https://trunkrs.dev):

```sh
cd demos/ledger93
trunk serve
```

Each demo's `lib.rs` is its reusable entry point; larger demos split their
implementation across modules. The `main.rs` Trunk builds is the same one that
runs natively. The `Cargo.toml` of a demo that runs in the browser adds ratcn's `ratzilla`
feature for `wasm32`, and the host they all share, `demos/shared`, enables
ratcn's `termina` feature for the native build. See
[Host integration](./concepts/host-integration) for how that wiring works.
