//! The contract [`DeclareCtx::viewport`] holds to, independent of any
//! component that opens one.

use std::cell::Cell;

use ratatui::{
    style::Style,
    widgets::{Paragraph, Widget},
};

use super::*;

#[test]
fn viewport_clipping_never_leaves_a_wide_glyph_over_host_cells() {
    use ratatui::{buffer::CellWidth, text::Line};

    for offset in [0, 2] {
        let mut driver = Driver::<(), ()>::new(4, 1);
        driver.render(&(), |ctx| {
            ctx.paint_widget(Line::from("HHHH"), Rect::new(0, 0, 4, 1));
            ctx.viewport(Rect::new(1, 0, 1, 1), 4, offset, |ctx| {
                ctx.paint_widget(Line::from("界"), Rect::new(1, offset, 2, 1));
            });
        });
        assert_eq!(
            driver.cell(1, 0).symbol(),
            " ",
            "the clipped glyph must be blanked"
        );
        assert!(driver.cell(1, 0).cell_width() <= 1);
        assert_eq!(driver.cell(0, 0).symbol(), "H");
        assert_eq!(driver.cell(2, 0).symbol(), "H");
    }
}

#[test]
fn viewport_left_clip_copies_only_the_blank_tail_of_a_wide_glyph() {
    use ratatui::text::Line;

    let mut driver = Driver::<(), ()>::new(4, 1);
    driver.render(&(), |ctx| {
        ctx.paint_widget(Line::from("HHHH"), Rect::new(0, 0, 4, 1));
        ctx.viewport(Rect::new(1, 0, 2, 1), 1, 0, |ctx| {
            ctx.paint_widget(Line::from("界"), Rect::new(0, 0, 2, 1));
        });
    });
    assert_eq!(driver.cell(0, 0).symbol(), "H");
    assert_eq!(driver.cell(1, 0).symbol(), " ");
    assert_eq!(driver.cell(2, 0).symbol(), "H");
}

#[test]
fn viewport_style_overlay_preserves_an_intact_wide_glyph() {
    use ratatui::{
        style::{Color, Style},
        text::Line,
    };

    let mut driver = Driver::<(), ()>::new(4, 1);
    driver.render(&(), |ctx| {
        ctx.viewport(Rect::new(1, 0, 2, 1), 1, 0, |ctx| {
            ctx.paint_widget(Line::from("界"), Rect::new(1, 0, 2, 1));
            ctx.paint(|ctx| {
                ctx.with_buffer(Rect::new(1, 0, 1, 1), |area, buffer| {
                    buffer.set_style(area, Style::default().fg(Color::Red));
                });
            });
        });
    });
    assert_eq!(driver.cell(1, 0).symbol(), "界");
    assert_eq!(driver.cell(1, 0).fg, Color::Red);
}
use crate::test_support::{key, key_with};

#[derive(Default)]
struct State;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Msg {
    Pressed,
    Dragged(CellOffset),
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or_default()
}

#[test]
fn viewport_cell_limit_accepts_the_boundary_and_rejects_one_row_more() {
    let mut boundary = Driver::<State, Msg>::new(1, 1);
    boundary.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 512, 1), 512, 0, |_| {});
    });

    let mut over = Driver::<State, Msg>::new(1, 1);
    let result = catch_unwind(AssertUnwindSafe(|| {
        over.render(&State, |ctx| {
            ctx.viewport(Rect::new(0, 0, 512, 1), 513, 0, |_| {});
        });
    }));
    let panic = result.expect_err("a viewport above the cell limit must panic");
    assert!(
        panic_message(panic.as_ref()).contains("maximum is 262144"),
        "{}",
        panic_message(panic.as_ref())
    );
}

/// `content_height` is app-computed over data that changes, so an
/// allocation one row too tall paints the rows that fit and the frame
/// carries on.
#[test]
fn paint_outside_the_logical_content_is_clipped() {
    let mut driver = Driver::<State, Msg>::new(4, 2);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 2, 1), 2, 0, |ctx| {
            ctx.paint_widget(Paragraph::new("wide"), Rect::new(0, 0, 4, 1));
        });
    });

    assert_eq!(driver.row(0), "wi  ");
}

/// Content shorter than the rectangle showing it leaves the rows past its
/// end to whatever is painted beneath.
#[test]
fn paint_below_the_logical_content_is_clipped() {
    let mut driver = Driver::<State, Msg>::new(4, 3);
    driver.render(&State, |ctx| {
        ctx.paint_widget(Paragraph::new("keep"), Rect::new(0, 2, 4, 1));
        ctx.viewport(Rect::new(0, 0, 4, 3), 2, 0, |ctx| {
            ctx.paint_widget(Paragraph::new("over"), Rect::new(0, 2, 4, 1));
        });
    });

    assert_eq!(driver.row(2), "keep");
}

/// A paint inside a viewport starts from what is already on the surface
/// beneath it, so the cells its widget leaves alone keep what was there.
#[test]
fn paint_inside_a_viewport_keeps_the_cells_its_widget_leaves_alone() {
    let mut driver = Driver::<State, Msg>::new(4, 1);
    driver.render(&State, |ctx| {
        ctx.paint_widget(Paragraph::new("keep"), Rect::new(0, 0, 4, 1));
        ctx.viewport(Rect::new(0, 0, 4, 1), 1, 0, |ctx| {
            ctx.paint_widget(Paragraph::new("X"), Rect::new(0, 0, 4, 1));
        });
    });

    assert_eq!(driver.row(0), "Xeep");
}

