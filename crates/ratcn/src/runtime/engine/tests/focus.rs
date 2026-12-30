//! Where focus resolves to, how Tab and focus keys move it, and what happens
//! to a path whose target is not in the tree.

use super::*;
use crate::test_support::{key as press, release};
use crate::{ButtonSize, ButtonWidget};
use ratatui::widgets::Widget;

#[test]
fn no_focus_paints_neither_button_ring_while_default_and_empty_intent_still_choose_first() {
    for (focus, auto) in [
        (FocusState::none(), false),
        (FocusState::default(), true),
        (FocusState::intent([] as [&str; 0]), true),
    ] {
        let state = FocusTestState { focus };
        let mut driver = focus_driver(20, 3);
        driver.render(&state, |ctx| {
            for (id, x) in [("first", 0), ("last", 10)] {
                ctx.component(
                    id,
                    Button::new(id)
                        .outline()
                        .size(ButtonSize::Large)
                        .on_press(move || FocusTestMsg::Activated(vec![ChildId::Static(id)])),
                    Rect::new(x, 0, 10, 3),
                );
            }
        });

        let mut expected = Buffer::empty(driver.area());
        for (id, x) in [("first", 0), ("last", 10)] {
            ButtonWidget::new(id)
                .outline()
                .size(ButtonSize::Large)
                .themed(&Theme::default_dark())
                .focused(auto && x == 0)
                .render(Rect::new(x, 0, 10, 3), &mut expected);
        }
        assert_eq!(driver.buffer(), &expected);
        if !auto {
            assert!(driver.ratcn.resolved_focus.is_none());
            assert_eq!(
                driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
                EventResult::Ignored,
                "no base control receives keyboard activation while none is focused"
            );
        }
    }
}

#[test]
fn traversal_root_hotkeys_and_pointer_focus_can_enter_a_blurred_tree() {
    for (event, target) in [
        (Event::Key(KeyEvent::new(KeyCode::Tab)), "first"),
        (Event::Key(KeyEvent::new(KeyCode::BackTab)), "last"),
        (Event::Key(KeyEvent::new(KeyCode::Char('x'))), "last"),
        (mouse(MouseKind::Down(MouseButton::Left), 11, 0), "last"),
    ] {
        let mut state = FocusTestState {
            focus: FocusState::none(),
        };
        let mut driver = Driver::with(
            Ratcn::new()
                .focus(|state: &FocusTestState| &state.focus, FocusTestMsg::Focus)
                .focus_key('x', ["last"]),
            20,
            1,
        );
        driver.render(&state, |ctx| {
            ctx.component("first", FocusLeaf::enabled(), Rect::new(0, 0, 8, 1));
            ctx.component("last", FocusLeaf::enabled(), Rect::new(10, 0, 8, 1));
        });

        let expected = FocusState::intent([target]);
        assert_eq!(
            driver.ratcn.focus_path(&[ChildId::Static(target)]),
            Some(expected.clone()),
            "programmatic focus requests remain available while blurred"
        );
        let EventResult::Emit(FocusTestMsg::Focus(focus)) = driver.event(event, &state) else {
            panic!("input must be able to focus {target} from none");
        };
        assert_eq!(focus, expected);
        assert!(!focus.is_none());
        state.focus = focus;
        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
            EventResult::Emit(FocusTestMsg::Activated(vec![ChildId::Static(target)])),
            "the focus message must leave the tree ready for keyboard input"
        );
    }
}

struct FocusComposite {
    parent_rendered: FocusRenderLog,
    child_rendered: FocusRenderLog,
}

impl Component<FocusTestState, FocusTestMsg> for FocusComposite {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, FocusTestState, FocusTestMsg>) {
        let area = ctx.area();
        ctx.component(
            ChildId::Static("child"),
            FocusLeaf::recording(Rc::clone(&self.child_rendered)),
            area,
        );
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_, FocusTestState>) {
        self.parent_rendered
            .borrow_mut()
            .push((ctx.focused(), ctx.contains_focus()));
    }

    fn handle_event(
        &mut self,
        event: &Event,
        _state: &FocusTestState,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<FocusTestMsg> {
        match event {
            Event::Key(key) if key.code == KeyCode::Char('p') => {
                EventResult::Emit(FocusTestMsg::Parent(ctx.path().to_vec()))
            }
            _ => EventResult::Ignored,
        }
    }

    fn scope_options(&self, _state: &FocusTestState) -> ScopeOptions {
        ScopeOptions::default()
    }
}

struct EmptyComposite {
    rendered: FocusRenderLog,
    focusable: bool,
}

impl Component<FocusTestState, FocusTestMsg> for EmptyComposite {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, FocusTestState, FocusTestMsg>) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_, FocusTestState>) {
        self.rendered
            .borrow_mut()
            .push((ctx.focused(), ctx.contains_focus()));
    }

    fn scope_options(&self, _state: &FocusTestState) -> ScopeOptions {
        ScopeOptions::default().focusable(self.focusable)
    }
}

fn render_timing_button(
    driver: &mut Driver<ButtonTimingState, ButtonTimingMsg>,
    state: &ButtonTimingState,
    message: impl Fn() -> ButtonTimingMsg + 'static,
) {
    let message = Rc::new(message);
    let area = driver.area();
    driver.render(state, |ctx| {
        let message = Rc::clone(&message);
        ctx.component(
            ChildId::Static("save"),
            Button::new("Save")
                .disabled(state.saving)
                .on_press(move || message()),
            area,
        );
    });
}

#[test]
fn startup_focus_renders_and_routes_to_the_first_focusable_leaf() {
    let state = FocusTestState::default();
    let rendered = Rc::new(RefCell::new(Vec::new()));
    let first_rendered = Rc::clone(&rendered);
    let second_rendered = Rc::clone(&rendered);
    let mut driver = wrapping_focus_driver(10, 3);

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("pane"),
            Rect::ZERO,
            ScopeOptions::default(),
            |ctx| {
                ctx.component(
                    ChildId::Static("first"),
                    FocusLeaf::recording(Rc::clone(&first_rendered)),
                    area,
                );
                ctx.component(
                    ChildId::Static("second"),
                    FocusLeaf::recording(Rc::clone(&second_rendered)),
                    area,
                );
            },
        );
    });

    // Paint reports the resolved focus, once per leaf: startup focus
    // landed on the first, and that is what painted focused.
    assert_eq!(*rendered.borrow(), vec![(true, true), (false, false)]);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(FocusTestMsg::Activated(vec![
            ChildId::Static("pane"),
            ChildId::Static("first"),
        ]))
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("pane"),
            ChildId::Static("second"),
        ])))
    );
}

