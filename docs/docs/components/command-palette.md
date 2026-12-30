---
description: "A command palette for Ratatui apps: type to rank commands with headings, hints, and keywords, then run one with Enter, inline or in a modal."
---

# CommandPalette

A search prompt over a list of commands. Typing ranks and filters the
commands, the highlight follows the best match, and Enter runs it. Show it
inline, or declare it as a modal and close it when a command runs.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 370px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p command-palette</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/command-palette-demo/index.html" title="Command palette demo: filter and sort a release queue"></iframe>
  </div>
</div>

```rust
use ratcn::{CommandPalette, CommandPaletteItem};

let palette = CommandPalette::new([
    CommandPaletteItem::heading("Invoices"),
    CommandPaletteItem::new(Action::Create, "New invoice").hint("Ctrl+N"),
    CommandPaletteItem::new(Action::Export, "Export invoices")
        .keywords(["csv"])
        .disabled(!can_export),
])
.query(|s: &State| &s.query, Msg::Query)
.item_focus(|s| s.cursor, Msg::Cursor)
.on_select(Msg::Run)
.on_dismiss(|| Msg::Close);

ctx.component("commands", palette, area);
```

Use unique values, as in [List](./list). The three required bindings are
the `InputState` query, the optional command key and the action callback.
Store each message as it comes:

```rust
Msg::Query(next) => state.query = next,
Msg::Cursor(key) => state.cursor = Some(key),
```

A heading labels the commands after it, up to the next heading. A hint is
right-aligned text such as a shortcut; your app handles the shortcut itself.

## Search and activation

Matches ignore case. Prefixes come first, then substrings, then letters
in order: `ninv` finds **New invoice**. Matching letters are underlined.
Keywords are searched but not shown, and rank after label matches.
Ties keep declaration order. A heading shows while one of its commands
matches, and groups follow their best match.

Disabled results stay visible but can't run. The bound command keeps the
highlight until the query text changes; then, or while it is not an enabled
match, the first enabled match is highlighted and Enter runs it.
A click on a result list that a query edit has since changed does nothing.

To search yourself, for example asynchronously or with recent commands
first, pass `.filter(false)` and declare your results in order. The palette
shows them as given and doesn't underline.

## In a modal

The demo opens the palette through [ModalState](../concepts/layers-and-modals).
Give it the full area so clicks on the backdrop can dismiss it:

```rust
ctx.modal("palette", palette
    .outer_width(38)
    .outer_height(10)
    .dismiss_on_backdrop(), area);
```

By default the palette fills its allocation and ignores backdrop clicks.
Close the modal in both `Msg::Run` and `Msg::Close` to restore the previous focus.
Your app decides the shortcut and whether to keep the last query.

## Styling

Use `.placeholder("Find a task")` and `.empty_message("No tasks")` to change
the prompt and no-results text. The caret and selection follow [Input](./input);
the rows and panel use [List](./list) colors, and the border color follows
[Select](./select). A modal palette keeps its fill under the pointer.

Override one palette with `.style(...)`. The closure receives the active theme
each render, so a derived style follows theme switches:

```rust
use ratcn::{BorderStyle, CommandPaletteStyle};

palette.style(|theme| {
    let mut style = CommandPaletteStyle::from_theme(theme);
    style.border_style = BorderStyle::Rounded;
    style
})
```

`border_style` picks the line-drawing glyphs of the border and the line under
the prompt: `BorderStyle::Single` by default, or `Rounded`, `Double`, or `Heavy`.

## Paint-only widget

```rust
use ratcn::CommandPaletteWidget;

frame.render_widget(CommandPaletteWidget::new(&items, &state.query)
    .focused_item(state.cursor.as_ref())
    .focused(true)
    .themed(&theme), area);
```

`CommandPaletteWidget` is an ordinary Ratatui widget, so it works in a plain
Ratatui app with no `Ratcn` runtime. It scrolls just far enough to show the
highlight; `.first_item(...)` sets the first visible result row yourself.

## Keyboard and mouse

| Input | Does |
|---|---|
| Printable keys and `Space` | Edit the query, including `j` and `k` |
| `←` `→` &nbsp;`Home` `End` | Move the caret |
| `Ctrl+C` `Ctrl+X`, paste | Copy or cut a selection; paste as one line |
| `↑` `↓` &nbsp;`Ctrl+P` `Ctrl+N` &nbsp;`Page Up` `Page Down` | Move the highlight, skipping headings and disabled commands |
| `Enter` | Run the highlighted command |
| `Esc` | Emit `.on_dismiss(...)` |
| Click or drag in the prompt | Place the caret or select text |
| Pointer motion | Move the highlight |
| Click a result | Run that command |
| Click the backdrop | Emit `.on_dismiss(...)`, with `.dismiss_on_backdrop()` |
| Wheel | Scroll the results, leaving the highlight |

See [Keyboard](../concepts/keyboard) for the rules every component shares.
Mouse input needs capture enabled in the host. See [Mouse input](../concepts/mouse).

## Limits

Leave at least five rows and five columns for the prompt and a result.
Escape still dismisses a smaller modal. Each command takes one line, with
no description. Matching is in order, so `owner sort` won't find **Sort by
owner**; use `.filter(false)` for other matching. The widget defaults to
`CommandPaletteStyle::fallback()` for ANSI terminals.

## Full API

See
[`CommandPalette`](https://docs.rs/ratcn/latest/ratcn/struct.CommandPalette.html),
[`CommandPaletteItem`](https://docs.rs/ratcn/latest/ratcn/struct.CommandPaletteItem.html),
[`CommandPaletteWidget`](https://docs.rs/ratcn/latest/ratcn/struct.CommandPaletteWidget.html),
[`CommandPaletteStyle`](https://docs.rs/ratcn/latest/ratcn/struct.CommandPaletteStyle.html),
and [`InputState`](https://docs.rs/ratcn/latest/ratcn/struct.InputState.html)
on docs.rs for the full API.

## See also

Use [Select](./select) to choose one value rather than run a command, and
[Input](./input) for a plain text field. The modal mechanics are in
[Layers and modals](../concepts/layers-and-modals).
