//! A layer keeps the coordinates it was declared with wherever the frame cuts
//! it: what a cell shows is what a click on that cell means.

use ratatui::{
    buffer::{Buffer, Cell},
    layout::{Constraint, Position, Rect},
    style::Color,
    text::Line,
    widgets::{Clear, Paragraph, Widget},
};
use ratcn::runtime::{
    Component, DeclareCtx, Event, EventCtx, EventResult, Modifiers, MouseButton, MouseEvent,
    MouseKind, PaintCtx, PopupOptions, Ratcn, ScopeOptions,
};
use ratcn::{
    Button, Canvas, Checkbox, CommandPalette, CommandPaletteItem, Cycle, Dialog, Input, InputState,
    List, Menu, MenuItem, ScrollArea, Select, Slider, Table, TableCursor, Tabs, TextArea,
    TextAreaState, Theme, Tree, TreeItem,
};

const HOST: Rect = Rect::new(0, 0, 30, 16);

/// Frames that cut a layer over `AREA` at the top and left, at the left alone,
/// at the bottom and right, on every side, and not at all.
const AREA: Rect = Rect::new(4, 3, 18, 8);
const FRAMES: [Rect; 5] = [
    Rect::new(7, 5, 20, 9),
    Rect::new(7, 1, 20, 13),
    Rect::new(1, 1, 16, 7),
    Rect::new(7, 5, 9, 4),
    Rect::new(1, 1, 26, 13),
];