#[test]
fn startup_focus_skips_collapsed_candidates_and_routing_agrees() {
    let state = FocusTestState::default();
    let collapsed = Rc::new(RefCell::new(Vec::new()));
    let visible = Rc::new(RefCell::new(Vec::new()));
    let mut driver = focus_driver(10, 2);

    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("group"),
            Rect::new(0, 0, 4, 1),
            ScopeOptions::default(),
            |ctx| {
                ctx.component(
                    ChildId::Static("collapsed"),
                    FocusLeaf::recording(Rc::clone(&collapsed)),
                    Rect::new(0, 0, 0, 1),
                );
            },
        );
        ctx.component(
            ChildId::Static("visible"),
            FocusLeaf::recording(Rc::clone(&visible)),
            Rect::new(5, 0, 4, 1),
        );
    });

    // Focus resolves between the passes against actual geometry, so the
    // zero-area candidate is never targeted: startup focus lands on the
    // visible leaf, paints there, and routes there — render and routing
    // agree because both come from the same resolution.
    assert_eq!(*collapsed.borrow(), [(false, false)]);
    assert_eq!(*visible.borrow(), [(true, true)]);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(FocusTestMsg::Activated(vec![ChildId::Static("visible")])),
        "routing targets the leaf that actually painted focused"
    );
}

#[test]
fn empty_focus_renders_and_routes_to_the_active_modal() {
    let state = FocusTestState::default();
    let base = Rc::new(RefCell::new(Vec::new()));
    let modal = Rc::new(RefCell::new(Vec::new()));
    let mut driver = focus_driver(10, 3);

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.component(
            ChildId::Static("base"),
            FocusLeaf::recording(Rc::clone(&base)),
            area,
        );
        ctx.modal(
            ChildId::Static("modal"),
            FocusLeaf::recording(Rc::clone(&modal)),
            area,
        );
    });

    // Startup focus resolves once, against the complete tree — the modal
    // is already known, so only the modal paints focused.
    assert_eq!(*base.borrow(), [(false, false)]);
    assert_eq!(*modal.borrow(), [(true, true)]);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(FocusTestMsg::Activated(vec![ChildId::Static("modal")]))
    );
}

#[test]
fn composite_reports_focus_within_and_receives_bubbled_events() {
    let state = FocusTestState::default();
    let parent_rendered = Rc::new(RefCell::new(Vec::new()));
    let child_rendered = Rc::new(RefCell::new(Vec::new()));
    let mut driver = wrapping_focus_driver(10, 3);

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.component(
            ChildId::Static("composite"),
            FocusComposite {
                parent_rendered: Rc::clone(&parent_rendered),
                child_rendered: Rc::clone(&child_rendered),
            },
            area,
        );
    });

    assert_eq!(*parent_rendered.borrow(), vec![(false, true)]);
    assert_eq!(*child_rendered.borrow(), vec![(true, true)]);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Char('p'))), &state),
        EventResult::Emit(FocusTestMsg::Parent(vec![ChildId::Static("composite")]))
    );
}

#[test]
fn empty_composite_does_not_claim_sibling_focus_but_can_focus_itself() {
    let state = FocusTestState::default();
    let empty_rendered = Rc::new(RefCell::new(Vec::new()));
    let leaf_rendered = Rc::new(RefCell::new(Vec::new()));
    let mut driver = Driver::<FocusTestState, FocusTestMsg>::new(10, 3);

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.component(
            ChildId::Static("empty"),
            EmptyComposite {
                rendered: Rc::clone(&empty_rendered),
                focusable: false,
            },
            area,
        );
        ctx.component(
            ChildId::Static("leaf"),
            FocusLeaf::recording(Rc::clone(&leaf_rendered)),
            area,
        );
    });

    assert_eq!(*empty_rendered.borrow(), vec![(false, false)]);
    assert_eq!(*leaf_rendered.borrow(), vec![(true, true)]);

    empty_rendered.borrow_mut().clear();
    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.component(
            ChildId::Static("empty"),
            EmptyComposite {
                rendered: Rc::clone(&empty_rendered),
                focusable: true,
            },
            area,
        );
    });
    assert_eq!(*empty_rendered.borrow(), vec![(true, true)]);
}

#[test]
fn tab_and_backtab_traverse_siblings_and_honor_nested_escape_and_wrap() {
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("left"), ChildId::Static("a2")]),
    };
    let mut driver = wrapping_focus_driver(10, 3);

    let render =
        |driver: &mut Driver<FocusTestState, FocusTestMsg>, state: &FocusTestState, left_wrap| {
            let area = driver.area();
            driver.render(state, |ctx| {
                ctx.component(ChildId::Static("before"), FocusLeaf::enabled(), area);
                ctx.scope(
                    ChildId::Static("left"),
                    Rect::ZERO,
                    ScopeOptions::default().tab_wrap(left_wrap),
                    |ctx| {
                        ctx.component(ChildId::Static("a1"), FocusLeaf::enabled(), area);
                        ctx.component(ChildId::Static("a2"), FocusLeaf::enabled(), area);
                    },
                );
                ctx.scope(
                    ChildId::Static("right"),
                    Rect::ZERO,
                    ScopeOptions::default(),
                    |ctx| {
                        ctx.component(ChildId::Static("b1"), FocusLeaf::enabled(), area);
                    },
                );
            });
        };

    render(&mut driver, &state, TabWrap::Escape);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::BackTab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("left"),
            ChildId::Static("a1"),
        ])))
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("right"),
            ChildId::Static("b1"),
        ])))
    );
    state.focus = FocusState::intent([ChildId::Static("left"), ChildId::Static("a1")]);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::BackTab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([ChildId::Static(
            "before"
        ),])))
    );

    render(&mut driver, &state, TabWrap::Wrap);
    state.focus = FocusState::intent([ChildId::Static("left"), ChildId::Static("a2")]);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("left"),
            ChildId::Static("a1"),
        ])))
    );
    state.focus = FocusState::intent([ChildId::Static("left"), ChildId::Static("a1")]);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::BackTab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("left"),
            ChildId::Static("a2"),
        ])))
    );
}

#[test]
fn both_shift_tab_representations_traverse_backward_but_ctrl_and_alt_do_not() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("second")]),
    };
    let mut driver = focus_driver(10, 2);
    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.component("first", FocusLeaf::enabled(), area);
        ctx.component("second", FocusLeaf::enabled(), area);
    });

    let key = |code, modifiers| Event::Key(KeyEvent { code, modifiers });
    for code in [KeyCode::Tab, KeyCode::BackTab] {
        assert_eq!(
            driver.event(
                key(
                    code,
                    Modifiers {
                        shift: true,
                        ..Modifiers::NONE
                    },
                ),
                &state,
            ),
            EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([ChildId::Static(
                "first"
            ),])))
        );
    }
    for code in [KeyCode::Tab, KeyCode::BackTab] {
        for modifiers in [
            Modifiers {
                ctrl: true,
                shift: true,
                ..Modifiers::NONE
            },
            Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::NONE
            },
        ] {
            assert_eq!(
                driver.event(key(code, modifiers), &state),
                EventResult::Ignored
            );
        }
    }
}