#[derive(Debug, Clone, Copy)]
enum CaughtViewportFailure {
    Widget,
    WithBuffer,
}

struct Leaf;

impl Component<State, Msg> for Leaf {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, State, Msg>) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_, State>) {
        ctx.widget(Paragraph::new("stable"), ctx.area());
    }

    fn handle_event(
        &mut self,
        event: &Event,
        _state: &State,
        _ctx: &mut EventCtx<'_>,
    ) -> EventResult<Msg> {
        match event {
            Event::Mouse(mouse) if mouse.kind == MouseKind::Click(MouseButton::Left) => {
                EventResult::Emit(Msg::Pressed)
            }
            _ => EventResult::Ignored,
        }
    }

    fn scope_options(&self, _state: &State) -> ScopeOptions {
        ScopeOptions::default().focusable(true)
    }
}

/// Every paint inside a viewport lays out in one buffer the pass reuses, so
/// what a paint reads where it has written nothing is blank. The seeding copy
/// cannot answer for the logical rows the viewport does not show: they never
/// reach the frame, so only blanking the buffer keeps one paint's leftovers
/// out of the next one's layout.
#[test]
fn a_paint_inside_a_viewport_reads_blanks_where_it_has_not_written() {
    let seen = Rc::new(RefCell::new(String::new()));
    let read = Rc::clone(&seen);
    let mut driver = Driver::<State, Msg>::new(4, 1);
    driver.render(&State, move |ctx| {
        let read = Rc::clone(&read);
        ctx.viewport(Rect::new(0, 0, 4, 1), 4, 0, move |ctx| {
            let row = Rect::new(0, 3, 4, 1);
            ctx.paint(move |ctx| {
                ctx.with_buffer(row, |_, buffer| {
                    buffer[(0, 3)].set_symbol("X");
                });
            });
            ctx.paint(move |ctx| {
                ctx.with_buffer(row, |_, buffer| {
                    read.borrow_mut().push_str(buffer[(0, 3)].symbol());
                });
            });
        });
    });

    assert_eq!(*seen.borrow(), " ");
}

struct PanicWidget;

impl Widget for PanicWidget {
    fn render(self, _area: Rect, buf: &mut Buffer) {
        buf[(0, 0)].set_symbol("X");
        panic!("widget paint failed");
    }
}

/// A paint panic a component catches is the component's own business: the
/// pass finishes and commits. What the panicking paint wrote still never
/// reaches the frame, because a paint inside a viewport lays out in a
/// scratch buffer that is copied back only once it returns.
#[test]
fn a_caught_viewport_paint_panic_writes_nothing_and_commits() {
    for failure in [
        CaughtViewportFailure::Widget,
        CaughtViewportFailure::WithBuffer,
    ] {
        let mut driver = Driver::<State, Msg>::new(10, 3);
        driver.render(&State, |ctx| {
            ctx.component("stable", Leaf, Rect::new(0, 0, 6, 1));
        });

        driver
            .terminal
            .draw(|frame| {
                // The backend clears between draws, so the frame this pass
                // must leave alone is painted back first.
                frame.render_widget(Paragraph::new("stable"), Rect::new(0, 0, 6, 1));
                let area = frame.area();
                driver
                    .ratcn
                    .render(frame, area, &State, &Theme::default_dark(), move |ctx| {
                        ctx.viewport(Rect::new(0, 0, 2, 1), 2, 0, move |ctx| {
                            ctx.paint(move |ctx| {
                                let caught = catch_unwind(AssertUnwindSafe(|| {
                                    let area = Rect::new(0, 0, 2, 1);
                                    match failure {
                                        CaughtViewportFailure::Widget => {
                                            ctx.widget(PanicWidget, area);
                                        }
                                        CaughtViewportFailure::WithBuffer => {
                                            ctx.with_buffer(area, |_, buffer| {
                                                buffer[(0, 0)].set_symbol("X");
                                                panic!("component paint failed");
                                            });
                                        }
                                    }
                                }));
                                assert!(caught.is_err());
                            });
                        });
                    });
            })
            .expect("draw");

        assert_eq!(
            driver.row(0),
            "stable    ",
            "{failure:?} let an unrecorded viewport write reach the frame"
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 1, 0), &State),
            EventResult::Ignored,
            "{failure:?} did not commit the pass that caught the panic"
        );
    }
}

/// Layer paint holds the same guarantee: it is clipped to the render area
/// through the same scratch buffer, so a write the panic left behind lands
/// nowhere.
#[test]
fn a_caught_layer_paint_panic_composites_nothing_and_commits() {
    let mut driver = Driver::<State, Msg>::new(10, 3);
    driver.render(&State, |ctx| {
        ctx.component("stable", Leaf, Rect::new(0, 0, 6, 1));
    });

    driver
        .terminal
        .draw(|frame| {
            frame.render_widget(Paragraph::new("stable"), Rect::new(0, 0, 6, 1));
            driver
                .ratcn
                .render(frame, frame.area(), &State, &Theme::default_dark(), |ctx| {
                    ctx.popup(
                        "popup",
                        Rect::new(0, 0, 4, 1),
                        PopupOptions::default(),
                        |ctx| {
                            ctx.paint(|ctx| {
                                let caught = catch_unwind(AssertUnwindSafe(|| {
                                    ctx.widget(PanicWidget, Rect::new(0, 0, 4, 1));
                                }));
                                assert!(caught.is_err());
                            });
                        },
                    );
                });
        })
        .expect("draw");

    assert_eq!(
        driver.row(0),
        "stable    ",
        "an unrecorded layer write reached the frame"
    );
    assert_eq!(
        driver.event(mouse(MouseKind::Click(MouseButton::Left), 1, 0), &State),
        EventResult::Consumed,
        "the popup layer did not commit the pass that caught the panic"
    );
}

