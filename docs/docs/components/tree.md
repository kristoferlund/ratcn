---
description: "A tree for Ratatui apps: nested items whose branches fold and unfold. Arrow keys move the cursor and open or fold branches, Enter or a click selects, and the app owns which branches are open."
---

# Tree

A focusable hierarchy of nested items. Arrow keys move a cursor through the
visible rows and open or fold branches, Enter, Space, or a click selects a
leaf, and long trees scroll to follow the cursor.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 370px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p tree</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/tree-demo/index.html" title="ratcn tree demo"></iframe>
  </div>
</div>

```rust
use ratcn::{Tree, TreeItem};

let file = |path: &'static str, name| TreeItem::new(path, name);
let files = Tree::new([
    TreeItem::new("src", "src").children([
        file("src/lib.rs", "lib.rs"),
        file("src/main.rs", "main.rs"),
    ]),
    TreeItem::new("target", "target").disabled(true).children([]),
    file("README.md", "README.md"),
])
.item_focus(|s: &AppState| s.focused_file, |path, _offset| Msg::FileFocused(path))
.expanded(|s: &AppState, path| s.open.contains(path), Msg::FolderToggled)
.selection(|s: &AppState| s.opened_file, Msg::FileOpened);

ctx.component("files", files, area);
```

Items are identified by your own values, not by row index, so opening and
folding branches keeps the same item current. The values must be unique across
the whole tree, branches included; a debug build panics on duplicates. Here
each item's value is its path, which does not depend on what is open.

`item_focus` is the cursor, `selection` is the committed choice, and
`expanded` says which branches are open. Leaves show `●`/`○` markers while
`selection` is bound, as in a [List](./list).

## What to store

The app decides which branches are open. Keep a set of keys, so folding one
branch keeps the expansion inside it:

```rust
match msg {
    // A click can toggle or select without a preceding move, so both keep
    // the cursor with the row the user acted on.
    Msg::FolderToggled(path, open) => {
        state.focused_file = Some(path);
        if open { state.open.insert(path); } else { state.open.remove(path); }
    }
    Msg::FileFocused(path) => state.focused_file = Some(path),
    Msg::FileOpened(path) => {
        state.focused_file = Some(path);
        state.opened_file = Some(path);
    }
}
```

When a fold hides the cursor, the tree treats it as its nearest visible
ancestor: that row is highlighted, and keys act and move from it.

Call `.children([])` for an empty or unloaded branch. On expansion your app
can fetch its children, then declare the same key with the new rows. Use
`.select_branches(true)` when a folder has its own detail view: Enter and a
click on the label then select it, while Space and a click on the disclosure
marker still toggle it.

## Custom rows

`paint_item` draws each label. The tree still paints the indent, the
disclosure or selection marker and the row colors, so unstyled text follows
the cursor and selection, and any color you set explicitly is kept. A file
browser picks its icon from `branch` and `open`:

```rust
Tree::new(files).paint_item(|_: &AppState, row| {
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

## Markers

Branches show `▾` when open and `▸` when closed, and leaves `●`/`○` with a
selection. Any strings can replace them:

```rust
Tree::new(files)
    .open_marker("[-]")
    .closed_marker("[+]")
    .selected_marker("*")
    .unselected_marker(" ")
```

The marker column takes the widest marker the tree shows, so labels line up.
`TreeStyle` sets the colors of the selection markers.

## Disabled

`TreeItem::disabled(true)` dims one row and skips it for keys and clicks. A
disabled branch hides its descendants. `.disabled(true)` on the tree disables
the whole thing, and Tab skips it.

## Scrolling

The tree scrolls itself to keep the cursor visible, and the wheel scrolls it
whether or not anything is bound. Bind `.scroll(...)` only when something
outside needs the offset, such as a scrollbar alongside. The offset counts
visible rows, so opening a branch above the view shifts what it names.

```rust
Tree::new(files)
    .item_focus(|s: &AppState| s.focused_file, Msg::FileFocused)
    .scroll(|s: &AppState| s.scroll, Msg::ScrollChanged)