#[test]
fn arrows_and_vi_keys_do_not_traverse_independent_components() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("first")]),
    };
    let mut driver = focus_driver(10, 2);
    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.component("first", FocusLeaf::enabled(), area);
        ctx.component("second", FocusLeaf::enabled(), area);
    });

    for code in [
        KeyCode::Left,
        KeyCode::Right,
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::Char('h'),
        KeyCode::Char('j'),
        KeyCode::Char('k'),
        KeyCode::Char('l'),
    ] {
        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(code)), &state),
            EventResult::Ignored,
            "{code:?} belongs to the focused control, not focus traversal"
        );
    }
}

#[test]
fn reordering_preserves_identity_and_changes_tab_order() {
    let b = ChildId::Dynamic(Arc::from("b"));
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("items"), b.clone()]),
    };
    let mut driver = wrapping_focus_driver(10, 3);

    let render = |driver: &mut Driver<FocusTestState, FocusTestMsg>,
                  state: &FocusTestState,
                  ids: [ChildId; 3]| {
        let area = driver.area();
        driver.render(state, |ctx| {
            ctx.scope(
                ChildId::Static("items"),
                Rect::ZERO,
                ScopeOptions::default(),
                |ctx| {
                    for id in &ids {
                        ctx.component(id.clone(), FocusLeaf::enabled(), area);
                    }
                },
            );
        });
    };

    render(
        &mut driver,
        &state,
        [
            ChildId::Dynamic(Arc::from("a")),
            b.clone(),
            ChildId::Dynamic(Arc::from("c")),
        ],
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("items"),
            ChildId::Dynamic(Arc::from("c")),
        ])))
    );

    render(
        &mut driver,
        &state,
        [
            ChildId::Dynamic(Arc::from("c")),
            b.clone(),
            ChildId::Dynamic(Arc::from("a")),
        ],
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(FocusTestMsg::Activated(vec![ChildId::Static("items"), b,]))
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("items"),
            ChildId::Dynamic(Arc::from("a")),
        ])))
    );
    state.focus = FocusState::default();
}

#[test]
fn absent_and_partial_focus_park_then_recover_at_scope_edges() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("items"), ChildId::Static("missing")]),
    };
    let mut driver = wrapping_focus_driver(10, 3);

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("items"),
            Rect::ZERO,
            ScopeOptions::default(),
            |ctx| {
                ctx.component(ChildId::Static("first"), FocusLeaf::enabled(), area);
                ctx.component(ChildId::Static("last"), FocusLeaf::enabled(), area);
            },
        );
    });

    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Ignored
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("items"),
            ChildId::Static("first"),
        ])))
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::BackTab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("items"),
            ChildId::Static("last"),
        ])))
    );
}

#[test]
fn parked_future_tree_intent_resolves_when_target_reappears() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("items"), ChildId::Static("target")]),
    };
    let mut driver = focus_driver(10, 3);

    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("items"),
            Rect::ZERO,
            ScopeOptions::default(),
            |_| {},
        );
    });
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Ignored
    );

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("items"),
            Rect::ZERO,
            ScopeOptions::default(),
            |ctx| {
                ctx.component(ChildId::Static("target"), FocusLeaf::enabled(), area);
            },
        );
    });
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(FocusTestMsg::Activated(vec![
            ChildId::Static("items"),
            ChildId::Static("target"),
        ]))
    );
}

#[test]
fn absent_focus_escapes_an_empty_scope_but_wrap_traps_it() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("left"), ChildId::Static("removed")]),
    };
    let mut driver = wrapping_focus_driver(10, 3);

    let render = |driver: &mut Driver<FocusTestState, FocusTestMsg>, left_wrap| {
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.scope(
                ChildId::Static("left"),
                Rect::ZERO,
                ScopeOptions::default().tab_wrap(left_wrap),
                |_| {},
            );
            ctx.scope(
                ChildId::Static("right"),
                Rect::ZERO,
                ScopeOptions::default(),
                |ctx| {
                    ctx.component(ChildId::Static("b1"), FocusLeaf::enabled(), area);
                },
            );
        });
    };

    render(&mut driver, TabWrap::Escape);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("right"),
            ChildId::Static("b1"),
        ])))
    );

    render(&mut driver, TabWrap::Wrap);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Consumed
    );
}

#[test]
fn scope_only_intent_descends_to_the_first_enabled_leaf() {
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("pane")]),
    };
    let mut driver = wrapping_focus_driver(10, 3);

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("pane"),
            Rect::ZERO,
            ScopeOptions::default(),
            |ctx| {
                ctx.component(ChildId::Static("disabled"), FocusLeaf::disabled(), area);
                ctx.component(ChildId::Static("enabled"), FocusLeaf::enabled(), area);
            },
        );
    });

    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(FocusTestMsg::Activated(vec![
            ChildId::Static("pane"),
            ChildId::Static("enabled"),
        ]))
    );

    state.focus = FocusState::intent([ChildId::Static("pane"), ChildId::Static("disabled")]);
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Ignored
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("pane"),
            ChildId::Static("enabled"),
        ])))
    );
}

#[test]
fn focus_keys_resolve_relative_to_the_bubbling_scope() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("pane"), ChildId::Static("first")]),
    };
    let mut driver = wrapping_focus_driver(10, 3);

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("pane"),
            Rect::ZERO,
            ScopeOptions::default().focus_key('x', [ChildId::Static("second")]),
            |ctx| {
                ctx.component(ChildId::Static("first"), FocusLeaf::enabled(), area);
                ctx.component(ChildId::Static("second"), FocusLeaf::enabled(), area);
            },
        );
    });

    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Char('x'))), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([
            ChildId::Static("pane"),
            ChildId::Static("second"),
        ])))
    );

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("pane"),
            Rect::ZERO,
            ScopeOptions::default().focus_key('x', [ChildId::Static("second")]),
            |ctx| {
                ctx.component(
                    ChildId::Static("first"),
                    FocusLeaf::consuming_focus_key(),
                    area,
                );
                ctx.component(ChildId::Static("second"), FocusLeaf::enabled(), area);
            },
        );
    });
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Char('x'))), &state),
        EventResult::Consumed
    );
}