struct DragProbe;

impl Component<State, Msg> for DragProbe {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, State, Msg>) {}

    fn handle_event(
        &mut self,
        event: &Event,
        _state: &State,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<Msg> {
        let Event::Mouse(mouse) = event else {
            return EventResult::Ignored;
        };
        match ctx.drag(mouse, DragOptions::default()) {
            DragPhase::Down | DragPhase::Ended { .. } => EventResult::Consumed,
            DragPhase::Moved { offset, .. } => EventResult::Emit(Msg::Dragged(offset)),
            DragPhase::Ignored => EventResult::Ignored,
        }
    }
}

fn render_drag_viewport(driver: &mut Driver<State, Msg>, offset: u16) {
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 7, 3), 8, offset, |ctx| {
            ctx.component("drag", DragProbe, Rect::new(0, 1, 7, 1));
        });
    });
}

#[test]
fn a_captured_drag_keeps_routing_after_leaving_the_viewport() {
    let mut driver = Driver::<State, Msg>::new(8, 5);
    render_drag_viewport(&mut driver, 0);

    assert_eq!(
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 1), &State),
        EventResult::Consumed
    );
    assert_eq!(
        driver.event(mouse(MouseKind::Moved, 1, 4), &State),
        EventResult::Emit(Msg::Dragged(CellOffset::new(0, 3))),
        "capture, not viewport hit-testing, owns the drag"
    );
    assert_eq!(
        driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 4), &State),
        EventResult::Consumed
    );
}

/// The drag anchor is screen-absolute, so scrolling under a held pointer
/// leaves the travel it measures alone.
#[test]
fn scrolling_during_a_captured_drag_leaves_its_offset_measuring_travel() {
    let mut driver = Driver::<State, Msg>::new(8, 5);
    render_drag_viewport(&mut driver, 0);
    assert_eq!(
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 1, 1), &State),
        EventResult::Consumed
    );

    render_drag_viewport(&mut driver, 2);
    assert_eq!(
        driver.event(mouse(MouseKind::Moved, 1, 2), &State),
        EventResult::Emit(Msg::Dragged(CellOffset::new(0, 1)))
    );
}

#[test]
fn a_captured_drag_reports_travel_at_the_coordinate_limit() {
    let mut driver = Driver::<State, Msg>::new(2, 3);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 1, 3), u16::MAX, u16::MAX, |ctx| {
            ctx.component("drag", DragProbe, Rect::new(0, u16::MAX - 3, 1, 1));
        });
    });

    assert_eq!(
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 0, 0), &State),
        EventResult::Consumed
    );
    assert_eq!(
        driver.event(mouse(MouseKind::Moved, 0, 4), &State),
        EventResult::Emit(Msg::Dragged(CellOffset::new(0, 4)))
    );
}

/// A viewport's clip travels with its content's paint: rows declared
/// below the ones on screen land nowhere, leaving what is painted beneath
/// the scroll area alone.
#[test]
fn content_below_the_visible_rows_leaves_the_frame_beneath_it_alone() {
    let mut driver = Driver::<State, Msg>::new(4, 4);
    driver.render(&State, |ctx| {
        ctx.paint_widget(Paragraph::new("keep"), Rect::new(0, 2, 4, 1));
        ctx.viewport(Rect::new(0, 0, 4, 2), 4, 0, |ctx| {
            ctx.paint_widget(Paragraph::new("in"), Rect::new(0, 0, 2, 1));
            ctx.paint_widget(Paragraph::new("out"), Rect::new(0, 2, 3, 1));
        });
    });

    assert_eq!(driver.row(0), "in  ");
    assert_eq!(
        driver.row(2),
        "keep",
        "content past the viewport rows bled out"
    );
}

/// A raw write inside a viewport pays for the area it names, not for the
/// whole logical content: the buffer it is handed covers exactly that area,
/// so the non-panicking accessors find nothing outside it.
#[test]
fn with_buffer_inside_a_viewport_covers_only_the_area_it_names() {
    let mut driver = Driver::<State, Msg>::new(4, 2);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 4, 2), 1000, 4, |ctx| {
            ctx.paint(|ctx| {
                ctx.with_buffer(Rect::new(0, 4, 4, 1), |area, buffer| {
                    assert_eq!(buffer.area, area, "one row, not a thousand");
                    buffer.set_string(0, 4, "ok", Style::default());
                    if let Some(cell) = buffer.cell_mut((0, 5)) {
                        cell.set_symbol("X");
                    }
                });
            });
        });
    });

    assert_eq!(driver.row(0), "ok  ");
    assert_eq!(driver.row(1), "    ", "a write outside the named area");
}

