//! A support ticket with an Actions [`Menu`]: submenus nest two levels deep,
//! owners and priorities are checked items, and an away teammate is disabled
//! with a hint.
//!
//! The app owns whether the menu is open and its active item. The active item
//! alone says which submenus show, so the demo starts open, three levels
//! deep. Up/Down move, Right or Enter enters a submenu, Left goes back, Enter
//! runs an action, and Esc closes.

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
};
use ratcn::{
    Menu, MenuItem, Theme,
    runtime::{Event, EventResult, FocusState, PointerShape, Ratcn},
};

// Every item needs a value, because the cursor can rest on any of them.
// Items that open a submenu are never selected, so `update` ignores them.
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Assign,
    Engineering,
    Support,
    Priority,
    Owner(&'static str),
    High(bool),
    Resolve,
}

struct AppState {
    focus: FocusState,
    open: bool,
    cursor: Option<Action>,
    owner: &'static str,
    high: bool,
    resolved: bool,
}

#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Open(bool),
    Focused(Action),
    Run(Action),
}

pub struct App {
    state: AppState,
    ratcn: Ratcn<AppState, Msg>,
}

impl App {
    pub fn new() -> Self {
        Self {
            state: AppState {
                focus: FocusState::default(),
                open: true,
                cursor: Some(Action::Owner("Noor")),
                owner: "Nobody",
                high: false,
                resolved: false,
            },
            ratcn: Ratcn::new().focus(|s: &AppState| &s.focus, Msg::Focus),
        }
    }

    fn update(&mut self, msg: Msg) {
        let state = &mut self.state;
        match msg {
            Msg::Focus(focus) => state.focus = focus,
            // Forget the active item on close, so the menu reopens at the top.
            Msg::Open(open) => {
                state.open = open;
                if !open {
                    state.cursor = None;
                }
            }
            Msg::Focused(action) => state.cursor = Some(action),
            Msg::Run(action) => {
                state.open = false;
                state.cursor = None;
                match action {
                    Action::Owner(name) => state.owner = name,
                    Action::High(high) => state.high = high,
                    Action::Resolve => state.resolved = !state.resolved,
                    Action::Assign | Action::Engineering | Action::Support | Action::Priority => {}
                }
            }
        }
    }
}

fn actions(state: &AppState) -> Menu<Action, AppState, Msg> {
    let owner = |name| MenuItem::new(Action::Owner(name), name).checked(state.owner == name);
    Menu::new(
        "Actions",
        [
            MenuItem::new(Action::Assign, "Assign").submenu([
                MenuItem::new(Action::Engineering, "Engineering")
                    .submenu([owner("Noor"), owner("Sam")]),
                MenuItem::new(Action::Support, "Support")
                    .submenu([owner("Alex"), owner("Pau").hint("Away").disabled(true)]),
            ]),
            MenuItem::new(Action::Priority, "Priority").submenu([
                MenuItem::new(Action::High(true), "High").checked(state.high),
                MenuItem::new(Action::High(false), "Normal").checked(!state.high),
            ]),
            MenuItem::separator(),
            MenuItem::new(
                Action::Resolve,
                if state.resolved { "Reopen" } else { "Resolve" },
            ),
        ],
    )
    .open(|s: &AppState| s.open, Msg::Open)
    .item_focus(|s: &AppState| s.cursor, Msg::Focused)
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

    fn draw(&mut self, buffer: &mut Buffer, area: Rect, theme: &Theme) {
        buffer.set_style(area, Style::default().bg(theme.background));
        let state = &self.state;
        self.ratcn.render_into(buffer, area, state, theme, |ctx| {
            // The menu opens below its trigger, so leave room for it above
            // the summary.
            let [title, trigger, _, summary] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Length(1),
                Constraint::Fill(1),
                Constraint::Length(1),
            ])
            .spacing(1)
            .areas(area.centered(Constraint::Length(52), Constraint::Length(13)));
            let text = Style::default().fg(theme.foreground);
            ctx.paint_widget(
                Line::from("Ticket #482: Duplicate charge")
                    .style(text)
                    .bold(),
                title,
            );
            let priority = if state.high { "High" } else { "Normal" };
            let status = if state.resolved { "Resolved" } else { "Open" };
            ctx.paint_widget(
                Line::from(format!(
                    "Owner: {}   Priority: {priority}   Status: {status}",
                    state.owner
                ))
                .style(text),
                summary,
            );
            let menu = actions(state);
            let [trigger] = Layout::horizontal([Constraint::Length(menu.width())]).areas(trigger);
            ctx.component("actions", menu, trigger);
        });
    }
}