#[test]
fn focus_keys_normalize_chars_but_match_ctrl_and_alt_exactly() {
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("first")]),
    };
    let mut driver = Driver::with(
        Ratcn::new()
            .focus(|state: &FocusTestState| &state.focus, FocusTestMsg::Focus)
            .focus_key('c', [ChildId::Static("second")])
            .focus_key(
                KeyChord::from('m').ctrl().alt(),
                [ChildId::Static("second")],
            ),
        10,
        2,
    );
    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.component(ChildId::Static("first"), FocusLeaf::enabled(), area);
        ctx.component(ChildId::Static("second"), FocusLeaf::enabled(), area);
    });

    let key = |code, ctrl, alt, shift| {
        Event::Key(KeyEvent {
            code,
            modifiers: Modifiers { ctrl, alt, shift },
        })
    };
    let second = FocusTestMsg::Focus(FocusState::intent([ChildId::Static("second")]));
    assert_eq!(
        driver.event(key(KeyCode::Char('C'), false, false, true), &state),
        EventResult::Emit(second)
    );
    assert_eq!(
        driver.event(key(KeyCode::Char('c'), true, false, false), &state),
        EventResult::Ignored
    );
    for (ctrl, alt) in [(false, false), (true, false), (false, true)] {
        assert_eq!(
            driver.event(key(KeyCode::Char('m'), ctrl, alt, false), &state),
            EventResult::Ignored
        );
    }
    assert!(matches!(
        driver.event(key(KeyCode::Char('m'), true, true, false), &state),
        EventResult::Emit(FocusTestMsg::Focus(_))
    ));

    state.focus = FocusState::intent([ChildId::Static("second")]);
    assert_eq!(
        driver.event(key(KeyCode::Char('C'), false, false, true), &state),
        EventResult::Consumed,
        "an already-satisfied focus shortcut must not emit redundant state"
    );
}

#[test]
fn invalid_inner_focus_key_falls_back_to_the_outer_binding() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("pane"), ChildId::Static("first")]),
    };
    let mut driver = Driver::with(
        Ratcn::new()
            .focus(|state: &FocusTestState| &state.focus, FocusTestMsg::Focus)
            .focus_key('x', [ChildId::Static("outside")]),
        10,
        3,
    );

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("pane"),
            Rect::ZERO,
            ScopeOptions::default().focus_key('x', [ChildId::Static("missing")]),
            |ctx| {
                ctx.component(ChildId::Static("first"), FocusLeaf::enabled(), area);
            },
        );
        ctx.component(ChildId::Static("outside"), FocusLeaf::enabled(), area);
    });

    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Char('x'))), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([ChildId::Static(
            "outside"
        ),])))
    );
}

#[test]
fn events_before_the_first_render_are_ignored() {
    let state = FocusTestState::default();
    let mut driver = focus_driver(10, 3);

    assert!(!driver.ratcn.has_rendered);

    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Ignored
    );

    let failed = catch_unwind(AssertUnwindSafe(|| {
        driver.render(&state, |_| panic!("first render failed"));
    }));
    assert!(failed.is_err());
    assert!(!driver.ratcn.has_rendered);

    driver.render(&state, |_| {});

    assert!(driver.ratcn.has_rendered);
}

#[test]
fn semantic_modal_before_the_first_render_still_ignores_events() {
    let mut state = ModalTestState::default();
    state
        .modals
        .open(ChildId::Static("dialog"), &mut state.focus)
        .expect("open modal");
    let mut driver: Driver<ModalTestState, ModalTestMsg> = Driver::with(
        Ratcn::new().modals(|state: &ModalTestState| &state.modals),
        5,
        2,
    );

    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Ignored
    );
}

#[test]
fn button_events_use_last_rendered_disabledness_until_redraw() {
    let mut state = ButtonTimingState::default();
    let mut driver = Driver::with(
        Ratcn::new().focus(
            |state: &ButtonTimingState| &state.focus,
            ButtonTimingMsg::Focus,
        ),
        10,
        3,
    );
    let enter = Event::Key(KeyEvent::new(KeyCode::Enter));

    render_timing_button(&mut driver, &state, || ButtonTimingMsg::Save);
    let EventResult::Emit(first) = driver.event(enter.clone(), &state) else {
        panic!("rendered enabled button did not emit");
    };
    assert!(update_button_timing(&mut state, first));

    let EventResult::Emit(second) = driver.event(enter.clone(), &state) else {
        panic!("old enabled declaration did not handle the second event");
    };
    assert!(!update_button_timing(&mut state, second));
    assert_eq!(state.accepted_saves, 1);

    render_timing_button(&mut driver, &state, || ButtonTimingMsg::Save);
    assert_eq!(driver.event(enter.clone(), &state), EventResult::Ignored);

    state.saving = false;
    assert_eq!(driver.event(enter, &state), EventResult::Ignored);
}

#[test]
fn failed_render_keeps_the_previous_button_declaration_interactive() {
    let mut state = ButtonTimingState::default();
    let mut driver = Driver::with(
        Ratcn::new().focus(
            |state: &ButtonTimingState| &state.focus,
            ButtonTimingMsg::Focus,
        ),
        10,
        3,
    );
    render_timing_button(&mut driver, &state, || ButtonTimingMsg::Save);
    state.saving = true;

    let result = catch_unwind(AssertUnwindSafe(|| {
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("save"),
                Button::new("Replacement")
                    .disabled(true)
                    .on_press(|| ButtonTimingMsg::Replacement),
                area,
            );
            panic!("failed after staging replacement button");
        });
    }));

    assert!(result.is_err());
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(ButtonTimingMsg::Save)
    );
}

struct HoverFocusComposite;

impl Component<FocusTestState, FocusTestMsg> for HoverFocusComposite {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, FocusTestState, FocusTestMsg>) {
        let area = ctx.area();
        ctx.component(ChildId::Static("leaf"), FocusLeaf::enabled(), area);
    }

    fn scope_options(&self, _state: &FocusTestState) -> ScopeOptions {
        ScopeOptions::default()
    }
}

#[test]
fn focusable_decorative_scope_receives_mouse_focus_and_hover_context() {
    let rendered = Rc::new(RefCell::new(Vec::new()));
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("other")]),
    };
    let mut driver = Driver::with(
        Ratcn::new().focus(|state: &FocusTestState| &state.focus, FocusTestMsg::Focus),
        8,
        2,
    );
    let render = |driver: &mut Driver<FocusTestState, FocusTestMsg>, state: &FocusTestState| {
        driver.render(state, |ctx| {
            ctx.component(
                ChildId::Static("other"),
                FocusLeaf::enabled(),
                Rect::new(0, 0, 2, 2),
            );
            let rendered = Rc::clone(&rendered);
            ctx.scope(
                ChildId::Static("decoration"),
                Rect::new(3, 0, 5, 2),
                ScopeOptions::default().focusable(true),
                move |ctx| {
                    ctx.paint(move |ctx| {
                        rendered
                            .borrow_mut()
                            .push((ctx.hovered(), ctx.contains_hover()));
                    });
                },
            );
        });
    };

    render(&mut driver, &state);
    assert_eq!(
        driver.event(mouse(MouseKind::Moved, 4, 0), &state),
        EventResult::Consumed,
        "the decorative scope is a hover target, and the frame is now stale"
    );
    render(&mut driver, &state);
    // Frame one: not hovered. Frame two: the pointer rests on the scope,
    // and paint sees it.
    assert_eq!(*rendered.borrow(), [(false, false), (true, true)]);
    assert_eq!(
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 4, 0), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([ChildId::Static(
            "decoration"
        )])))
    );
}