/// The buffer inside a viewport is not a sandbox: a string that starts
/// left of the area it names can panic, as on any ratatui `Buffer`. The docs
/// once promised such a write would land nowhere (#62); this pins what
/// they now say, so a caller knows to clip a write that may start outside.
#[test]
#[should_panic(expected = "index outside of buffer")]
fn with_buffer_inside_a_viewport_panics_on_a_string_starting_left_of_the_area() {
    let mut driver = Driver::<State, Msg>::new(6, 3);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 6, 3), 3, 0, |ctx| {
            ctx.paint(|ctx| {
                ctx.with_buffer(Rect::new(1, 0, 2, 1), |_, buffer| {
                    buffer.set_string(0, 0, "XYZ", Style::default());
                });
            });
        });
    });
}

/// A layer opened inside a viewport escaped that clip, and paints where
/// the offset puts it however far past the viewport's own rows that is.
#[test]
fn a_popup_declared_inside_a_viewport_paints_past_the_viewport_rows() {
    let mut driver = Driver::<State, Msg>::new(4, 4);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 4, 2), 4, 0, |ctx| {
            ctx.popup(
                "pop",
                Rect::new(0, 3, 3, 1),
                PopupOptions::default(),
                |ctx| {
                    ctx.paint_widget(Paragraph::new("pop"), Rect::new(0, 3, 3, 1));
                },
            );
        });
    });

    assert_eq!(driver.row(3), "pop ");
}

/// Paint inside a viewport keeps the frame's order: a later declaration
/// covers an earlier one, and every layer covers both.
#[test]
fn paint_inside_a_viewport_keeps_declaration_order_under_its_layers() {
    let mut driver = Driver::<State, Msg>::new(4, 2);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 4, 2), 2, 0, |ctx| {
            ctx.paint_widget(Paragraph::new("aaaa"), Rect::new(0, 0, 4, 1));
            ctx.paint_widget(Paragraph::new("bb"), Rect::new(0, 0, 2, 1));
            ctx.popup(
                "pop",
                Rect::new(0, 1, 2, 1),
                PopupOptions::default(),
                |ctx| {
                    ctx.paint_widget(Paragraph::new("PP"), Rect::new(0, 1, 2, 1));
                },
            );
            ctx.paint_widget(Paragraph::new("cccc"), Rect::new(0, 1, 4, 1));
        });
    });

    assert_eq!(
        driver.row(0),
        "bbaa",
        "a later declaration paints over an earlier"
    );
    assert_eq!(
        driver.row(1),
        "PPcc",
        "a layer paints over the content around it"
    );
}

/// A modal escapes the viewport it was declared in: the scroll is undone once
/// over its area, and a row carried above the viewport's top edge is held
/// there.
/// A modal opened from content scrolled out of sight is on screen, exclusive
/// and visible together.
#[test]
fn a_modal_declared_from_a_scrolled_off_row_opens_on_the_screen() {
    let mut driver = Driver::<State, Msg>::new(6, 3);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 6, 3), 20, 17, |ctx| {
            ctx.modal_scope(
                "dialog",
                Rect::new(0, 1, 6, 1),
                ScopeOptions::default(),
                |ctx| {
                    let area = ctx.area();
                    ctx.paint_widget(Paragraph::new("MODAL"), area);
                },
            );
        });
    });

    assert_eq!(driver.row(0), "MODAL ");
}

/// A modal translates by the offset like every layer: a row the scroll
/// carries above the viewport's top edge lands above it, not held against it.
#[test]
fn a_modal_above_its_viewport_top_sits_where_the_offset_puts_it() {
    let mut driver = Driver::<State, Msg>::new(6, 5);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 2, 6, 3), 20, 2, |ctx| {
            ctx.modal_scope(
                "dialog",
                Rect::new(0, 3, 6, 1),
                ScopeOptions::default(),
                |ctx| {
                    let area = ctx.area();
                    ctx.paint_widget(Paragraph::new("MODAL"), area);
                },
            );
        });
    });

    assert_eq!(driver.row(1), "MODAL ", "translated by the offset");
    assert_eq!(driver.row(2), "      ", "not held against the top edge");
}

/// A modal leaves its viewport only while it is being declared. The offset is
/// put back when the modal's declaration ends, so what the same declaration
/// says afterwards is projected by that viewport as before.
#[test]
fn content_declared_after_a_modal_is_still_projected_by_its_viewport() {
    let mut driver = Driver::<State, Msg>::new(4, 3);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 4, 2), 4, 2, |ctx| {
            ctx.modal_scope(
                "dialog",
                Rect::new(0, 3, 4, 1),
                ScopeOptions::default(),
                |_| {},
            );
            ctx.paint_widget(Paragraph::new("AFTE"), Rect::new(0, 2, 4, 1));
        });
    });

    assert_eq!(driver.row(0), "AFTE", "the viewport came back scrolled");
    assert_eq!(
        driver.row(2),
        "    ",
        "the paint landed in screen coordinates"
    );
}

/// The one-viewport rule counts the viewports on one layer. A modal left the
/// enclosing viewport behind, so it may open one of its own — a scroll area
/// inside a dialog inside a scroll area.
#[test]
fn a_viewport_inside_a_modal_inside_a_viewport_declares_and_paints() {
    let mut driver = Driver::<State, Msg>::new(6, 4);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 6, 2), 10, 4, |ctx| {
            ctx.modal_scope(
                "dialog",
                Rect::new(0, 0, 6, 4),
                ScopeOptions::default(),
                |ctx| {
                    ctx.viewport(Rect::new(0, 1, 6, 2), 4, 2, |ctx| {
                        ctx.paint_widget(
                            Paragraph::new("top\nhid\nAAA\nBBB"),
                            Rect::new(0, 1, 3, 4),
                        );
                    });
                },
            );
        });
    });

    assert_eq!(driver.row(1), "AAA   ");
    assert_eq!(driver.row(2), "BBB   ");
}

