---
description: "Paint ordering and the three layer kinds in ratcn: hint, popup, and modal, plus viewports and the app-owned modal stack that drives them."
---

# Layers and modals

The runtime paints in declaration order: what you declare later paints on top of
what you declared earlier. Nothing paints during the declaration itself. Every
paint is queued where it was reached and replayed in that order once the tree is
complete, so the order you see on screen is the order you wrote.

Two mechanisms go beyond that order: **layers** for content that must float
above everything, and **viewports** for content that scrolls inside a window.
Pick the smallest one that does the job:

| Mechanism | Paint time and purpose | Interaction |
| --- | --- | --- |
| `paint` / `paint_widget` | Declaration order; ordinary Ratatui decoration or paint-only widgets | None |
| `component` | Declaration order, the component before its descendants | Identity, geometry, focus, hover, events |
| `hint` | A layer that explains: tooltips | Paints only; not a pointer or focus target |
| `popup` | A layer that offers a choice: dropdowns, menus | Own events; no dim, no capture, no focus stealing |
| `modal` | A layer that takes over: dialogs | Dims, captures, holds focus, traps keys |
| `viewport` | Declaration order, clipped to a visible rectangle | Descendants keep identity, focus, and events, in logical coordinates |

A passive overlay that must land on top of later siblings, such as a floating
dragged card, is a `hint`: it paints above everything declared outside it and
takes no input, so the pointer still reaches whatever it floats over. When the
ordering already works out, a `paint` closure in the right declaration position
is simpler. Decoration that must sit above every layer, modals included (a
toast stack, say), is painted by the app onto the buffer after `render`
returns.

## The three layer kinds

All three are one mechanism: a subtree that paints after everything declared
outside it, and so above it. They differ only in policy. Layers paint in the
order they were declared, except that a layer outside the topmost modal paints
beneath that modal whatever the order.

Each one is callable from anywhere in the tree and anchors its subtree at the
declaring node, so `if open { ctx.popup(...) }` inside a component is the whole
ceremony.

Layers are **transparent**. A layer covers exactly the cells its content writes,
and everything else shows what is beneath it. A layer that should hide what it
covers paints a background first (a `Clear` over its area, then a filled
block), which is what the built-in dialog, select panel, and tooltip bubble do.
A modal's dim applies beneath it either way. Layer paint is clipped to the
render area, but a widget in a layer lays out against the whole area it was
declared with, so a click on a clipped layer still lands on what it shows. To
fit a layer to the space there is, declare it at an area inside
`ctx.frame_area()`. A single paint may cover 262,144 cells, or as many as the
render area holds if that is more, and panics above that.

A **hint** takes nothing. It is not a pointer target, so a press over it goes
to whatever it covers, and nothing inside it can hold focus even if the
component claims to be focusable. Because it takes no input it has no dismissal
of its own: whatever state opened it is what closes it. See
[Tooltip](../components/tooltip).

A **popup** blocks pointer input over exactly its own footprint. A press inside
it that nothing handles is consumed at the popup root rather than reaching the
control beneath. A press outside, with any button, routes to whatever is
visibly there and also emits the popup's `on_dismiss` message, unless the
control it lands on answers the press with a message of its own. In an app
with a focus binding, the press that closes a popup moves focus but does not
activate: its motion and release reach nothing, the release only moves focus
to the control the press landed on, and the next click activates. The release
only focuses even if the app keeps the popup open. A press that leaves the
grid, or whose target vanishes before the release, moves no focus. A control
that already holds focus is clicked as usual. Focus is never stolen: move it in
with your own message, in the same update that opens the popup.
Keys bubble *through* the popup root to the component that declared it. See
[Select](../components/select).

A **modal** is the strongest: it becomes the **active layer**. While it is open
the area behind is dimmed, keyboard and mouse routing are confined to it, and
input that nothing inside handles is absorbed rather than reaching the UI
underneath. Declare stacked modals bottom to top.

## Modal state in your app

