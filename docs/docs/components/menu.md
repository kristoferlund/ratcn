---
description: "A menu button for Ratatui apps: actions in cascading columns that open in popup layers, with submenus, checked items, shortcut hints, and destructive actions."
---

# Menu

A button that opens related actions on demand. Submenus cascade into further
columns, each opening in a popup layer, so the menu overlays surrounding
content and also works inside dialogs.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 370px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p menu</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/menu-demo/index.html" title="ratcn menu demo"></iframe>
  </div>
</div>

```rust
use ratcn::{Menu, MenuItem};

let menu = Menu::new("Actions", [
    MenuItem::new(Action::Assign, "Assign").submenu([
        MenuItem::new(Action::Noor, "Noor"),
        MenuItem::new(Action::Sam, "Sam").disabled(true),
    ]),
    MenuItem::new(Action::Close, "Close").hint("C"),
])
.open(|s: &AppState| s.open, Msg::OpenChanged)
.item_focus(|s: &AppState| s.cursor, Msg::Focused)
.on_select(Msg::Run);

ctx.component("actions", menu, area);
```

Items are keyed by value, so reordering them does not change what Enter
runs. The values must be unique across every level of one `Menu`; a debug
build panics on duplicates. `submenu` is Menu's word for nested items, the
ones [Tree](./tree) calls `children`. An item with a submenu opens another
column instead of running, so only actions reach `on_select`.

## State

The app owns two values: whether the menu is open, and its active item. The
active item alone says which submenus show: `Some(Action::Noor)` opens
**Assign** and puts the cursor on **Noor**. With no active item, an open menu
starts at its first enabled one. A selection update should run the action and
close the menu in one message:

```rust
Msg::OpenChanged(open) => {
    state.open = open;
    if !open {
        state.cursor = None;
    }
}
Msg::Focused(action) => state.cursor = Some(action),
Msg::Run(action) => {
    state.open = false;
    state.cursor = None;
    state.apply(action);
}
```

Clearing the cursor on close makes the menu reopen at its first item; keep it
to reopen where the user left off. Interaction needs all three bindings:
`open`, `item_focus`, and `on_select`. Without them the `Menu` paints its
trigger only and is not a focus stop.

## Items

`MenuItem::heading("Export")` labels a group and `MenuItem::separator()` divides
one; neither needs a value or takes the cursor. `.checked(is_current)` shows a
`●`/`○` marker for an app-owned toggle or choice; your update decides which
other choices to clear. `Menu::selected_marker` and `unselected_marker` replace
the glyphs, for example with `[x]` and `[ ]`. `.hint("Ctrl+S")` prints a
shortcut on the right, and the app handles the shortcut itself.
`.destructive(true)` colors an action's text at rest; under the cursor it reads
like any other item.

`MenuItem::disabled(true)` dims an item and skips it, with its submenu, for
keys and clicks. A submenu with no enabled item is skipped the same way.
`.disabled(true)` disables the whole Menu and removes it from Tab traversal.

A `Menu` is declared again every frame, and `Menu::new` builds its items every
time. Keep a large one in app state as an `Arc<[MenuItem<T>]>` and declare with
`Menu::from_shared(label, items)`, which copies nothing.

## The panel

The first column opens below the trigger, or above it when only that side has
room. Each submenu opens level with the item that opened it, its border over
its parent's, shifting up to stay inside the frame and opening to the left
when the right has no room. When the frame is too narrow for every column, the
deepest ones stay; click a column's title to go back even when its parent is
off screen. Allow room for the trigger and at least three rows above or below
it.

Each column covers only its own rows, so the app shows through around it. Esc,
Tab, Left at the first column, and a press outside the columns all close the
menu through the `open` binding as `on_open_change(false)`, so one message
handles every way of dismissing it.

## Styling

The trigger's default, focus, and hover backdrops and the panel's colors match
[Select's](./select#styling), so an open menu and an open select share one tint
ladder. The panel continues the focused trigger's fill, the cursor steps one
rung further, and an item with an open submenu sits between. `MenuStyle` adds
the open row, hints, headings and separators, and destructive text.

Override one `Menu` with `.style(...)`. The closure receives the active theme
each render, so a derived style follows theme switches:

```rust
use ratcn::MenuStyle;

Menu::new("Actions", items).style(|theme| {
    let mut style = MenuStyle::from_theme(theme);
    style.selected_marker = theme.accent;
    style
})
```

`MenuStyle::border_style` picks the line-drawing glyphs of the panel's border and
separators, `BorderStyle::Rounded` by default.

`MenuStyle::fallback()` is the no-theme starting point: plain ANSI colors that
render on any terminal.

## Paint-only widget

`MenuWidget` paints a menu without focus or events. It is an ordinary Ratatui
widget, so it works in a plain Ratatui app with no `Ratcn` runtime. Its
trigger is as wide as its label, and its open columns paint below it, inside
the area you give the widget, rather than in popup layers:

```rust
use ratcn::MenuWidget;

frame.render_widget(
    MenuWidget::new("Actions", &items)
        .open(true)
        .focused_item(Some(&Action::Noor))
        .focused(menu_has_focus)
        .hovered(pointer_is_over_menu)
        .disabled(menu_is_disabled)
        .themed(&theme),
    area,
);
```

Replace `.themed(...)` with `.style(...)` to supply exact colors.

## Keyboard and mouse

| Input | Does |
|---|---|
| `Enter` `Space` | Open the menu; enter a submenu or run the action while open |
| `↑` `↓` &nbsp;`k` `j` &nbsp;`Ctrl+P` `Ctrl+N` | Open the menu; move the cursor while open |
| `Home` `End` `Page Up` `Page Down` &nbsp;`Ctrl+U` `Ctrl+D` | Move the cursor while open |
| `→` `l` | Enter a submenu |
| `←` `h` | Return to the parent column; close at the first column |
| `Esc` | Close the menu |
| `Tab` `Shift+Tab` | Close the menu; the next press moves focus |
| Click the trigger | Open or close the menu |
| Pointer motion | Move the cursor; open a submenu when the columns can stay in place and it would not cover the pointer |
| Click | Enter the submenu or run the action under the pointer |
| Click a column's title | Return to its parent |
| Wheel | Scroll the column under the pointer, leaving the cursor |

Keyboard focus stays on the trigger while the menu is open. Other letters,
other modified keys, and pastes bubble to your app: `Menu` has no typeahead.
See [Keyboard](../concepts/keyboard) for the rules every component shares.

Mouse input needs capture enabled in the host. See [Mouse input](../concepts/mouse).

## Full API

See
[`Menu`](https://docs.rs/ratcn/latest/ratcn/struct.Menu.html),
[`MenuItem`](https://docs.rs/ratcn/latest/ratcn/struct.MenuItem.html),
[`MenuWidget`](https://docs.rs/ratcn/latest/ratcn/struct.MenuWidget.html),
and [`MenuStyle`](https://docs.rs/ratcn/latest/ratcn/struct.MenuStyle.html)
on docs.rs for the full API.

## See also

Use [Select](./select) when the user chooses a value rather than runs an
action.
