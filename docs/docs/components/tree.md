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

Up/Down, Home/End and paging visit visible, enabled rows. Right opens a
branch, then enters it. Left closes it or goes to its parent. Click or
Enter/Space toggles a branch or selects a leaf. The wheel scrolls without
moving the cursor. A disabled branch hides its children.

## Paint only

```rust
frame.render_widget(
    TreeWidget::new(&items, |id| state.open.contains(id))
        .focused_item(state.cursor.as_ref())
        .selected_item(state.account.as_ref())
        .style(TreeStyle::from_theme(&theme)),
    area,
);
```

## API

[Tree](https://docs.rs/ratcn/latest/ratcn/struct.Tree.html) · [TreeWidget](https://docs.rs/ratcn/latest/ratcn/struct.TreeWidget.html) · [Demo source](https://github.com/kristoferlund/ratcn/tree/main/demos/tree)