/// A popup leaves its viewport the way a modal does, so a scroll area inside
/// a popup inside a scroll area is ordinary nesting: it declares, paints
/// through its own clip, and routes the pointer through its own offset.
#[test]
fn a_viewport_inside_a_popup_inside_a_viewport_declares_paints_and_hits() {
    let mut driver = Driver::<State, Msg>::new(6, 4);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 0, 6, 2), 10, 4, |ctx| {
            ctx.popup(
                "panel",
                Rect::new(0, 4, 6, 4),
                PopupOptions::default(),
                |ctx| {
                    ctx.viewport(Rect::new(0, 1, 6, 2), 4, 2, |ctx| {
                        ctx.paint_widget(
                            Paragraph::new("top\nhid\nAAA\nBBB"),
                            Rect::new(0, 1, 3, 4),
                        );
                        ctx.component("leaf", Leaf, Rect::new(0, 4, 6, 1));
                    });
                },
            );
        });
    });

    assert_eq!(driver.row(1), "AAA   ");
    assert_eq!(driver.row(2), "stable");
    assert_eq!(
        driver.event(mouse(MouseKind::Click(MouseButton::Left), 1, 2), &State),
        EventResult::Emit(Msg::Pressed),
        "the inner viewport's offset maps the press onto its logical row"
    );
}

/// Every layer belongs to the screen, whatever its kind. A layer opened
/// inside a scrolled viewport takes its area with the scroll undone and
/// declares in screen coordinates from there, the frame included — so
/// content that paints at the area it was given lands where the layer is.
#[test]
fn every_layer_kind_declares_in_screen_coordinates() {
    for kind in ["modal", "popup", "hint"] {
        let seen = Rc::new(Cell::new((Rect::ZERO, Rect::ZERO)));
        let record = Rc::clone(&seen);
        let mut driver = Driver::<State, Msg>::new(6, 4);
        driver.render(&State, move |ctx| {
            let record = Rc::clone(&record);
            ctx.viewport(Rect::new(0, 0, 6, 4), 10, 3, move |ctx| {
                let layer = Rect::new(0, 5, 5, 1);
                let content = move |ctx: &mut DeclareCtx<'_, State, Msg>| {
                    record.set((ctx.area(), ctx.frame_area()));
                    let area = ctx.area();
                    ctx.paint_widget(Paragraph::new("LAYER"), area);
                };
                match kind {
                    "modal" => ctx.modal_scope("layer", layer, ScopeOptions::default(), content),
                    "popup" => ctx.popup("layer", layer, PopupOptions::default(), content),
                    _ => ctx.hint("layer", layer, ScopeOptions::default(), content),
                }
            });
        });

        assert_eq!(
            seen.get(),
            (Rect::new(0, 2, 5, 1), Rect::new(0, 0, 6, 4)),
            "a {kind} declares in screen coordinates"
        );
        assert_eq!(driver.row(2), "LAYER ", "a {kind} paints at its own area");
    }
}

/// A layer whose anchor is scrolled partly above its viewport sits where the
/// offset puts it, above the viewport's top edge, rather than being pushed
/// down onto content it does not belong to.
#[test]
fn a_layer_above_its_viewport_top_sits_where_the_offset_puts_it() {
    let mut driver = Driver::<State, Msg>::new(6, 5);
    driver.render(&State, |ctx| {
        ctx.viewport(Rect::new(0, 2, 6, 3), 20, 3, |ctx| {
            ctx.popup(
                "pop",
                Rect::new(0, 4, 6, 1),
                PopupOptions::default(),
                |ctx| {
                    let area = ctx.area();
                    ctx.paint_widget(Paragraph::new("POPUP"), area);
                },
            );
        });
    });

    assert_eq!(driver.row(1), "POPUP ", "translated by the offset");
    assert_eq!(driver.row(2), "      ", "not held against the top edge");
}

#[derive(Default)]
struct RevealState {
    focus: FocusState,
    offset: u16,
    /// Whether the row that appears late is declared this frame.
    late: bool,
    /// Whether a modal covers the area this frame.
    modal: bool,
    /// Whether the bottom row is declared unable to take focus.
    inert_bottom: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum RevealMsg {
    Focus(FocusState),
}

type RevealLog = Rc<RefCell<Vec<Rect>>>;

/// A viewport owner that records what it is asked to reveal. A real one
/// scrolls; the engine's half of the contract is the call and the logical
/// target it carries.
struct RevealArea {
    offset: u16,
    log: RevealLog,
}

impl Component<RevealState, RevealMsg> for RevealArea {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, RevealState, RevealMsg>) {
        let area = ctx.area();
        let (late, inert_bottom) = (ctx.state().late, ctx.state().inert_bottom);
        ctx.viewport(area, 6, self.offset, move |ctx| {
            ctx.component("top", RevealLeaf, Rect::new(0, 0, 4, 1));
            if inert_bottom {
                ctx.scope(
                    "bottom",
                    Rect::new(0, 5, 4, 1),
                    ScopeOptions::default(),
                    |_| {},
                );
            } else {
                ctx.component("bottom", RevealLeaf, Rect::new(0, 5, 4, 1));
            }
            if late {
                ctx.component("late", RevealLeaf, Rect::new(0, 3, 4, 1));
            }
        });
    }

