use ratatui::{
    buffer::Buffer,
    layout::{Constraint::*, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::Widget,
};
use ratcn::{
    Slider, Theme,
    runtime::{Event, EventResult, FocusState, PointerShape, Ratcn},
};

struct State {
    focus: FocusState,
    seats: i32,
    discount: i32,
}
#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Seats(i32),
    Discount(i32),
}
pub struct App {
    state: State,
    ratcn: Ratcn<State, Msg>,
}
impl App {
    pub fn new() -> Self {
        Self {
            state: State {
                focus: FocusState::default(),
                seats: 36,
                discount: 15,
            },
            ratcn: Ratcn::new().focus(|s: &State| &s.focus, Msg::Focus),
        }
    }
    fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Focus(f) => self.state.focus = f,
            Msg::Seats(n) => self.state.seats = n,
            Msg::Discount(p) => self.state.discount = p,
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
    fn draw(&mut self, buf: &mut Buffer, area: Rect, t: &Theme) {
        let s = &self.state;
        buf.set_style(area, Style::default().bg(t.background).fg(t.foreground));
        let [seats_row, discount_row, total, help] = Layout::vertical([Length(1); 4])
            .spacing(1)
            .areas(area.centered(Length(44), Length(7)));
        // Each slider gets a fixed-width label on its left.
        let [seats_label, seats] = Layout::horizontal([Length(16), Fill(1)]).areas(seats_row);
        let [discount_label, discount] =
            Layout::horizontal([Length(16), Fill(1)]).areas(discount_row);
        let price = s.seats * 20;
        let due = price - price * s.discount / 100;
        Line::from(format!("Seats: {}", s.seats)).render(seats_label, buf);
        Line::from(format!("Discount: {}%", s.discount)).render(discount_label, buf);
        Line::from(format!("Total: ${due} per month at $20 per seat"))
            .bold()
            .fg(t.primary)
            .render(total, buf);
        Line::from("Tab switch   Left/Right adjust   Drag to set")
            .fg(t.muted_foreground)
            .render(help, buf);
        self.ratcn.render_into(buf, area, s, t, |ctx| {
            ctx.component(
                "seats",
                Slider::new(1..=100).value(|s: &State| s.seats, Msg::Seats),
                seats,
            );
            ctx.component(
                "discount",
                Slider::new(0..=50)
                    .step(5)
                    .value(|s: &State| s.discount, Msg::Discount),
                discount,
            );
        });
    }
}