/// A focusable leaf that queues a paint thunk from its own declaration, so
/// a test can see which node a thunk's flags are read from.
struct ThunkProbe(FocusRenderLog);

impl Component<FocusTestState, FocusTestMsg> for ThunkProbe {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, FocusTestState, FocusTestMsg>) {
        let log = Rc::clone(&self.0);
        ctx.paint(move |ctx| {
            log.borrow_mut().push((ctx.focused(), ctx.contains_focus()));
        });
    }

    fn scope_options(&self, _state: &FocusTestState) -> ScopeOptions {
        ScopeOptions::default().focusable(true)
    }
}

/// Paint queued from a declaration belongs to *that* declaration — not to
/// the root, and not to the outermost scope it happens to sit inside.
///
/// The scope's thunk carries the `focus-within` signal a container paints
/// its border from, and the leaf's carries `focused`. Recording both is
/// what makes the attribution visible: the two disagree only because each
/// thunk is read from its own node.
#[test]
fn a_scope_thunk_reports_focus_within_its_subtree() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("pane"), ChildId::Static("leaf")]),
    };
    let scope_flags = Rc::new(RefCell::new(Vec::new()));
    let leaf_flags = Rc::new(RefCell::new(Vec::new()));
    let mut driver = focus_driver(6, 1);

    let area = driver.area();
    driver.render(&state, |ctx| {
        let scope_flags = Rc::clone(&scope_flags);
        let leaf_flags = Rc::clone(&leaf_flags);
        ctx.scope(
            ChildId::Static("pane"),
            area,
            ScopeOptions::default(),
            move |ctx| {
                ctx.paint(move |ctx| {
                    scope_flags
                        .borrow_mut()
                        .push((ctx.focused(), ctx.contains_focus()));
                });
                ctx.component(ChildId::Static("leaf"), ThunkProbe(leaf_flags), area);
            },
        );
    });

    assert_eq!(
        *scope_flags.borrow(),
        [(false, true)],
        "the scope contains focus without being the focused leaf"
    );
    assert_eq!(
        *leaf_flags.borrow(),
        [(true, true)],
        "the leaf's own thunk is read from the leaf"
    );
}

#[test]
fn focus_path_validates_latest_surface_focusability_and_scope_descent() {
    let state = FocusTestState::default();
    let dynamic = ChildId::Dynamic(Arc::from("dynamic"));
    let mut driver = Driver::<FocusTestState, FocusTestMsg>::new(8, 2);
    assert!(
        driver
            .ratcn
            .focus_path(&[ChildId::Static("pane")])
            .is_none()
    );
    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("pane"),
            Rect::ZERO,
            ScopeOptions::default(),
            |ctx| {
                ctx.component(ChildId::Static("disabled"), FocusLeaf::disabled(), area);
                ctx.component(ChildId::Static("enabled"), FocusLeaf::enabled(), area);
            },
        );
        ctx.component(dynamic.clone(), FocusLeaf::enabled(), area);
    });

    assert_eq!(
        driver.ratcn.focus_path(&[ChildId::Static("pane")]),
        Some(FocusState::intent([
            ChildId::Static("pane"),
            ChildId::Static("enabled")
        ]))
    );
    assert!(
        driver
            .ratcn
            .focus_path(&[ChildId::Static("pane"), ChildId::Static("disabled")])
            .is_none()
    );
    assert_eq!(
        driver.ratcn.focus_path(std::slice::from_ref(&dynamic)),
        Some(FocusState::intent([dynamic.clone()]))
    );
    assert!(
        driver
            .ratcn
            .focus_path(&[ChildId::Static("missing")])
            .is_none()
    );

    driver.render(&state, |_| {});
    assert!(
        driver
            .ratcn
            .focus_path(std::slice::from_ref(&dynamic))
            .is_none()
    );
}

/// `step_focus` exists so an app can bind its own keys to traversal, which
/// only works if it answers exactly as Tab and Shift+Tab do.
#[test]
fn step_focus_names_the_target_tab_would_pick_without_moving_focus() {
    let leaves = ["a", "b", "c"];
    for wrapping in [false, true] {
        for (step, key) in [
            (Step::Forward, KeyCode::Tab),
            (Step::Backward, KeyCode::BackTab),
        ] {
            let stored = [FocusState::none(), FocusState::default()]
                .into_iter()
                .chain(leaves.map(|id| FocusState::intent([id])))
                .chain([FocusState::intent(["missing"])]);
            for focus in stored {
                let state = FocusTestState { focus };
                let mut driver = if wrapping {
                    wrapping_focus_driver(30, 1)
                } else {
                    focus_driver(30, 1)
                };
                assert_eq!(
                    driver.ratcn.step_focus(&state.focus, step),
                    None,
                    "nothing has rendered yet"
                );
                driver.render(&state, |ctx| {
                    for (id, x) in leaves.into_iter().zip([0, 10, 20]) {
                        ctx.component(id, FocusLeaf::enabled(), Rect::new(x, 0, 8, 1));
                    }
                });

                let stepped = driver.ratcn.step_focus(&state.focus, step);
                let tabbed = match driver.event(Event::Key(KeyEvent::new(key)), &state) {
                    EventResult::Emit(FocusTestMsg::Focus(next)) => Some(next),
                    EventResult::Consumed | EventResult::Ignored => None,
                    EventResult::Emit(other) => panic!("unexpected traversal message {other:?}"),
                };
                assert_eq!(
                    stepped, tabbed,
                    "wrapping={wrapping} {step:?} from {:?}",
                    state.focus
                );
            }
        }
    }
}

