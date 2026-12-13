use ratatui::{
    buffer::Buffer,
    layout::{Constraint::*, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::Widget,
};
use ratcn::{
    Menu, MenuItem, Theme,
    runtime::{Event, EventResult, FocusState, PointerShape, Ratcn},
};

// Every row needs a key, because the cursor can rest on any of them. Rows
// that open a submenu are never selected, so `update` ignores them.
#[derive(Clone, Copy, PartialEq)]
enum Key {
    Assign,
    Engineering,
    Support,
    Priority,
    Owner(&'static str),
    High(bool),
    Resolve,
}
struct State {
    focus: FocusState,
    cursor: Option<Key>,
    owner: &'static str,
    high: bool,
    resolved: bool,
}
#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Cursor(Option<Key>),
    Run(Key),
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
                // Start with the menu open, three levels deep.
                cursor: Some(Key::Owner("Noor")),
                owner: "Nobody",
                high: false,
                resolved: false,
            },
            ratcn: Ratcn::new().focus(|s: &State| &s.focus, Msg::Focus),
        }
    }
    fn update(&mut self, msg: Msg) {
        let s = &mut self.state;
        match msg {
            Msg::Focus(f) => s.focus = f,
            Msg::Cursor(key) => s.cursor = key,
            Msg::Run(key) => {
                s.cursor = None;
                match key {
                    Key::Owner(name) => s.owner = name,
                    Key::High(high) => s.high = high,
                    Key::Resolve => s.resolved = !s.resolved,
                    Key::Assign | Key::Engineering | Key::Support | Key::Priority => {}
                }
            }
        }
    }
}

fn actions(s: &State) -> Menu<Key, State, Msg> {
    let owner = |name| MenuItem::new(Key::Owner(name), name).checked(s.owner == name);
    Menu::new(
        "Actions",
        [
            MenuItem::new(Key::Assign, "Assign").submenu([
                MenuItem::new(Key::Engineering, "Engineering")
                    .submenu([owner("Noor"), owner("Sam")]),
                MenuItem::new(Key::Support, "Support")
                    .submenu([owner("Alex"), owner("Pau").hint("Away").disabled(true)]),
            ]),
            MenuItem::new(Key::Priority, "Priority").submenu([
                MenuItem::new(Key::High(true), "High").checked(s.high),
                MenuItem::new(Key::High(false), "Normal").checked(!s.high),
            ]),
            MenuItem::separator(),
            MenuItem::new(Key::Resolve, if s.resolved { "Reopen" } else { "Resolve" }),
        ],
    )
    .item_focus(|s: &State| s.cursor, Msg::Cursor)
    .on_select(Msg::Run)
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
        // The menu opens below its trigger, so leave room for it above the summary.
        let [title, trigger, _, summary, help] =
            Layout::vertical([Length(1), Length(1), Fill(1), Length(1), Length(1)])
                .spacing(1)
                .areas(area.centered(Length(56), Length(15)));
        Line::from("Ticket #482: Duplicate charge")
            .bold()
            .render(title, buf);
        let priority = if s.high { "High" } else { "Normal" };
        let status = if s.resolved { "Resolved" } else { "Open" };
        Line::from(format!(
            "Owner: {}   Priority: {priority}   Status: {status}",
            s.owner
        ))
        .render(summary, buf);
        Line::from("Up/Down choose   Right open   Left back   Enter apply")
            .fg(t.muted_foreground)
            .render(help, buf);
        self.ratcn.render_into(buf, area, s, t, |ctx| {
            let menu = actions(s);
            let [trigger] = Layout::horizontal([Length(menu.width())]).areas(trigger);
            ctx.component("actions", menu, trigger);
        });
    }
}
