---
description: Every key ratcn components respond to, from traversal and navigation to commit and dismiss, plus the rules that decide which keys a component claims.
---

# Keyboard

Tab moves between independent controls. Arrows and their Vim aliases move
within a control that has items or values to navigate. A panel containing
several buttons or checkboxes does not turn them into a list.

## The map

### Traversal between components

| Key | Does |
|---|---|
| `Tab` | Focus the next focusable component |
| `Shift+Tab` | Focus the previous one |

Traversal belongs to the runtime, not to components. `Tab` wrapping is set per
scope (see [Focus, hover, and identity](./focus-hover-identity)), and apps add
their own jumps with [`focus_key`](./focus-hover-identity#focus). To step
focus from another key, such as an arrow nothing handled, call
[`Ratcn::step_focus`](./focus-hover-identity#focus).

For example, in the showcase's Agent settings, Tab chooses a setting and
Left/Right or `h`/`l` changes its value. In Themes and Notifications, Up/Down or
`k`/`j` moves among the rows of one List. Buttons and individual checkboxes use
Tab/Shift+Tab, not arrows or Vim letters, to move focus.

### Navigation inside a component

Vertical controls are [List](../components/list), [Tree](../components/tree),
[Table](../components/table), and an open [Select](../components/select) or
[Menu](../components/menu):

| Keys | Moves the cursor |
|---|---|
| `↓` &nbsp;`j` &nbsp;`Ctrl+N` | one item forward |
| `↑` &nbsp;`k` &nbsp;`Ctrl+P` | one item back |
| `Home` / `End` | to the first / last enabled item |
| `PageDown` / `PageUp` | one viewport |
| `Ctrl+D` / `Ctrl+U` | half a viewport |

Horizontal controls are [Tabs](../components/tabs):

| Keys | Moves the cursor |
|---|---|
| `→` &nbsp;`l` &nbsp;`Ctrl+N` | one tab forward |
| `←` &nbsp;`h` &nbsp;`Ctrl+P` | one tab back |
| `Home` / `End` | to the first / last enabled tab |

[Cycle](../components/cycle) uses the same horizontal step keys to change its
value, but wraps at both ends. It has no Home/End or paging behavior.

[Slider](../components/slider) uses horizontal steps and clamps at the ends.
Home and End reach the minimum and maximum. Page Up adds a page; Page Down
subtracts one. `page_step` sets the number of steps per page (default ten).

List, Tree, Table, Select, Menu, and Tabs skip disabled items and clamp at the
ends. They consume navigation keys even at a boundary: pressing `j` at the last
List item does not move to the next component. If a List, Tree, or Table has no
item cursor yet, its first navigation key establishes one on the first enabled
item. With `column_focus` bound, Table also uses `←`/`→` and `h`/`l` to move
between columns; when the header has a sortable heading, stepping up from the
first row climbs onto the header so `Enter` or `Space` can sort its column. A
key set with Table's `sort_key` sorts the cursor's column from the rows too.

In a Tree, Right or `l` opens a branch or enters it; Left or `h` folds it
or goes to the parent. Enter/Space toggles a branch or selects a leaf.
With `select_branches(true)`, Enter selects a branch and Space toggles it.

A closed Select opens on Enter/Space or a vertical step key (Up/Down, `k`/`j`,
Ctrl+P/N). While open, the first Tab or Shift+Tab closes its panel without moving
component focus; the next traversal key moves focus normally.

A closed [Menu](../components/menu) opens the same way, and an open one moves
its cursor within a column like a Select. Right or `l` enters a submenu; Left or
`h` returns to the parent column and closes the menu at the first. Enter/Space
enters a submenu or runs an action. Esc, or the first Tab or Shift+Tab, closes
the whole menu without moving component focus.

### Scrolling content

[ScrollArea](../components/scroll-area) uses PageUp/PageDown to scroll one
viewport and Home/End to reach the bounds, without changing component focus.
Descendants receive these keys first, so a focused List pages its own items.
ScrollArea does not claim arrows, Vim letters, or Ctrl navigation chords.
Unlike item navigation, a scrolling key that cannot change the offset bubbles
to the app. Tab traversal reveals a focused descendant that was offscreen.

### Text fields

[Input](../components/input) and [TextArea](../components/textarea) route keys
by binding, not by effect. A key their editor binds belongs to the field even
where it changes nothing (`←` at the start of the text, `Ctrl+K` at its end),
and a chord the editor does not bind bubbles, so app hotkeys reach your app
wherever the cursor is.

- Every unmodified character is text: `j`, `h`, and Space are characters.
- Tab, Shift+Tab, Esc, and the function keys pass through, so traversal and
  dialogs keep working around a focused field. Input also leaves the vertical
  keys and the editor's chords for them.
- In a terminal, `Ctrl+C` and `Ctrl+X` copy and cut a selection, and bubble
  when there is none.
- In the browser, `Cmd+C`, `Cmd+X`, and `Cmd+V` on a Mac, `Ctrl+C`, `Ctrl+X`,
  and `Ctrl+V` elsewhere, and `Shift+Delete` off a Mac arrive as `Event::Copy`,
  `Event::Cut`, and `Event::Paste`, never as keys, so bind those events rather
  than the keys. Every other `Cmd` or `Super` chord is dropped there, so the
  Mac's `Cmd` editing chords do nothing in a field.

[CommandPalette](../components/command-palette) edits its query by the same
rules as Input. Up/Down, Ctrl+P/N, and Page Up/Down move between results.

Each component page lists its editing keys.

### Commit and dismiss

| Key | Does |
|---|---|
| `Enter` &nbsp;`Space` | Press a [Button](../components/button), toggle a [Checkbox](../components/checkbox), advance a Cycle, or commit the cursor in List, Tree, Table, Select, Menu, or Tabs |
| `Enter` | Submit an Input, or run the highlighted CommandPalette command |
| `Ctrl+Enter` &nbsp;`Ctrl+J` | Submit a TextArea, where Enter is a line break |
| `Esc` | Request dismissal of a [Dialog](../components/dialog), an open Select or Menu, a CommandPalette with `on_dismiss`, or a [Tooltip](../components/tooltip) with an open-change binding |

`Dialog`'s dismiss key is rebindable with [`dismiss_key`](../components/dialog),
which takes any `KeyChord`. Chord matching ignores Shift, so its default also
accepts Shift+Esc; Ctrl/Alt must match. Select, Menu, CommandPalette, and
Tooltip require plain Esc, so inside a Dialog, Shift+Esc passes an open Select,
Menu, or Tooltip by and dismisses the Dialog itself. A read-only Tooltip
(`open_when`) leaves Esc to its ancestors or the app. Components require their
action bindings to emit these changes; disabled controls do not activate.

The browser previews on this site also release keyboard capture on Esc. That
is the preview host's behavior, separate from component dismissal.

## The rules behind the map

Three rules decide whether a component claims a key at all. They matter because
they are what keeps your app's own hotkeys working.

**Components claim their documented keys.** `Ctrl+S` is not a List key and can
reach your save handler. Most component keys are unmodified; the Ctrl
navigation chords in the tables above are the exceptions, and horizontal
controls do not claim Ctrl+U/D.
Dialog dismissal and app focus shortcuts follow their configured `KeyChord`.

**Shift is not item navigation.** `J` is not `j`; Shift-modified item navigation
is left unclaimed. Shift+Tab still traverses backward between controls.

**An unhandled key bubbles.** A key a component does not recognize is reported
as ignored, and travels up to its ancestors and then to your app. So a
single-letter hotkey can keep working while a List has focus, except for its
vertical navigation letters (`j`, `k`). Horizontal controls take `h` and `l`
instead, and a Tree, an open Menu and a Table with `column_focus` take all four. Modal scopes prevent unhandled keys from reaching the underlying app.

An ancestor hotkey does not override a key consumed by its child. If your app
deliberately needs to override `j`, check it before calling `Ratcn::handle_event`
(see [Host integration](./host-integration)). Do not globally translate Vim
letters into traversal keys: a custom text editor needs to receive its own
text and editing keys first.

## Key releases

Most components only act on key presses. An app that tracks held keys, such as
a game, can listen for releases as well: open the session with
`SessionOptions::new().key_releases()` and attach `.on_key_release(...)` to a
[Canvas](../components/canvas). Custom components opt in with
`ScopeOptions::default().key_releases(true)` and match `Event::KeyRelease`.

For components that opt in, the runtime records which component received each
press so the matching release returns to that same target, even if focus moves
or a modal opens in the meantime. Removing the target cancels the pairing, and
a release never moves focus. Components that do not opt in record no held keys.
Backends distinguish `Event::KeyRepeat` from a fresh press: the runtime routes
repeats to the original target as `Event::Key` (suppressing them while a modal
covers it), while a fresh press starts a new pairing.

The runtime tracks up to 32 simultaneous held keys, dropping the oldest if
releases are lost. When the terminal loses focus, reset your app's held actions
and call `ratcn.clear_held_keys()`. Letters pair regardless of case, and `Tab`
pairs with `BackTab`. Because some backends lose the base key of shifted symbols
(`!` may arrive on release as `1`), an unmatched symbol release is still offered
to the focused target with the character the backend reported when only one
non-letter character is held there. Avoid binding held actions to shifted
symbols if exact pairing matters.

Key releases require a terminal that supports the
[kitty keyboard protocol](https://sw.kovidgoyal.net/kitty/keyboard-protocol/),
such as kitty, Ghostty, or foot. Other terminals ignore the request and report
presses only. Crossterm on Windows reports releases without being asked, while
the browser does not report them.

## Keys outside the map

Typing a letter does not jump to a matching item: there is no typeahead.

A backend key this vocabulary has no place for, such as a modifier key on its
own or a function key beyond `F(u8)`, does not convert into an `Event` and is
ignored. See
[`KeyCode`](https://docs.rs/ratcn/latest/ratcn/runtime/enum.KeyCode.html) for
the full list of what is representable.
