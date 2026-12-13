---
description: "Search and run commands in a project workspace in a Ratatui application."
---

# CommandPalette

Find an action by typing part of its name. Try `blocked`, press Enter, then
press `/` to open the palette again and type `owner`. The demo filters the
release queue and then sorts the remaining tasks. With the palette closed,
the letters shown as hints run their commands directly.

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

Disabled results stay visible but can't run. While the bound command is not
an enabled match, the first enabled match is highlighted and Enter runs it.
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
the rows use [List](./list) colors. Override colors with `.style(|theme| …)`.

## Paint-only widget

```rust
use ratcn::CommandPaletteWidget;

frame.render_widget(CommandPaletteWidget::new(&items, &state.query)
    .focused_item(state.cursor.as_ref())
    .focused(true)
    .themed(&theme), area);
```

## Keyboard and mouse

| Input | Does |
|---|---|
| Printable keys and Space | Edit the query, including `j` and `k` |
| Left/Right, Home/End | Move the caret |
| Click or drag in the prompt | Place the caret or select text |
| Ctrl+C/X, paste | Copy or cut a selection, paste as one line |
| Up/Down, Ctrl+P/N, Page Up/Down | Move the highlight, skipping headings |
| Hover a result / wheel | Move the highlight / scroll the view |
| Enter or result click | Invoke an enabled command |
| Esc | Request dismissal if bound |

## Limits

Leave at least five rows and five columns for the prompt and a result.
Escape still dismisses a smaller modal. Each command takes one line, with
no description. Matching is in order, so `owner sort` won't find **Sort by
owner**; use `.filter(false)` for other matching. The widget defaults to
`CommandPaletteStyle::fallback()` for ANSI terminals.

## Full API

[CommandPalette](https://docs.rs/ratcn/latest/ratcn/struct.CommandPalette.html) · [CommandPaletteItem](https://docs.rs/ratcn/latest/ratcn/struct.CommandPaletteItem.html) · [CommandPaletteWidget](https://docs.rs/ratcn/latest/ratcn/struct.CommandPaletteWidget.html) · [Demo source](https://github.com/kristoferlund/ratcn/tree/main/demos/command-palette)
