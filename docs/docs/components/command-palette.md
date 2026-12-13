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
in order: `ninv` finds **New invoice**. Ties keep declaration order.
Disabled results stay visible but can't run. If a highlighted command
disappears or becomes unavailable, Enter does nothing until you move the
highlight or clear the cursor.

Up/Down, Ctrl+P/N and Page Up/Down move the highlight. Printable letters
and Space edit the query; Home/End move the caret. Enter or a click runs
an enabled result. Escape requests dismissal if bound. Leave at least
five rows and five columns for the prompt and a result.

## In a modal

The demo opens the palette through [ModalState](../concepts/layers-and-modals).
Declare it with `ctx.modal("palette", palette, area)` while open. Close the
modal in both `Msg::Run` and `Msg::Close` to restore the previous focus.
Your app decides the shortcut and whether to keep the last query.

## Paint only

```rust
use ratcn::{CommandPaletteWidget, CommandPaletteStyle};

frame.render_widget(CommandPaletteWidget::new(&items, &state.query)
    .focused_item(state.cursor.as_ref())
    .focused(true)
    .style(CommandPaletteStyle::from_theme(&theme)), area);
```

## API

[CommandPalette](https://docs.rs/ratcn/latest/ratcn/struct.CommandPalette.html) · [CommandPaletteWidget](https://docs.rs/ratcn/latest/ratcn/struct.CommandPaletteWidget.html) · [Demo source](https://github.com/kristoferlund/ratcn/tree/main/demos/command-palette)
