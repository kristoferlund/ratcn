//! Settings rows: the setting's name and value on the left, a [`Slider`]
//! filling the rest of the row.
//!
//! The value stays in app state and in plain sight: the slider shows where it
//! sits in its range, the label shows the exact number. Each slider is one
//! declaration; the track fills whatever width it is given.
//!
//! Tab moves between rows. Left/h and Right/l step; Page Up and Page Down
//! jump ten steps; Home and End reach the ends. A click sets the nearest
//! stop, and a drag scrubs, even past either end of the track.

use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Constraint, Layout, Margin, Rect},
    style::Style,
    text::Line,
};
use ratcn::{
    Slider, Theme,
    runtime::{Event, EventResult, FocusState, PointerShape, Ratcn, TabWrap},
};

const DEMO_WIDTH: u16 = 40;
const DEMO_HEIGHT: u16 = 7;
const CONTENT_PADDING: Margin = Margin::new(2, 1);
const LABEL_WIDTH: u16 = 13;

struct AppState {
    focus: FocusState,
    volume: i32,
    columns: i32,
    tab_width: i32,
}

#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Volume(i32),
    Columns(i32),
    TabWidth(i32),
}

pub struct App {
    state: AppState,
    ratcn: Ratcn<AppState, Msg>,
}

impl App {
    pub fn new() -> Self {
        Self {
            // Each value starts inside its slider's range.
            state: AppState {
                focus: FocusState::default(),
                volume: 40,
                columns: 3,
                tab_width: 4,
            },
            ratcn: Ratcn::new()
                .focus(|s: &AppState| &s.focus, Msg::Focus)
                .tab_wrap(TabWrap::Wrap),
        }
    }

    fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Focus(focus) => self.state.focus = focus,
            Msg::Volume(value) => self.state.volume = value,
            Msg::Columns(value) => self.state.columns = value,
            Msg::TabWidth(value) => self.state.tab_width = value,
        }
    }
}

impl demo_shared::Demo for App {
    fn handle_event(&mut self, event: Event) -> bool {
        match self.ratcn.handle_event(event, &self.state) {
            EventResult::Emit(msg) => {
                self.update(msg);
                true
            }
            EventResult::Consumed => true,
            EventResult::Ignored => false,
        }
    }

    fn pointer_shape(&self) -> PointerShape {
        self.ratcn.pointer_shape()
    }

    fn draw(&mut self, buffer: &mut Buffer, area: Rect, theme: &Theme) {
        buffer.set_style(area, Style::default().bg(theme.background));

        let state = &self.state;
        self.ratcn.render_into(buffer, area, state, theme, |ctx| {
            let demo = area.centered(
                Constraint::Length(DEMO_WIDTH),
                Constraint::Length(DEMO_HEIGHT),
            );
            ctx.paint(move |ctx| {
                let surface = ctx.theme.surface;
                ctx.with_buffer(demo, |area, buf| {
                    buf.set_style(area, Style::default().bg(surface));
                });
            });

            let inner = demo.inner(CONTENT_PADDING);
            let [row_a, row_b, row_c] = Layout::vertical([Constraint::Length(1); 3])
                .spacing(1)
                .areas(inner);

            // Each row is a fixed label column, the name at its left and the
            // exact value at its right, and a slider filling the rest.
            let name = Style::default().fg(theme.foreground);
            let value = Style::default().fg(theme.muted_foreground);

            let [label, track] = split(row_a);
            ctx.paint_widget(Line::from("Volume").style(name), label);
            ctx.paint_widget(right(format!("{}%", state.volume)).style(value), label);
            ctx.component(
                "volume",
                Slider::new(0..=100)
                    .step(5)
                    .value(|s: &AppState| s.volume, Msg::Volume),
                track,
            );

            let [label, track] = split(row_b);
            ctx.paint_widget(Line::from("Columns").style(name), label);
            ctx.paint_widget(right(state.columns.to_string()).style(value), label);
            ctx.component(
                "columns",
                Slider::new(1..=12).value(|s: &AppState| s.columns, Msg::Columns),
                track,
            );

            let [label, track] = split(row_c);
            ctx.paint_widget(Line::from("Tab width").style(name), label);
            ctx.paint_widget(right(state.tab_width.to_string()).style(value), label);
            ctx.component(
                "tab-width",
                Slider::new(1..=8).value(|s: &AppState| s.tab_width, Msg::TabWidth),
                track,
            );
        });
    }
}

/// A row's label column and the track beside it.
fn split(row: Rect) -> [Rect; 2] {
    Layout::horizontal([Constraint::Length(LABEL_WIDTH), Constraint::Fill(1)])
        .spacing(2)
        .areas(row)
}

/// A value hugging the right edge of the label column.
fn right(value: String) -> Line<'static> {
    Line::from(value).alignment(Alignment::Right)
}