    fn reveal_in_viewport(
        &mut self,
        target: Rect,
        _state: &RevealState,
        _ctx: &mut EventCtx<'_>,
    ) -> bool {
        self.log.borrow_mut().push(target);
        false
    }
}

struct RevealLeaf;

impl Component<RevealState, RevealMsg> for RevealLeaf {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, RevealState, RevealMsg>) {}

    fn scope_options(&self, _state: &RevealState) -> ScopeOptions {
        ScopeOptions::default().focusable(true)
    }
}

fn reveal_driver() -> Driver<RevealState, RevealMsg> {
    Driver::with(
        Ratcn::new().focus(|state: &RevealState| &state.focus, RevealMsg::Focus),
        4,
        3,
    )
}

/// The same, with a hotkey bound to a row the viewport clips.
fn reveal_driver_with_focus_key() -> Driver<RevealState, RevealMsg> {
    Driver::with(
        Ratcn::new()
            .focus(|state: &RevealState| &state.focus, RevealMsg::Focus)
            .focus_key(KeyChord::from('l').alt(), ["area", "bottom"]),
        4,
        3,
    )
}

fn render_reveal(
    driver: &mut Driver<RevealState, RevealMsg>,
    state: &RevealState,
    log: &RevealLog,
) {
    let (offset, modal) = (state.offset, state.modal);
    driver.render(state, |ctx| {
        let area = RevealArea {
            offset,
            log: Rc::clone(log),
        };
        ctx.component("area", area, Rect::new(0, 0, 4, 3));
        if modal {
            ctx.modal("dialog", RevealLeaf, Rect::new(0, 0, 4, 1));
        }
    });
}

#[test]
fn explicit_no_focus_cancels_a_pending_reveal_without_scrolling_to_a_late_target() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let mut state = RevealState {
        focus: FocusState::none(),
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    assert!(
        !driver.ratcn.reveal_pending,
        "starting blurred owes no reveal"
    );

    state.focus = FocusState::intent(["area", "late"]);
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);
    assert!(
        driver.ratcn.reveal_pending,
        "an absent explicit target still waits"
    );

    state.focus = FocusState::none();
    render_reveal(&mut driver, &state, &log);
    assert!(
        !driver.ratcn.reveal_pending,
        "explicit none completes the pending reveal"
    );
    state.late = true;
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);
    assert!(!driver.ratcn.reveal_pending);
    assert!(
        log.borrow().is_empty(),
        "the cancelled target must not scroll the viewport"
    );

    state.focus = FocusState::intent(["area", "late"]);
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().as_slice(), [Rect::new(0, 3, 4, 1)]);
    assert!(!driver.ratcn.reveal_pending);
}

/// Focus the runtime moves itself reveals its destination: the app stores the
/// path the focus message carried, and the frame that reads it back asks the
/// viewport for it.
#[test]
fn a_focus_step_reveals_the_clipped_target_it_lands_on() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let mut state = RevealState {
        focus: FocusState::intent(["area", "top"]),
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    assert!(
        log.borrow().is_empty(),
        "focus rests on a row the viewport already shows"
    );

    assert_eq!(
        driver.event(key(KeyCode::Tab), &state),
        EventResult::Emit(RevealMsg::Focus(FocusState::intent(["area", "bottom"])))
    );
    state.focus = FocusState::intent(["area", "bottom"]);
    render_reveal(&mut driver, &state, &log);

    assert_eq!(
        log.borrow().as_slice(),
        [Rect::new(0, 5, 4, 1)],
        "the reveal names the target in the viewport's logical space"
    );
}

/// The same for focus the app moved on its own — a hotkey handled in `update`,
/// a path stored straight into [`FocusState`]. The runtime emitted no focus
/// message, and the reveal owes nothing to one.
#[test]
fn focus_the_app_moves_itself_reveals_its_clipped_target() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let mut state = RevealState::default();
    render_reveal(&mut driver, &state, &log);
    assert!(log.borrow().is_empty());

    state.focus = FocusState::intent(["area", "bottom"]);
    render_reveal(&mut driver, &state, &log);

    assert_eq!(log.borrow().as_slice(), [Rect::new(0, 5, 4, 1)]);
}

/// A frame that changes nothing about focus asks for nothing, so a view the
/// reader has scrolled away from stays where the reader put it.
#[test]
fn focus_that_stayed_put_is_not_revealed_again() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let mut state = RevealState {
        focus: FocusState::intent(["area", "top"]),
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);

    state.focus = FocusState::intent(["area", "bottom"]);
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().len(), 1, "the change was revealed once");

    state.offset = 3;
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);
    assert_eq!(
        log.borrow().len(),
        1,
        "focus stood still, so nothing asked the viewport to move again"
    );
}

