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
branch preserves the expansion inside it:

```rust
match msg {
    Msg::Expand(id, open) => {
        if open { state.open.insert(id); } else { state.open.remove(&id); }
    }
    Msg::Focus(id) => state.cursor = Some(id),
    Msg::Inspect(id) => state.account = Some(id),
}
```

When a fold hides the cursor, the tree treats it as its nearest visible
ancestor: that row is highlighted, and keys act and move from it. Storing the
clicked key as the cursor too, as with [List](./list), is optional.

Call `.children([])` for an empty or unloaded branch. On expansion your app
can fetch its children, then declare the same key with the new rows.
Use `.select_branches(true)` when a folder has its own detail view.

## Custom rows

`paint_item` draws each label. The tree still paints the indent, the
disclosure marker and the row colors, so unstyled text follows the cursor and
selection. A file browser picks its icon from `branch` and `open`:

```rust
Tree::new(files).paint_item(|_: &State, row| {
    // Nerd Font glyphs. Without one, mark folders as `ls -F` does: "name/".
    let icon = match (row.branch, row.open) {
        (true, true) => "\u{f07c} ",  // open folder
        (true, false) => "\u{f07b} ", // closed folder
        (false, _) => "\u{f15b} ",    // file
    };
    Line::from(vec![Span::styled(icon, Color::Yellow), row.label.to_owned().into()])
})
```

`TreeItemState` also carries `value`, `depth`, `focused`, `selected` and
`disabled`, and the closure gets app state for anything else.

## Styling

The tree uses the same colors as [List](./list), derived the same way.
Override colors with `.style(|theme| TreeStyle { selected_marker: theme.accent,
..TreeStyle::from_theme(theme) })`. `TreeStyle::fallback()` uses ANSI colors.

## Paint-only widget

Like `ListWidget`, it never scrolls itself. `position_of` and `len` give
the cursor's visible row and the row count, so you can keep it on screen:

```rust
let tree = TreeWidget::new(&items, |id| state.open.contains(id));
let cursor = state.cursor.as_ref().and_then(|id| tree.position_of(id));
state.scroll = linear_nav::cursor_visible_offset(
    tree.len(), area.height.into(), state.scroll, cursor,
);
frame.render_widget(
    tree.first_item(state.scroll)
        .focused_item(state.cursor.as_ref())
        .selected_item(state.account.as_ref())
        .focused(has_focus)
        .hovered(hovered)
        .themed(&theme),
    area,
);
```

`TreeWidget::paint_item` takes the same closure, without app state.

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
`paint_item` draws the label, not the indent or marker.
Expansion is per branch; the app owns bulk changes. The default disclosure
and leaf markers are fixed. Navigation projects visible nodes from live state.

## Full API

[Tree](https://docs.rs/ratcn/latest/ratcn/struct.Tree.html) · [TreeWidget](https://docs.rs/ratcn/latest/ratcn/struct.TreeWidget.html) · [Demo source](https://github.com/kristoferlund/ratcn/tree/main/demos/tree)