#[test]
fn step_focus_stays_inside_a_wrapping_scope_and_an_open_modal_like_tab() {
    let state = FocusTestState {
        focus: FocusState::intent(["row", "last"]),
    };
    let mut driver = focus_driver(30, 1);
    driver.render(&state, |ctx| {
        ctx.scope(
            "row",
            Rect::new(0, 0, 20, 1),
            ScopeOptions::default().tab_wrap(TabWrap::Wrap),
            |ctx| {
                ctx.component("first", FocusLeaf::enabled(), Rect::new(0, 0, 8, 1));
                ctx.component("last", FocusLeaf::enabled(), Rect::new(10, 0, 8, 1));
            },
        );
        ctx.component("outside", FocusLeaf::enabled(), Rect::new(20, 0, 8, 1));
    });
    assert_eq!(
        driver.ratcn.step_focus(&state.focus, Step::Forward),
        Some(FocusState::intent(["row", "first"])),
        "the scope's TabWrap decides, not the root's"
    );

    let single = FocusTestState {
        focus: FocusState::intent(["row", "only"]),
    };
    driver.render(&single, |ctx| {
        ctx.scope(
            "row",
            Rect::new(0, 0, 20, 1),
            ScopeOptions::default().tab_wrap(TabWrap::Wrap),
            |ctx| ctx.component("only", FocusLeaf::enabled(), Rect::new(0, 0, 8, 1)),
        );
        ctx.component("outside", FocusLeaf::enabled(), Rect::new(20, 0, 8, 1));
    });
    assert_eq!(
        driver.ratcn.step_focus(&single.focus, Step::Forward),
        None,
        "a step that wraps back onto the focused leaf does not move focus"
    );

    let covered = FocusTestState {
        focus: FocusState::intent(["base"]),
    };
    let area = driver.area();
    driver.render(&covered, |ctx| {
        ctx.component("base", FocusLeaf::enabled(), area);
        ctx.component("other", FocusLeaf::enabled(), area);
        ctx.modal("modal", FocusLeaf::enabled(), area);
    });
    for step in [Step::Forward, Step::Backward] {
        assert_eq!(
            driver.ratcn.step_focus(&covered.focus, step),
            None,
            "a modal holds focus: no step reaches the components it covers"
        );
    }
}

/// An app picks its key hints from `resolved_focus`, so whatever path it
/// stored, the answer must be where the next key really goes.
#[test]
fn resolved_focus_names_where_keys_are_routed() {
    for (stored, resolved, holds_focus) in [
        (FocusState::default(), vec!["pane", "a"], true),
        (FocusState::intent(["pane"]), vec!["pane", "a"], true),
        (FocusState::intent(["pane", "b"]), vec!["pane", "b"], true),
        // Parked: it cannot hold focus, yet keys are still offered to it.
        (FocusState::intent(["parked"]), vec!["parked"], false),
    ] {
        let state = FocusTestState { focus: stored };
        let mut driver = focus_driver(30, 1);
        driver.render(&state, |ctx| {
            ctx.component(
                "parked",
                LoggingComponent {
                    name: "parked",
                    log: Rc::default(),
                    focusable: false,
                },
                Rect::new(0, 0, 8, 1),
            );
            ctx.scope("pane", Rect::ZERO, ScopeOptions::default(), |ctx| {
                ctx.component("a", FocusLeaf::enabled(), Rect::new(10, 0, 8, 1));
                ctx.component("b", FocusLeaf::enabled(), Rect::new(20, 0, 8, 1));
            });
        });

        let focus = driver.ratcn.resolved_focus().clone();
        assert_eq!(focus, FocusState::intent(resolved), "{:?}", state.focus);
        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
            EventResult::Emit(FocusTestMsg::Activated(focus.path().to_vec())),
            "{:?}",
            state.focus
        );
        assert_eq!(
            driver.ratcn.focus_path(focus.path()).is_some(),
            holds_focus,
            "{:?}",
            state.focus
        );
    }
}

/// Where nothing holds focus, `resolved_focus` still answers, and `focus_path`
/// is what tells an app that the answer is not a focused control.
#[test]
fn resolved_focus_without_a_focus_target_is_told_apart_by_focus_path() {
    let absent = FocusState::intent(["absent"]);
    let base = FocusState::intent(["base"]);
    for (stored, base_enabled, modal, resolved) in [
        // Nothing focusable at all.
        (FocusState::default(), false, false, FocusState::default()),
        (FocusState::none(), true, false, FocusState::none()),
        (absent.clone(), true, false, absent),
        // Covered by a modal with nothing to take focus over.
        (base.clone(), true, true, base),
        (FocusState::default(), true, true, FocusState::default()),
    ] {
        let state = FocusTestState { focus: stored };
        let mut driver = focus_driver(10, 1);
        assert_eq!(
            driver.ratcn.resolved_focus(),
            &FocusState::default(),
            "nothing has rendered yet"
        );
        let area = driver.area();
        driver.render(&state, |ctx| {
            let leaf = if base_enabled {
                FocusLeaf::enabled()
            } else {
                FocusLeaf::disabled()
            };
            ctx.component("base", leaf, area);
            if modal {
                ctx.modal("modal", FocusLeaf::disabled(), area);
            }
        });

        let focus = driver.ratcn.resolved_focus();
        assert_eq!(focus, &resolved);
        assert_eq!(driver.ratcn.focus_path(focus.path()), None, "{focus:?}");
    }
}

#[test]
fn collapsed_components_are_excluded_and_recover_when_geometry_reappears() {
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("width-zero")]),
    };
    let mut driver = focus_driver(8, 2);
    let render = |driver: &mut Driver<FocusTestState, FocusTestMsg>, recovered| {
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("width-zero"),
                FocusLeaf::enabled(),
                if recovered {
                    Rect::new(0, 0, 1, 1)
                } else {
                    Rect::new(0, 0, 0, 1)
                },
            );
            ctx.component(
                ChildId::Static("height-zero"),
                FocusLeaf::enabled(),
                Rect::new(1, 0, 1, 0),
            );
            ctx.component(
                ChildId::Static("visible"),
                FocusLeaf::enabled(),
                Rect::new(2, 0, 1, 1),
            );
            ctx.scope(
                ChildId::Static("group"),
                Rect::ZERO,
                ScopeOptions::default(),
                |ctx| {
                    ctx.component(
                        ChildId::Static("child"),
                        FocusLeaf::enabled(),
                        Rect::new(4, 0, 1, 1),
                    );
                },
            );
        });
    };

    render(&mut driver, false);
    for id in ["width-zero", "height-zero"] {
        assert!(driver.ratcn.focus_path(&[ChildId::Static(id)]).is_none());
    }
    assert_eq!(
        driver.ratcn.focus_path(&[ChildId::Static("group")]),
        Some(FocusState::intent([
            ChildId::Static("group"),
            ChildId::Static("child")
        ]))
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Ignored,
        "a parked collapsed target must not activate"
    );
    assert_eq!(
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 0, 0), &state),
        EventResult::Ignored,
        "collapsed geometry must not be a mouse target"
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([ChildId::Static(
            "visible"
        )])))
    );

    render(&mut driver, true);
    assert_eq!(
        driver.ratcn.focus_path(&[ChildId::Static("width-zero")]),
        Some(FocusState::intent([ChildId::Static("width-zero")]))
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(FocusTestMsg::Activated(vec![ChildId::Static("width-zero")]))
    );
    state.focus = FocusState::intent([ChildId::Static("visible")]);
    assert_eq!(
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 0, 0), &state),
        EventResult::Emit(FocusTestMsg::Focus(FocusState::intent([ChildId::Static(
            "width-zero"
        )])))
    );
}