/// Render `declare` into `frame`, inside a host buffer of `#` that must come
/// back unchanged everywhere else.
fn render<S, M>(
    frame: Rect,
    state: &S,
    declare: impl FnMut(&mut DeclareCtx<'_, S, M>),
) -> (Ratcn<S, M>, Buffer) {
    let mut runtime = Ratcn::new();
    let mut buffer = Buffer::filled(HOST, Cell::new("#"));
    runtime.render_into(&mut buffer, frame, state, &Theme::default_dark(), declare);
    for position in HOST.positions().filter(|point| !frame.contains(*point)) {
        assert_eq!(
            buffer[position],
            Cell::new("#"),
            "{frame} was painted past at {position}"
        );
    }
    (runtime, buffer)
}

/// Press and release the left button on one cell, as a host reports it.
fn click<S, M>(runtime: &mut Ratcn<S, M>, at: Position, state: &S) -> [EventResult<M>; 2] {
    [MouseKind::Down, MouseKind::Up].map(|kind| {
        let event = Event::Mouse(MouseEvent {
            kind: kind(MouseButton::Left),
            column: at.x,
            row: at.y,
            modifiers: Modifiers::NONE,
        });
        runtime.handle_event(event, state)
    })
}

/// A component that lays itself out from the size and origin of a rectangle:
/// each cell shows its own number, counted across `area`.
struct Numbered;

fn number(area: Rect, at: Position) -> char {
    let index = u32::from(at.y - area.y) * u32::from(area.width) + u32::from(at.x - area.x);
    // One-column letters, distinct for every cell of the largest area here.
    char::from_u32(0x100 + index).expect("letter")
}

struct NumberedWidget;

impl Widget for NumberedWidget {
    fn render(self, area: Rect, buf: &mut Buffer) {
        for position in area.positions() {
            buf[position].set_char(number(area, position));
        }
    }
}

impl Component<(), char> for Numbered {
    fn declare(&mut self, _ctx: &mut DeclareCtx<'_, (), char>) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_, ()>) {
        ctx.widget(NumberedWidget, ctx.area());
    }

    fn handle_event(
        &mut self,
        event: &Event,
        _state: &(),
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<char> {
        match event {
            Event::Mouse(mouse) if mouse.kind == MouseKind::Click(MouseButton::Left) => {
                EventResult::Emit(number(ctx.area(), Position::new(mouse.column, mouse.row)))
            }
            _ => EventResult::Ignored,
        }
    }
}

#[test]
fn a_custom_component_acts_on_the_cell_it_shows_however_its_layer_is_clipped() {
    type Declare = fn(&mut DeclareCtx<'_, (), char>);
    let layers: [(&str, Declare); 4] = [
        ("modal", |ctx| ctx.modal("layer", Numbered, AREA)),
        ("popup", |ctx| {
            ctx.popup("layer", AREA, PopupOptions::default(), |ctx| {
                ctx.component("cells", Numbered, ctx.area());
            });
        }),
        // The viewport projects from inside the layer, and the layer from
        // inside the viewport.
        ("viewport in a modal", |ctx| {
            ctx.modal_scope("layer", AREA, ScopeOptions::default(), |ctx| {
                ctx.viewport(AREA, AREA.height + 4, 2, |ctx| {
                    ctx.component("cells", Numbered, ctx.area());
                });
            });
        }),
        ("popup in a viewport", |ctx| {
            ctx.viewport(AREA, AREA.height + 4, 2, |ctx| {
                let area = Rect {
                    y: AREA.y + 2,
                    ..AREA
                };
                ctx.popup("layer", area, PopupOptions::default(), |ctx| {
                    ctx.component("cells", Numbered, ctx.area());
                });
            });
        }),
    ];
    for (layer, declare) in layers {
        for frame in FRAMES {
            let (mut runtime, buffer) = render(frame, &(), declare);
            let visible = AREA.intersection(frame);
            assert!(!visible.is_empty());
            for position in visible.positions() {
                let shown = buffer[position].symbol().chars().next().expect("symbol");
                assert_eq!(
                    click(&mut runtime, position, &())[1],
                    EventResult::Emit(shown),
                    "{layer} in {frame} at {position}"
                );
            }
        }
    }
}

#[derive(Default)]
struct State {
    input: InputState,
    text: TextAreaState,
}

type DeclareBuiltIn = fn(&mut DeclareCtx<'_, State, String>);

/// Every built-in that paints in the rectangle it is given, each bound so a
/// click on it answers. Select and Menu show their triggers: their panels, like
/// a Tooltip's bubble, are placed inside the frame.
#[expect(clippy::too_many_lines, reason = "one short entry per built-in")]
fn built_ins() -> Vec<(&'static str, DeclareBuiltIn)> {
    vec![
        ("button", |ctx| {
            let button = Button::new("Save changes").on_press(|| "saved".into());
            ctx.component("it", button, ctx.area());
        }),
        ("checkbox", |ctx| {
            let checkbox = Checkbox::new("Remember me").checked(|_| true, |on| on.to_string());
            ctx.component("it", checkbox, ctx.area());
        }),
        ("cycle", |ctx| {
            let cycle = Cycle::new(["Small", "Medium size", "Large"])
                .selection(|_| 1, |index| index.to_string());
            ctx.component("it", cycle, ctx.area());
        }),
        ("slider", |ctx| {
            let slider = Slider::new(0..=100).value(|_| 40, |value| value.to_string());
            ctx.component("it", slider, ctx.area());
        }),
        ("canvas", |ctx| {
            let canvas = Canvas::new(|_: &State, pixels| {
                for x in 0..i32::from(pixels.width()) {
                    let shade = u8::try_from(x * 10).expect("shade");
                    pixels.line(x, 0, x, x, Color::Rgb(shade, 0, 200));
                }
            })
            .on_mouse(|mouse| Some(format!("{},{}", mouse.x, mouse.y)));
            ctx.component("it", canvas, ctx.area());
        }),
        ("input", |ctx| {
            let input = Input::new().title("Name").prefix("@").value(
                |state: &State| &state.input,
                |next| format!("{:?}", next.cursor()),
            );
            ctx.component("it", input, ctx.area());
        }),
        ("textarea", |ctx| {
            let textarea = TextArea::new().title("Notes").value(
                |state: &State| &state.text,
                |next| format!("{:?}", next.cursor()),
            );
            ctx.component("it", textarea, ctx.area());
        }),
        ("list", |ctx| {
            let list = List::new((0..20).map(|index| format!("List item {index}")))
                .item_focus(|_| Some("List item 12".into()), |item, _| item)
                .selection(|_| None, |item| item);
            ctx.component("it", list, ctx.area());
        }),
        ("table", |ctx| {
            let table = Table::new(
                (0..20).map(|index| format!("Row {index}")),
                [
                    Constraint::Length(8),
                    Constraint::Length(9),
                    Constraint::Length(9),
                ],
            )
            .header(["Name", "Second", "Third"])
            .frozen_columns(1)
            .item_focus(
                |_| Some(TableCursor::Row("Row 12".into())),
                |cursor, _| format!("{cursor:?}"),
            )
            .column_focus(|_| Some(2), |column, _| column.to_string());
            ctx.component("it", table, ctx.area());
        }),
        ("tree", |ctx| {
            let branch = |name: &str| {
                TreeItem::new(name.to_string(), name)
                    .children([TreeItem::new(format!("{name} leaf"), "A deep leaf")])
            };
            let tree = Tree::new([branch("Branch one"), branch("Branch two")])
                .item_focus(|_| None, |item, _| item)
                .expanded(|_, _| true, |item, open| format!("{item} {open}"))
                .selection(|_| None, |item| item);
            ctx.component("it", tree, ctx.area());
        }),
        ("tabs", |ctx| {
            let tabs = Tabs::new(["One", "Two", "Three", "Four"].map(String::from))
                .item_focus(|_| Some("Three".into()), |item| item)
                .selection(|_| Some("Three".into()), |item| item);
            ctx.component("it", tabs, ctx.area());
        }),
        ("command palette", |ctx| {
            let palette = CommandPalette::new([
                CommandPaletteItem::new("new".to_string(), "New invoice").hint("^N"),
                CommandPaletteItem::new("export".to_string(), "Export"),
            ])
            .query(
                |state: &State| &state.input,
                |next| format!("{:?}", next.cursor()),
            )
            .item_focus(|_| None, |item| item)
            .on_select(|item| item)
            .filter(false);
            ctx.component("it", palette, ctx.area());
        }),
        ("scroll area", |ctx| {
            let area = ScrollArea::new(30)
                .scroll(|_| 9, |offset| offset.to_string())
                .content(|ctx| {
                    let text: Vec<Line<'_>> = (0..30)
                        .map(|row| Line::from(format!("Row {row}")))
                        .collect();
                    ctx.paint_widget(Paragraph::new(text).centered(), ctx.area());
                });
            ctx.component("it", area, ctx.area());
        }),
        ("select", |ctx| {
            let select = Select::new(["Mango", "Papaya"].map(String::from))
                .placeholder("Pick a fruit")
                .open(|_| false, |open| open.to_string())
                .selection(|_| None, |item| item);
            ctx.component("it", select, ctx.area());
        }),
        ("menu", |ctx| {
            let menu = Menu::new("Actions", [MenuItem::new("open".to_string(), "Open")])
                .open(|_| false, |open| open.to_string())
                .item_focus(|_| None, |item| item)
                .on_select(|item| item);
            ctx.component("it", menu, ctx.area());
        }),
        ("dialog", |ctx| {
            let dialog = Dialog::new()
                .title("Confirm")
                .description("Delete this?")
                .action("no", Button::new("No").on_press(|| "no".into()))
                .action("yes", Button::new("Yes").on_press(|| "yes".into()));
            ctx.component("it", dialog, ctx.area());
        }),
    ]
}

/// Clipping only hides cells: each one still showing matches the same layer
/// in a frame that holds all of it, and answers a click the same way.
#[test]
fn clipping_a_layer_hides_part_of_a_built_in_without_laying_it_out_again() {
    let state = State {
        input: InputState::new("a value longer than its field"),
        text: TextAreaState::new("some words that wrap over a few rows"),
    };
    for (name, declare) in built_ins() {
        let layer = move |ctx: &mut DeclareCtx<'_, State, String>| {
            ctx.popup("layer", AREA, PopupOptions::default(), |ctx| {
                ctx.paint_widget(Clear, ctx.area());
                declare(ctx);
            });
        };
        let (mut whole_runtime, whole) = render(HOST, &state, layer);
        for frame in FRAMES {
            let (mut runtime, buffer) = render(frame, &state, layer);
            for position in AREA.intersection(frame).positions() {
                assert_eq!(
                    buffer[position], whole[position],
                    "{name} in {frame} at {position}"
                );
                assert_eq!(
                    click(&mut runtime, position, &state),
                    click(&mut whole_runtime, position, &state),
                    "{name} in {frame} at {position}"
                );
            }
        }
    }
}