/// `scroll_info` answers for what the last good frame painted, and only for
/// the component that opened the viewport: a guess for any other path would
/// have the app align content to a view that is not there.
#[test]
fn scroll_info_reports_the_painted_viewport_of_the_component_that_opened_it() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let state = RevealState {
        offset: 99,
        ..RevealState::default()
    };
    let area = ["area".into()];
    assert_eq!(
        driver.ratcn.scroll_info(&area),
        None,
        "nothing rendered yet"
    );

    render_reveal(&mut driver, &state, &log);
    let painted = Some(ScrollInfo {
        offset: 3,
        max_offset: 3,
    });
    assert_eq!(
        driver.ratcn.scroll_info(&area),
        painted,
        "six rows in a three-row view: the offset painted, not the one asked for"
    );
    assert_eq!(
        driver.ratcn.scroll_info(&["area".into(), "top".into()]),
        None,
        "a descendant is not the viewport's owner"
    );
    assert_eq!(driver.ratcn.scroll_info(&["missing".into()]), None);

    let rejected = catch_unwind(AssertUnwindSafe(|| {
        driver.render(&state, |_| panic!("rejected"));
    }));
    assert!(rejected.is_err());
    assert_eq!(
        driver.ratcn.scroll_info(&area),
        painted,
        "a rejected frame leaves the painted one on screen, and its answer"
    );

    driver.render(&state, |ctx| {
        ctx.viewport(Rect::new(0, 0, 4, 1), 6, 2, |ctx| {
            ctx.component("top", RevealLeaf, Rect::new(0, 0, 4, 1));
        });
    });
    assert_eq!(driver.ratcn.scroll_info(&area), None, "no longer declared");
    assert_eq!(
        driver.ratcn.scroll_info(&[]),
        None,
        "a viewport the root closure opened has no component to name"
    );
}

/// A focus the app is already holding when the first frame declares its target
/// is revealed by that frame: the reveal answers against the tree just
/// declared, not the surface the frame opened with.
#[test]
fn focus_held_before_its_target_was_ever_declared_reveals_in_the_first_frame() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let state = RevealState {
        focus: FocusState::intent(["area", "bottom"]),
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().as_slice(), [Rect::new(0, 5, 4, 1)]);
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().len(), 1, "a settled reveal is not asked again");
}

/// The same when the target appears in the frame that focuses it — a row
/// appended and focused by one update.
#[test]
fn focus_onto_a_target_declared_that_same_frame_reveals_in_that_frame() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let mut state = RevealState {
        focus: FocusState::intent(["area", "top"]),
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);
    assert!(log.borrow().is_empty());

    state.late = true;
    state.focus = FocusState::intent(["area", "late"]);
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().as_slice(), [Rect::new(0, 3, 4, 1)]);
}

/// Focus handed back to a clipped row as a modal closes is revealed by the
/// frame that closes it, although the surface it opened with still held the
/// modal.
#[test]
fn focus_returned_as_a_modal_closes_reveals_in_that_frame() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let mut state = RevealState {
        focus: FocusState::intent(["dialog"]),
        modal: true,
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);
    assert!(log.borrow().is_empty(), "the modal clips nothing");

    state.modal = false;
    state.focus = FocusState::intent(["area", "bottom"]);
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().as_slice(), [Rect::new(0, 5, 4, 1)]);
}

/// A viewport owner that keeps the trait's default reveal: it never scrolls.
struct StillArea;

impl Component<RevealState, RevealMsg> for StillArea {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, RevealState, RevealMsg>) {
        let area = ctx.area();
        ctx.viewport(area, 6, 0, |ctx| {
            ctx.component("top", RevealLeaf, Rect::new(0, 0, 4, 1));
            ctx.component("bottom", RevealLeaf, Rect::new(0, 5, 4, 1));
        });
    }
}

/// The second run of the render closure exists to rebuild the tree at a new
/// offset. An owner that did not move its offset leaves nothing to rebuild,
/// so focus onto content it clips costs the frame one run, not two.
#[test]
fn an_owner_that_does_not_scroll_is_declared_once() {
    let runs = Cell::new(0);
    let mut driver = reveal_driver();
    let mut state = RevealState {
        focus: FocusState::intent(["area", "top"]),
        ..RevealState::default()
    };
    let render = |driver: &mut Driver<RevealState, RevealMsg>, state: &RevealState| {
        runs.set(0);
        driver.render(state, |ctx| {
            runs.set(runs.get() + 1);
            ctx.component("area", StillArea, Rect::new(0, 0, 4, 3));
        });
        runs.get()
    };
    render(&mut driver, &state);

    state.focus = FocusState::intent(["area", "bottom"]);
    assert_eq!(render(&mut driver, &state), 1);
}

/// A stored path whose target cannot take focus is kept, but it is not
/// focus: nothing asks the viewport to show it, and the frame declares once.
#[test]
fn a_stored_path_onto_a_target_that_cannot_take_focus_reveals_nothing() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let state = RevealState {
        focus: FocusState::intent(["area", "bottom"]),
        inert_bottom: true,
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);
    assert!(log.borrow().is_empty());
}

/// A focus path nothing declares whole parks, and a parked path names no
/// geometry: the prefix of it the surface does declare is not what focus is
/// on, so the viewport stays where it is.
#[test]
fn focus_parked_on_a_path_that_resolves_to_nothing_reveals_no_prefix_of_it() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let mut state = RevealState {
        focus: FocusState::intent(["area", "top"]),
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);

    state.focus = FocusState::intent(["area", "bottom", "nowhere"]);
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);

    assert!(
        log.borrow().is_empty(),
        "the parked path scrolled the viewport to the row it names a child of"
    );
}