```

As in a [List](./list#scrolling), `item_focus` hands its message both the item
and the resulting offset. With scroll bound, store both in one update;
otherwise ignore the offset.

## Long trees

A tree is declared again every frame, and `Tree::new` builds its items every
time. Keep a large hierarchy in app state as an `Arc<[TreeItem<T>]>` and
declare with `Tree::from_shared`, which copies nothing.

## Styling

The tree uses the same colors as [List](./list), derived from the theme the
same way. `.style(...)` overrides them. The closure gets the active theme each
render, so a derived style follows theme switches:

```rust
use ratcn::TreeStyle;

Tree::new(files).style(|theme| TreeStyle {
    selected_marker: theme.accent,
    ..TreeStyle::from_theme(theme)
})
```

## Paint-only widget

`TreeWidget` paints a tree without focus or events. It is an ordinary Ratatui
widget, so it works in a plain Ratatui app with no `Ratcn` runtime. Like
`ListWidget`, it never scrolls itself. `position_of` and `len` give the
cursor's visible row and the row count, so you can keep it on screen:

```rust
let tree = TreeWidget::new(&items, |path| state.open.contains(path));
let cursor = state.focused_file.as_ref().and_then(|path| tree.position_of(path));
state.scroll = linear_nav::cursor_visible_offset(
    tree.len(), area.height.into(), state.scroll, cursor,
);
frame.render_widget(
    tree.first_item(state.scroll)
        .focused_item(state.focused_file.as_ref())
        .selected_item(state.opened_file.as_ref())
        .focused(has_focus)
        .hovered(hovered)
        .themed(&theme),
    area,
);
```

Leaves show selection markers only once `selected_item` is called.
`TreeWidget::paint_item` takes the same closure as `Tree`, without app state.

## Keyboard and mouse

| Input | Does |
|---|---|
| `↑` `↓` &nbsp;`k` `j` &nbsp;`Ctrl+P` `Ctrl+N` | Move the cursor one visible row |
| `Home` `End` | Move to the first / last enabled row |
| `Page Up` `Page Down` | Move a visible page |
| `Ctrl+U` `Ctrl+D` | Move half a page |
| `→` `l` | Open a branch, or move into an open one |
| `←` `h` | Fold an open branch, or move to the parent |
| `Enter` | Select a leaf; toggle a branch, or select it with `select_branches` |
| `Space` | Select a leaf, or toggle a branch |
| Pointer motion | Move the cursor |
| Click | Like `Enter`; a click on a branch's marker always toggles it |
| Wheel | Scroll the view, leaving the cursor |

Every other key bubbles, so a single-letter app hotkey keeps working while a
tree has focus. Pointer motion moves the cursor whether or not the tree has
focus, but the cursor is painted only on a focused or hovered tree. See
[Keyboard](../concepts/keyboard) for the rules every component shares.

Mouse input needs capture enabled in the host. See [Mouse input](../concepts/mouse).

## Limits

One selection, one line per row. `paint_item` draws the label, not the indent or
marker. Expansion is per branch; the app owns bulk changes such as "expand all".

## Full API

See
[`Tree`](https://docs.rs/ratcn/latest/ratcn/struct.Tree.html),
[`TreeItem`](https://docs.rs/ratcn/latest/ratcn/struct.TreeItem.html),
[`TreeItemState`](https://docs.rs/ratcn/latest/ratcn/struct.TreeItemState.html),
[`TreeWidget`](https://docs.rs/ratcn/latest/ratcn/struct.TreeWidget.html),
and [`TreeStyle`](https://docs.rs/ratcn/latest/ratcn/struct.TreeStyle.html)
on docs.rs for the full API.

## See also

Use [List](./list) for a flat set of items, with the same cursor and selection
split.
