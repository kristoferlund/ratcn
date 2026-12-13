---
description: "Search and run commands in a project workspace in a Ratatui application."
---

# CommandPalette

Find an action by typing part of its name. Try `blocked`, press Enter, then
press `/` to open the palette again and type `owner`. The demo filters the
release queue and then sorts the remaining tasks.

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
use ratcn::{CommandPalette, ListItem};

let palette = CommandPalette::new([
    ListItem::new(Action::Create, "New invoice"),
    ListItem::new(Action::Export, "Export invoices").disabled(!can_export),
])
.query(|s: &State| &s.query, Msg::Query)
.item_focus(|s| s.cursor, Msg::Cursor)
.on_select(Msg::Run)
.on_dismiss(|| Msg::Close);

ctx.component("commands", palette, area);
```

Use unique values, as in [List](./list). The three required bindings are
the `InputState` query, the optional command key and the action callback.
When the text changes, clear the key so the best enabled result becomes
current. Moving the caret should leave the current result alone.

```rust
Msg::Query(next) => {
    if next.value() != state.query.value() {
        state.cursor = None;
    }
    state.query = next;
}
Msg::Cursor(key) => state.cursor = Some(key),
```

## Search and activation

Matches ignore case. Prefixes come first, then substrings, then letters
in order: `ninv` finds **New invoice**. Matching letters are underlined.
Ties keep declaration order.
Disabled results stay visible but can't run. If a highlighted command
disappears or becomes unavailable, Enter does nothing until you move the
highlight or clear the cursor.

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
| Up/Down, Ctrl+P/N, Page Up/Down | Move the highlight |
| Hover a result / wheel | Move the highlight / scroll the view |
| Enter or result click | Invoke an enabled command |
| Esc | Request dismissal if bound |

## Limits

Leave at least five rows and five columns for the prompt and a result.
Escape still dismisses a smaller modal. Search uses the displayed label,
with one line per command. There are no groups, shortcut columns, aliases
or custom ranking hooks. The widget defaults to `CommandPaletteStyle::fallback()`
for ANSI terminals.

## Full API

[CommandPalette](https://docs.rs/ratcn/latest/ratcn/struct.CommandPalette.html) · [CommandPaletteWidget](https://docs.rs/ratcn/latest/ratcn/struct.CommandPaletteWidget.html) · [Demo source](https://github.com/kristoferlund/ratcn/tree/main/demos/command-palette)
