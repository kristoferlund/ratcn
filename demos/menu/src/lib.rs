use ratatui::{
    buffer::Buffer,
    layout::{Constraint::*, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Paragraph, Widget},
};
use ratcn::{
    Menu, MenuItem, Theme,
    runtime::{Event, EventResult, FocusState, PointerShape, Ratcn},
};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Assign,
    Engineering,
    Noor,
    Sam,
    Support,
    Alex,
    Pau,
    Priority,
    High,
    Normal,
    Resolve,
}
struct State {
    focus: FocusState,
    menu: Option<Action>,
    owner: &'static str,
    high: bool,
    resolved: bool,
}
#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Menu(Option<Action>),
    Run(Action),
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
                menu: Some(Action::Noor),
                owner: "Unassigned",
                high: true,
                resolved: false,
            },
            ratcn: Ratcn::new().focus(|s: &State| &s.focus, Msg::Focus),
        }
    }
    fn update(&mut self, msg: Msg) {
        let s = &mut self.state;
        match msg {
            Msg::Focus(f) => s.focus = f,
            Msg::Menu(v) => s.menu = v,
            Msg::Run(action) => {
                s.menu = None;
                match action {
                    Action::Noor => s.owner = "Noor",
                    Action::Sam => s.owner = "Sam",
                    Action::Alex => s.owner = "Alex",
                    Action::High => s.high = true,
                    Action::Normal => s.high = false,
                    Action::Resolve => s.resolved = !s.resolved,
                    _ => unreachable!("only enabled leaves emit actions"),
                }
            }
        }
    }
}

fn actions(state: &State) -> Menu<Action, State, Msg> {
    use Action::*;
    Menu::new(
        "Actions",
        [
            MenuItem::new(Assign, "Assign").submenu([
                MenuItem::new(Engineering, "Engineering").submenu([
                    MenuItem::new(Noor, "Noor").checked(state.owner == "Noor"),
                    MenuItem::new(Sam, "Sam").checked(state.owner == "Sam"),
                ]),
                MenuItem::new(Support, "Support").submenu([
                    MenuItem::new(Alex, "Alex").checked(state.owner == "Alex"),
                    MenuItem::new(Pau, "Pau").hint("Away").disabled(true),
                ]),
            ]),
            MenuItem::new(Priority, "Priority").submenu([
                MenuItem::new(High, "High").checked(state.high),
                MenuItem::new(Normal, "Normal").checked(!state.high),
            ]),
            MenuItem::separator(),
            MenuItem::new(Resolve, if state.resolved { "Reopen" } else { "Resolve" }),
        ],
    )
    .item_focus(|s: &State| s.menu, Msg::Menu)
    .on_select(Msg::Run)
}

impl demo_shared::Demo for App {
    const THEME: Theme = Theme::catppuccin();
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
        let card = area.centered(Length(54), Length(15));
        let [title, _, subject, _, bar, body, help] = Layout::vertical([
            Length(1),
            Length(1),
            Length(1),
            Length(1),
            Length(1),
            Min(1),
            Length(1),
        ])
        .areas(card);
        Line::from(vec![
            " INBOX  ".bold().fg(t.primary),
            "Support  /  #482".into(),
        ])
        .render(title, buf);
        Line::from(" Duplicate charge on annual renewal")
            .bold()
            .render(subject, buf);
        let priority = if s.high { "▲ High" } else { "Normal" };
        let state = if s.resolved { "Resolved" } else { "Open" };
        let summary = Line::from(vec![
            format!(" {state}  ").fg(t.primary),
            priority.fg(if s.high {
                t.warning
            } else {
                t.muted_foreground
            }),
            format!("  ·  {}", s.owner).into(),
        ]);
        let block = Block::bordered().border_style(Style::default().fg(t.border));
        Paragraph::new(vec![
            Line::from(" Mara Silva    ·    09:24").fg(t.accent),
            Line::from(" My statement shows two identical charges."),
            Line::from(" Could you check the renewal for me?"),
            Line::default(),
            Line::from(" Activity").fg(t.muted_foreground),
            Line::from(format!(" {state}  /  {priority}  /  {}", s.owner)).fg(t.primary),
        ])
        .block(block)
        .render(body, buf);
        Line::from(" Up/Down choose   Left back   Enter apply")
            .fg(t.muted_foreground)
            .render(help, buf);
        self.ratcn.render_into(buf, area, s, t, |ctx| {
            let menu = actions(s);
            let [trigger, status] = Layout::horizontal([Length(menu.width()), Min(0)]).areas(bar);
            ctx.paint_widget(summary.clone(), status);
            ctx.component("actions", menu, trigger);
        });
    }
}
