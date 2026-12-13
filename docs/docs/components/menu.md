---
description: "Route a support ticket through nested action menus in a Ratatui application."
---

# Menu

Offer related actions from one button. Try **Assign → Engineering → Noor**
in this support queue. The ticket stays visible when the menu closes.

<div class="ratcn-preview-window" style="--ratcn-preview-height: 370px">
  <div class="ratcn-preview-chrome" aria-hidden="true">
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-dot"></span>
    <span class="ratcn-preview-url">cargo run -p menu</span>
  </div>
  <div class="ratcn-preview-body">
    <iframe class="ratcn-component-preview-frame" src="../../../demos/menu-demo/index.html" title="Nested menu demo: assign a support ticket"></iframe>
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
.item_focus(|s: &State| s.menu, Msg::Menu)
.on_select(Msg::Run);
ctx.component("actions", menu, button_row);
```

## One key describes the whole menu

Store `Option<Action>` in your app. `None` closes the menu. `Some(Action::Noor)`
opens **Assign** and highlights **Noor**. Use unique keys across all levels.
Keep shortcuts in the app; `hint` only prints the hint.

```rust
Msg::Menu(key) => state.menu = key,
Msg::Run(action) => {
    state.menu = None;
    state.apply(action);
}
```

Branch and leaf keys share one type so a single binding can express any
path. Only leaves reach `on_select`. `MenuItem::heading("Export")` and
`MenuItem::separator()` need no key. `.checked(is_current)` shows a choice;
your handler decides which other choices to clear.

When columns no longer fit, the deepest ones stay visible. Click a submenu's
title to go back even when its parent is off screen. Empty submenus and
branches with no enabled action are skipped. A submenu opens level with the
row that opened it, over its parent's border. It shifts up to stay on screen
and opens to the left when the right has no room. Each column covers only its
own rows: the app shows through around it, and a press there closes the menu
like any outside press. Allow room for the button and
at least three rows above or below it.

## Styling

Size the one-line trigger with `menu.width()`. `MenuStyle` follows
[Select](./select)'s tint ladder: the open panel continues the focused
trigger's fill, the highlighted action steps one rung further, and rows with
an open submenu sit between. Actions use muted text until highlighted, and a
checked marker uses the theme's primary color. Use `.destructive(true)` for
destructive actions and `.style(|theme| MenuStyle::from_theme(theme))` to
customize the palette.

## Paint-only widget

`MenuWidget` paints the open columns in the rectangle you give it:

```rust
frame.render_widget(MenuWidget::new(&items, &Action::Noor)
    .themed(&theme), panel);
```

## Keyboard and mouse

| Input | Does |
|---|---|
| Enter, Space, click | Open the [popup](../concepts/layers-and-modals), enter a branch or run a leaf |
| Up/Down, `k`/`j`, Ctrl+P/N | Open or move within a column |
| Home/End, Page Up/Down, Ctrl+U/D | Jump to an end, page or half-page |
| Right or `l` / Left or `h` | Enter a branch / go back |
| Hover | Move the cursor; open a branch when the parent can stay in place |
| Wheel | Scroll the column under the pointer without changing the cursor |
| Esc, Tab, Shift+Tab, outside press | Close the entire menu |

## Limits

Keyboard focus stays on the button. The first Tab closes the popup; the next
moves focus. The trigger anchors the popup, not the mouse position. There is
no typeahead. Labels and hints occupy one line. The standalone widget uses
`MenuStyle::fallback()` unless you pass a theme or exact colors.

## Full API

[Menu](https://docs.rs/ratcn/latest/ratcn/struct.Menu.html) · [MenuWidget](https://docs.rs/ratcn/latest/ratcn/struct.MenuWidget.html) · [Demo source](https://github.com/kristoferlund/ratcn/tree/main/demos/menu)
