use ratatui::{
    buffer::Buffer,
    layout::{Constraint::*, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Widget},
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
    const THEME: Theme = Theme::gruvbox();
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
        let card = area.centered(Length(46), Length(15));
        let [
            title,
            _,
            seat_label,
            seats,
            _,
            discount_label,
            discount,
            _,
            summary,
            _,
            help,
        ] = Layout::vertical([
            Length(1),
            Length(1),
            Length(1),
            Length(1),
            Length(1),
            Length(1),
            Length(1),
            Length(1),
            Min(1),
            Length(1),
            Length(1),
        ])
        .areas(card);
        Line::from(vec![
            " QUOTE  ".bold().fg(t.primary),
            "Studio plan  /  $20 per seat".into(),
        ])
        .render(title, buf);
        let pair = |buf: &mut Buffer, area: Rect, label: &str, value: String| {
            let [left, right] = Layout::horizontal([Min(1), Length(12)]).areas(area);
            Line::from(label).render(left, buf);
            Line::from(value)
                .right_aligned()
                .bold()
                .fg(t.primary)
                .render(right, buf);
        };
        pair(buf, seat_label, " Team size", format!("{} seats ", s.seats));
        pair(
            buf,
            discount_label,
            " Discount",
            format!("{}% ", s.discount),
        );
        let block = Block::bordered()
            .border_style(Style::default().fg(t.border))
            .bg(t.surface);
        let [month, year, saved] = Layout::vertical([Length(1); 3]).areas(block.inner(summary));
        block.render(summary, buf);
        let list = s.seats * 20;
        let saving = list * s.discount / 100;
        let due = list - saving;
        pair(buf, month, " Monthly total", format!("$ {due} "));
        pair(buf, year, " Annual total", format!("$ {} ", due * 12));
        Line::from(format!(" Saving $ {} per year", saving * 12))
            .fg(t.accent)
            .render(saved, buf);
        Line::from(" Tab switch   Left/Right adjust   Drag to set")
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
