---
description: "Browse a chart of accounts and inspect balances in a Ratatui application."
---

# Tree

Browse nested records without losing the item you opened. In this chart of
accounts, fold **Assets** and the balance of the selected account stays put.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 370px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p tree</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/tree-demo/index.html" title="Tree demo: browse a chart of accounts"></iframe>
  </div>
</div>

```rust
use ratcn::{Tree, TreeItem};

let accounts = Tree::new([
    TreeItem::new(1000, "Assets").children([
        TreeItem::new(1010, "Checking"),
        TreeItem::new(1020, "Reserve").disabled(true),
    ]),
])
.expanded(|s: &State, id| s.open.contains(id), Msg::Expand)
.item_focus(|s| s.cursor, Msg::Focus)
.selection(|s| s.account, Msg::Inspect);
ctx.component("accounts", accounts, area);
```

Give each row a unique value, including branches. Use `Tree::from_shared`
with an `Arc<[TreeItem<T>]>` to reuse a hierarchy between frames.

## What to store

The app decides which branches are open. Keep a set of keys so folding one
branch preserves the expansion inside it. A click can arrive without a prior
hover, so align the cursor in both action handlers:

```rust
match msg {
    Msg::Expand(id, open) => {
        if open { state.open.insert(id); } else { state.open.remove(&id); }
        state.cursor = Some(id);
    }
    Msg::Focus(id) => state.cursor = Some(id),
    Msg::Inspect(id) => {
        state.cursor = Some(id);
        state.account = Some(id);
    }
}
```

Call `.children([])` for an empty or unloaded branch. On expansion your app
can fetch its children, then declare the same key with the new rows.
Use `.select_branches(true)` when a folder has its own detail view.

## Styling

The tree uses the same inset surface and cursor contrast as [List](./list).
Override colors with `.style(|theme| TreeStyle { selected_marker: theme.accent,
..TreeStyle::from_theme(theme) })`. `TreeStyle::fallback()` uses ANSI colors.

## Paint-only widget

```rust
frame.render_widget(
    TreeWidget::new(&items, |id| state.open.contains(id))
        .focused_item(state.cursor.as_ref())
        .selected_item(state.account.as_ref())
        .focused(has_focus)
        .hovered(hovered)
        .themed(&theme),
    area,
);
```

## Keyboard and mouse

| Input | Does |
|---|---|
| Up/Down, `k`/`j`, Ctrl+P/N | Move through visible enabled rows |
| Home/End, Page Up/Down, Ctrl+U/D | Jump to an end, page or half-page |
| Right or `l` / Left or `h` | Expand or enter / fold or go to parent |
| Enter or label click | Select a leaf; toggle a branch unless branch selection is enabled |
| Space or marker click | Toggle a branch or select a leaf |
| Hover / wheel | Move the cursor / scroll without moving it |

## Limits

One selection, one line per row. A disabled branch hides its descendants.
Expansion is per branch; the app owns bulk changes. The default disclosure
and leaf markers are fixed. Navigation projects visible nodes from live state.

## Full API

[Tree](https://docs.rs/ratcn/latest/ratcn/struct.Tree.html) · [TreeWidget](https://docs.rs/ratcn/latest/ratcn/struct.TreeWidget.html) · [Demo source](https://github.com/kristoferlund/ratcn/tree/main/demos/tree)