Whether a modal is open is app state, like everything else. `ModalState` stores
the stack of open modal IDs and, for each, the focus to restore when it closes.
Open and close it in `update`, and declare the modal whenever your state says
it is open:

```rust
state.modals.open("confirm", &mut state.focus)?;

let area = frame.area();
ratcn.render(frame, area, &state, &state.theme, |ctx| {
    // Base paint and declarations first.
    if state.modals.is_open("confirm") {
        let area = ctx.area();
        ctx.modal("confirm", confirm_dialog(), area);
    }
});

state.modals.close(&mut state.focus);
```

`open` saves the current focus and moves focus intent to the new modal.
`close` pops the top modal and restores its exact saved focus. The runtime
provides the stack and the focus bookkeeping; *when* and *which* modal opens
stays your decision.

The modal root does not have to be a component. `DeclareCtx::modal_scope` opens
the same layer around a plain scope closure, where you paint your own chrome and
declare children with `component`, exactly like a base-layer panel. Reach for
it to hand-roll a dialog-like layer that stays entirely app-owned. `Dialog` is
the packaged alternative, with chrome, dragging, and dismiss keys built in.

## Binding the stack

Tell the runtime where your modal stack lives:

```rust
let ratcn = Ratcn::new()
    .modals(|state: &AppState| &state.modals);
```

With the binding in place, every render must declare exactly the modal IDs the
state says are open. A mismatch is a declaration bug and fails the render. The
binding also covers the brief gap between opening or closing a modal in
`update` and the redraw that reflects it: events arriving in that gap are
consumed instead of landing on a layer your state considers closed.

Focus takeover does not depend on this binding. The topmost eligible modal
takes over default focus, and declared paths it covers, when it has a focusable
target. Explicit `FocusState::none()` stays unfocused, and an intent naming an
absent path stays parked. Merely declaring a modal does not reset the focus the
app holds; `ModalState::open` saves that focus and resets it to `default()`, so
the modal can take it, and closing restores the snapshot.

Only modals have semantic state to validate this way. Popups and hints are
opened by whatever app state your own component reads, and the runtime holds
nothing about them between frames.

See [Dialog](../components/dialog) for the packaged modal component.

## Viewports

`DeclareCtx::viewport` opens a clipped logical space. Descendants are declared
against content as wide as the visible rectangle and as tall as the content
height you give it, and the offset names the first content row on screen. An
offset past the end is clamped to the last one that fills the rectangle.
Everything a descendant sees is in that logical space (its area, its paint,
and the pointer coordinates its events carry), so a component inside a
viewport needs to know nothing about the scrolling around it. A viewport
declared inside another viewport panics, unless a layer opens between them.

Layers escape the viewport entirely. A `modal`, `popup`, or `hint` takes its
area in the coordinates of the declaration that gave it, opens at the place on
screen those coordinates name, and declares in screen coordinates from there:
its `ctx.area()`, its frame area, and everything it declares. Content inside a
layer therefore paints at `ctx.area()`, not at a rectangle captured before the
layer opened. A dropdown near the bottom edge of a scroll area stays whole, a
dialog opened from content that has scrolled away is still on screen, and a
scroll area inside a dialog or a popup inside a scroll area is ordinary
nesting. A popup or hint follows the declaration it was reached from out of
sight: once the viewport has scrolled that declaration off screen, the layer is
skipped for the frame, and it comes back with its anchor.

When focus reaches a descendant the viewport is clipping, the runtime calls
[`Component::reveal_in_viewport`](https://docs.rs/ratcn/latest/ratcn/runtime/trait.Component.html#method.reveal_in_viewport)
on the component that opened the viewport, with that descendant's logical area,
and the component scrolls it into view. This covers every way focus moves: Tab,
a press, a path the app stores from its own update function, and a target the
frame declares for the first time, such as startup focus, focus handed back as
a modal closes, or a row appended and focused together. The scroll lands in the
same frame, before it paints.

[ScrollArea](../components/scroll-area) is this mechanism packaged with a
scrollbar and wheel and key handling.