#[test]
fn zero_area_focusable_scope_groups_descendants_but_cannot_hold_focus_itself() {
    let state = FocusTestState::default();
    let mut driver = focus_driver(8, 2);

    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.scope(
            ChildId::Static("empty"),
            Rect::ZERO,
            ScopeOptions::default().focusable(true),
            |_| {},
        );
        ctx.component(ChildId::Static("visible"), FocusLeaf::enabled(), area);
    });

    assert!(
        driver
            .ratcn
            .focus_path(&[ChildId::Static("empty")])
            .is_none()
    );
    assert_eq!(
        driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
        EventResult::Emit(FocusTestMsg::Activated(vec![ChildId::Static("visible")]))
    );
}

#[test]
fn focus_path_rejects_inactive_layers_and_descends_in_active_modal() {
    let state = FocusTestState::default();
    let mut driver = Driver::<FocusTestState, FocusTestMsg>::new(8, 2);
    let area = driver.area();
    driver.render(&state, |ctx| {
        ctx.component(ChildId::Static("base"), FocusLeaf::enabled(), area);
        ctx.modal(ChildId::Static("lower"), HoverFocusComposite, area);
        ctx.modal(ChildId::Static("top"), HoverFocusComposite, area);
    });

    for inactive in [ChildId::Static("base"), ChildId::Static("lower")] {
        assert!(driver.ratcn.focus_path(&[inactive]).is_none());
    }
    assert_eq!(
        driver.ratcn.focus_path(&[ChildId::Static("top")]),
        Some(FocusState::intent([
            ChildId::Static("top"),
            ChildId::Static("leaf")
        ]))
    );
}

/// A scope that hears key releases its focused child lets pass.
struct ReleaseScope;

impl Component<FocusTestState, FocusTestMsg> for ReleaseScope {
    fn scope_options(&self, _: &FocusTestState) -> ScopeOptions {
        ScopeOptions::default().key_releases(true)
    }

    fn declare(&mut self, ctx: &mut DeclareCtx<'_, FocusTestState, FocusTestMsg>) {
        let area = ctx.area();
        ctx.component(ChildId::Static("leaf"), FocusLeaf::enabled(), area);
    }

    fn handle_event(
        &mut self,
        event: &Event,
        _state: &FocusTestState,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<FocusTestMsg> {
        match event {
            Event::KeyRelease(_)
            | Event::Key(KeyEvent {
                code: KeyCode::Right,
                ..
            }) => EventResult::Emit(FocusTestMsg::Parent(ctx.path().to_vec())),
            _ => EventResult::Ignored,
        }
    }
}

/// Two release-hearing scopes, `other` above `scope`, each around a leaf.
fn render_release_scopes(
    driver: &mut Driver<FocusTestState, FocusTestMsg>,
    state: &FocusTestState,
) {
    driver.render(state, |ctx| {
        ctx.component("other", ReleaseScope, Rect::new(0, 0, 10, 1));
        ctx.component("scope", ReleaseScope, Rect::new(0, 1, 10, 1));
    });
}

fn heard_by_scope() -> EventResult<FocusTestMsg> {
    EventResult::Emit(FocusTestMsg::Parent(vec![ChildId::Static("scope")]))
}

#[test]
fn a_release_goes_where_its_press_went_and_bubbles_like_one() {
    // A component tracking a held key has to hear the release of the press it
    // heard, or the key never lets go.
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("scope"), ChildId::Static("leaf")]),
    };
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);

    let _ = driver.event(press(KeyCode::Enter), &state);
    assert_eq!(
        driver.event(release(KeyCode::Enter), &state),
        heard_by_scope(),
        "the focused leaf ignores the release, so its scope hears it"
    );
    assert_eq!(
        driver.event(release(KeyCode::Enter), &state),
        EventResult::Ignored,
        "a release is delivered once; the press is forgotten"
    );

    // Shift can change while a letter is held.
    let _ = driver.event(press(KeyCode::Char('A')), &state);
    assert_eq!(
        driver.event(release(KeyCode::Char('a')), &state),
        heard_by_scope()
    );
}

#[test]
fn a_release_follows_its_press_after_focus_moves() {
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("scope"), ChildId::Static("leaf")]),
    };
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);
    let _ = driver.event(press(KeyCode::Char('w')), &state);

    state.focus = FocusState::intent([ChildId::Static("other"), ChildId::Static("leaf")]);
    render_release_scopes(&mut driver, &state);

    assert_eq!(
        driver.event(release(KeyCode::Char('w')), &state),
        heard_by_scope()
    );
}

#[test]
fn repeats_of_a_held_key_keep_its_release_where_the_first_press_went() {
    // A held key repeats as presses. Focus moving under a held key must not
    // move its release, or the component that heard the press never hears it.
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("scope"), ChildId::Static("leaf")]),
    };
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);
    assert_eq!(
        driver.event(press(KeyCode::Right), &state),
        heard_by_scope()
    );

    state.focus = FocusState::intent([ChildId::Static("other"), ChildId::Static("leaf")]);
    render_release_scopes(&mut driver, &state);
    let repeat = Event::KeyRepeat(KeyEvent::new(KeyCode::Right));
    assert_eq!(driver.event(repeat, &state), heard_by_scope());

    assert_eq!(
        driver.event(release(KeyCode::Right), &state),
        heard_by_scope()
    );
}

#[test]
fn a_press_after_its_held_target_is_gone_is_held_where_it_went() {
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("scope"), ChildId::Static("leaf")]),
    };
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);
    let _ = driver.event(press(KeyCode::Char('w')), &state);

    state.focus = FocusState::intent([ChildId::Static("other"), ChildId::Static("leaf")]);
    driver.render(&state, |ctx| {
        ctx.component("other", ReleaseScope, Rect::new(0, 0, 10, 1));
    });
    let _ = driver.event(press(KeyCode::Char('w')), &state);

    assert_eq!(
        driver.event(release(KeyCode::Char('w')), &state),
        EventResult::Emit(FocusTestMsg::Parent(vec![ChildId::Static("other")]))
    );
}

#[test]
fn a_release_reaches_its_press_under_a_modal_opened_while_held() {
    // A modal confines keys pressed inside it, but a key pressed before it
    // opened finishes where it started, as a captured pointer does.
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("scope"), ChildId::Static("leaf")]),
    };
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);
    let _ = driver.event(press(KeyCode::Char('w')), &state);

    state.focus = FocusState::intent([ChildId::Static("dialog")]);
    driver.render(&state, |ctx| {
        ctx.component("other", ReleaseScope, Rect::new(0, 0, 10, 1));
        ctx.component("scope", ReleaseScope, Rect::new(0, 1, 10, 1));
        ctx.modal("dialog", FocusLeaf::enabled(), Rect::new(0, 0, 10, 2));
    });

    assert_eq!(
        driver.event(release(KeyCode::Char('w')), &state),
        heard_by_scope()
    );
}