/// A focus request that lands where focus already is moves nothing, so no
/// frame would notice a change — and it is still a request to see the target,
/// answered by the frame after.
#[test]
fn a_focus_request_onto_the_focus_it_already_holds_asks_again() {
    let log = RevealLog::default();
    let mut driver = reveal_driver_with_focus_key();
    let state = RevealState {
        focus: FocusState::intent(["area", "bottom"]),
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().len(), 1, "the stored focus was revealed once");

    let jump = key_with(
        KeyCode::Char('l'),
        Modifiers {
            alt: true,
            ..Modifiers::NONE
        },
    );
    assert_eq!(
        driver.event(jump, &state),
        EventResult::Consumed,
        "focus did not change, so there is no focus message to send"
    );
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().len(), 2, "the request reached the viewport");
}

/// The reveal waits for a surface that can place the target, however many
/// frames that takes: a row the app focuses before anything declares it is
/// revealed by the first frame that can find it.
#[test]
fn a_target_declared_frames_after_the_app_focused_it_is_revealed_when_it_appears() {
    let log = RevealLog::default();
    let mut driver = reveal_driver();
    let mut state = RevealState {
        focus: FocusState::intent(["area", "top"]),
        ..RevealState::default()
    };
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);

    state.focus = FocusState::intent(["area", "late"]);
    render_reveal(&mut driver, &state, &log);
    render_reveal(&mut driver, &state, &log);
    assert!(
        log.borrow().is_empty(),
        "nothing declares the row, so nothing can place it"
    );

    state.late = true;
    render_reveal(&mut driver, &state, &log);
    assert_eq!(log.borrow().as_slice(), [Rect::new(0, 3, 4, 1)]);
}

#[derive(Default)]
struct PaneState {
    focus: FocusState,
    offset: u16,
}

#[derive(Debug, Clone, PartialEq)]
enum PaneMsg {
    Focus(FocusState),
    Offset(u16),
    Pressed,
}

fn render_scrolled_pane(driver: &mut Driver<PaneState, PaneMsg>, state: &PaneState) {
    driver.render(state, |ctx| {
        ctx.component(
            "out",
            Button::new("OUT").on_press(|| PaneMsg::Pressed),
            Rect::new(0, 11, 8, 1),
        );
        let pane = crate::ScrollArea::new(40)
            .scroll(|state: &PaneState| state.offset, PaneMsg::Offset)
            .content(|ctx| {
                for (id, row) in [("b0", 0), ("b16", 16), ("b20", 20)] {
                    ctx.component(
                        id,
                        Button::new(id).on_press(|| PaneMsg::Pressed),
                        Rect::new(0, row, 8, 1),
                    );
                }
            });
        ctx.component("scroll", pane, Rect::new(0, 0, 20, 10));
    });
}

#[test]
fn a_press_on_a_scrolled_panes_blank_content_focuses_a_control_on_screen() {
    // Pressing the blank part of a scrolled pane that does not hold focus
    // hands focus to its first control fully on screen. Handing it to the
    // pane's first control instead (row 0, scrolled far above the view)
    // would reveal it and yank the view back to the top.
    let mut driver = Driver::with(
        Ratcn::new().focus(|state: &PaneState| &state.focus, PaneMsg::Focus),
        20,
        12,
    );
    let mut state = PaneState {
        focus: FocusState::intent(["out"]),
        offset: 15,
    };
    render_scrolled_pane(&mut driver, &state);
    assert!(driver.row(1).contains("b16"), "b16 is on screen at row 1");

    let pressed = driver.event(mouse(MouseKind::Down(MouseButton::Left), 12, 8), &state);
    assert_eq!(
        pressed,
        EventResult::Emit(PaneMsg::Focus(FocusState::intent(["scroll", "b16"])))
    );
    let EventResult::Emit(PaneMsg::Focus(focus)) = pressed else {
        unreachable!()
    };
    state.focus = focus;
    render_scrolled_pane(&mut driver, &state);
    assert!(
        driver.row(1).contains("b16"),
        "the press left the view where it was"
    );
}

#[test]
fn a_press_on_a_scrolled_pane_prefers_a_partly_shown_control_to_one_scrolled_away() {
    // No control is fully on screen, but `tall` is partly. Falling back to
    // the pane's first control (row 0) would scroll the view to the top.
    let mut driver = Driver::with(
        Ratcn::new().focus(|state: &PaneState| &state.focus, PaneMsg::Focus),
        20,
        12,
    );
    let state = PaneState {
        focus: FocusState::intent(["out"]),
        offset: 15,
    };
    driver.render(&state, |ctx| {
        let pane = crate::ScrollArea::new(40)
            .scroll(|state: &PaneState| state.offset, PaneMsg::Offset)
            .content(|ctx| {
                ctx.component(
                    "b0",
                    Button::new("b0").on_press(|| PaneMsg::Pressed),
                    Rect::new(0, 0, 8, 1),
                );
                // A Button is one row tall, so a tall control is a scope.
                ctx.scope(
                    "tall",
                    Rect::new(0, 12, 8, 18),
                    ScopeOptions::default().focusable(true),
                    |_| {},
                );
            });
        ctx.component("scroll", pane, Rect::new(0, 0, 20, 10));
    });

    assert_eq!(
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 12, 8), &state),
        EventResult::Emit(PaneMsg::Focus(FocusState::intent(["scroll", "tall"])))
    );
}