#[test]
fn a_release_whose_press_target_is_gone_reaches_nothing() {
    let mut state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("scope"), ChildId::Static("leaf")]),
    };
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);
    let _ = driver.event(press(KeyCode::Char('w')), &state);

    state.focus = FocusState::intent([ChildId::Static("other"), ChildId::Static("leaf")]);
    driver.render(&state, |ctx| {
        ctx.component("other", ReleaseScope, Rect::new(0, 0, 10, 1));
    });
    // Reusing the same identity later must not revive the discarded press.
    render_release_scopes(&mut driver, &state);

    assert_eq!(
        driver.event(release(KeyCode::Char('w')), &state),
        EventResult::Ignored,
        "the focused scope never heard the press, so it does not hear the release"
    );
}

#[test]
fn held_input_is_opt_in_bounded_and_not_logged() {
    let state = FocusTestState::default();
    let mut driver = focus_driver(10, 2);
    driver.render(&state, |ctx| {
        ctx.component("ordinary", FocusLeaf::enabled(), Rect::new(0, 0, 10, 1));
    });
    for c in '一'..='俿' {
        let _ = driver.event(press(KeyCode::Char(c)), &state);
    }
    assert!(driver.ratcn.held_keys.is_empty());
    render_release_scopes(&mut driver, &state);
    for c in '一'..='俿' {
        let _ = driver.event(press(KeyCode::Char(c)), &state);
    }
    assert_eq!(driver.ratcn.held_keys.len(), MAX_HELD_KEYS);
    assert!(!format!("{:?}", driver.ratcn).contains('俿'));
    driver.ratcn.clear_held_keys();
    assert_eq!(
        driver.event(release(KeyCode::Char('俿')), &state),
        EventResult::Ignored
    );
}

#[test]
fn a_fresh_press_recovers_from_a_lost_release_without_sending_repeats_to_new_focus() {
    let mut state = FocusTestState::default();
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);
    let _ = driver.event(press(KeyCode::Right), &state);
    state.focus = FocusState::intent(["scope", "leaf"]);
    assert_eq!(
        driver.event(press(KeyCode::Right), &state),
        heard_by_scope()
    );
    assert_eq!(
        driver.event(release(KeyCode::Right), &state),
        heard_by_scope()
    );
}

#[test]
fn opening_a_bound_modal_does_not_swallow_releases_between_frames() {
    let mut state = ModalTestState::default();
    let mut driver = Driver::with(
        Ratcn::new()
            .focus(|s: &ModalTestState| &s.focus, ModalTestMsg::Focus)
            .modals(|s| &s.modals),
        10,
        2,
    );
    let draw = |ctx: &mut DeclareCtx<'_, ModalTestState, ModalTestMsg>| {
        let canvas = |name| {
            crate::Canvas::new(|_: &ModalTestState, _| {})
                .on_key_release(move |_| Some(ModalTestMsg::Routed(name)))
        };
        ctx.component("base", canvas("base"), ctx.area());
        if ctx.state().modals.is_open("dialog") {
            ctx.modal("dialog", canvas("dialog"), ctx.area());
        }
    };
    driver.render(&state, draw);
    for code in [KeyCode::Up, KeyCode::Down] {
        let _ = driver.event(press(code), &state);
    }
    state.modals.open("dialog", &mut state.focus).expect("open");
    let up = EventResult::Emit(ModalTestMsg::Routed("base"));
    assert_eq!(driver.event(release(KeyCode::Up), &state), up);
    driver.render(&state, draw);
    assert_eq!(
        driver.event(Event::KeyRepeat(KeyEvent::new(KeyCode::Down)), &state),
        EventResult::Consumed
    );
    assert_eq!(driver.event(release(KeyCode::Down), &state), up);
    let _ = driver.event(press(KeyCode::Up), &state);
    let _ = state.modals.close(&mut state.focus);
    assert_eq!(
        driver.event(release(KeyCode::Up), &state),
        EventResult::Consumed
    );
}

#[cfg(feature = "termina")]
#[test]
fn kitty_shift_changes_preserve_tab_pairing_and_offer_unmatched_symbols_locally() {
    let mut state = FocusTestState {
        focus: FocusState::intent(["scope", "leaf"]),
    };
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);
    let parse = |bytes: &str| {
        let mut parser = termina::Parser::default();
        parser.parse(bytes.as_bytes(), false);
        Event::try_from(parser.pop().expect("kitty key")).expect("supported key")
    };
    let _ = driver.event(parse("\x1b[49:33;2u"), &state);
    assert_eq!(
        driver.event(parse("\x1b[49;1:3u"), &state),
        heard_by_scope()
    );
    let _ = driver.event(parse("\x1b[9;2u"), &state);
    state.focus = FocusState::intent(["other", "leaf"]);
    assert_eq!(driver.event(parse("\x1b[9;1:3u"), &state), heard_by_scope());
}

#[test]
fn a_release_with_no_press_reaches_nothing() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("scope"), ChildId::Static("leaf")]),
    };
    let mut driver = focus_driver(10, 2);
    render_release_scopes(&mut driver, &state);

    assert_eq!(
        driver.event(release(KeyCode::Char('w')), &state),
        EventResult::Ignored
    );
}

#[test]
fn a_release_never_traverses_or_jumps_and_unhandled_it_is_ignored() {
    let state = FocusTestState {
        focus: FocusState::intent([ChildId::Static("first")]),
    };
    let mut driver = Driver::with(
        Ratcn::new()
            .focus(|state: &FocusTestState| &state.focus, FocusTestMsg::Focus)
            .tab_wrap(TabWrap::Wrap)
            .focus_key('x', ["second"]),
        10,
        2,
    );
    driver.render(&state, |ctx| {
        ctx.component("first", FocusLeaf::enabled(), Rect::new(0, 0, 10, 1));
        ctx.component("second", FocusLeaf::enabled(), Rect::new(0, 1, 10, 1));
    });

    // Each key moves focus when pressed, so a release that moved it too would
    // move focus twice per keystroke.
    for code in [KeyCode::Tab, KeyCode::BackTab, KeyCode::Char('x')] {
        assert!(
            matches!(
                driver.event(Event::Key(KeyEvent::new(code)), &state),
                EventResult::Emit(FocusTestMsg::Focus(_))
            ),
            "pressing {code:?} moves focus"
        );
        assert_eq!(
            driver.event(release(code), &state),
            EventResult::Ignored,
            "releasing {code:?} does not"
        );
    }
    // The leaf acts on a pressed Enter, and ignores the release.
    assert!(matches!(
        driver.event(press(KeyCode::Enter), &state),
        EventResult::Emit(FocusTestMsg::Activated(_))
    ));
    assert_eq!(
        driver.event(release(KeyCode::Enter), &state),
        EventResult::Ignored
    );
}
