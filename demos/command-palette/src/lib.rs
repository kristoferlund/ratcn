//! A release queue filtered and sorted from a [`CommandPalette`].
//!
//! The palette opens as a modal on start, from `/`, or from the Commands
//! button. Commands are grouped under headings; `stuck` and `clear` are
//! keywords that find commands by another name, and Reset is disabled while
//! there is nothing to reset. The query and highlighted command live in app
//! state, and running a command closes the modal.

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::Block,
};
use ratcn::{
    Button, ButtonSize, CommandPalette, CommandPaletteItem, InputState, Theme,
    runtime::{Event, EventResult, FocusState, KeyCode, ModalState, PointerShape, Ratcn},
};

// (task, owner, blocked)
const TASKS: [(&str, &str, bool); 6] = [
    ("Prepare change log", "You", false),
    ("Review billing migration", "Lin", true),
    ("Sign off translations", "Mika", false),
    ("Check export totals", "You", true),
    ("Update help center", "Lin", false),
    ("Deploy preview", "Mika", false),
];

#[derive(Clone, Copy, PartialEq, Default)]
enum Filter {
    #[default]
    All,
    Mine,
    Blocked,
}
#[derive(Clone, Copy, PartialEq)]
enum Command {
    Show(Filter),
    SortByOwner,
    Reset,
}
#[derive(Default)]
struct AppState {
    focus: FocusState,
    modals: ModalState,
    query: InputState,
    cursor: Option<Command>,
    filter: Filter,
    by_owner: bool,
}
#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Open,
    Close,
    Query(InputState),
    Cursor(Command),
    Run(Command),
}
pub struct App {
    state: AppState,
    ratcn: Ratcn<AppState, Msg>,
}
impl App {
    pub fn new() -> Self {
        let mut app = Self {
            state: AppState::default(),
            ratcn: Ratcn::new()
                .focus(|s: &AppState| &s.focus, Msg::Focus)
                .modals(|s: &AppState| &s.modals),
        };
        app.update(Msg::Open);
        app
    }
    fn update(&mut self, msg: Msg) {
        let s = &mut self.state;
        match msg {
            Msg::Focus(focus) => s.focus = focus,
            Msg::Open => {
                s.query = InputState::default();
                s.cursor = None;
                s.modals.open("palette", &mut s.focus).expect("one palette");
            }
            Msg::Close => {
                s.modals.close(&mut s.focus);
            }
            Msg::Query(next) => s.query = next,
            Msg::Cursor(cmd) => s.cursor = Some(cmd),
            Msg::Run(cmd) => {
                match cmd {
                    Command::Show(filter) => s.filter = filter,
                    Command::SortByOwner => s.by_owner = true,
                    Command::Reset => {
                        s.filter = Filter::All;
                        s.by_owner = false;
                    }
                }
                s.modals.close(&mut s.focus);
            }
        }
    }
}

fn palette(s: &AppState) -> CommandPalette<Command, AppState, Msg> {
    use Command::*;
    // The active filter stays runnable and is marked with a hint. Only a
    // reset with nothing to reset is disabled.
    let show = |filter, label| {
        let item = CommandPaletteItem::new(Show(filter), label);
        if s.filter == filter {
            item.hint("Active")
        } else {
            item
        }
    };
    CommandPalette::new([
        CommandPaletteItem::heading("Filter"),
        show(Filter::Mine, "Show my tasks"),
        show(Filter::Blocked, "Show blocked tasks").keywords(["stuck"]),
        show(Filter::All, "Show all tasks"),
        CommandPaletteItem::heading("View"),
        CommandPaletteItem::new(SortByOwner, "Sort by owner"),
        CommandPaletteItem::new(Reset, "Reset view")
            .keywords(["clear"])
            .disabled(s.filter == Filter::All && !s.by_owner),
    ])
    .query(|s: &AppState| &s.query, Msg::Query)
    .item_focus(|s: &AppState| s.cursor, Msg::Cursor)
    .on_select(Msg::Run)
    .on_dismiss(|| Msg::Close)
}

impl demo_shared::Demo for App {
    const CLIPBOARD: bool = true;
    fn handle_event(&mut self, event: Event) -> bool {
        // `/` opens the palette, unless it is open and `/` is part of a query.
        if let Event::Key(k) = &event
            && k.code == KeyCode::Char('/')
            && !self.state.modals.is_open("palette")
        {
            self.update(Msg::Open);
            return true;
        }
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
    fn take_clipboard(&mut self) -> Option<String> {
        self.ratcn.take_clipboard()
    }
    fn draw(&mut self, buffer: &mut Buffer, area: Rect, theme: &Theme) {
        buffer.set_style(area, Style::default().bg(theme.background));
        let state = &self.state;
        let [header, table, help] = Layout::vertical([
            Constraint::Length(ButtonSize::Small.height()),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .areas(area.centered(Constraint::Length(48), Constraint::Length(14)));
        let [title, trigger] =
            Layout::horizontal([Constraint::Min(1), Constraint::Length(14)]).areas(header);

        let mut tasks: Vec<_> = TASKS
            .into_iter()
            .filter(|&(_, owner, blocked)| match state.filter {
                Filter::All => true,
                Filter::Mine => owner == "You",
                Filter::Blocked => blocked,
            })
            .collect();
        if state.by_owner {
            tasks.sort_by_key(|&(_, owner, _)| owner);
        }

        self.ratcn.render_into(buffer, area, state, theme, |ctx| {
            let text = Style::default().fg(theme.foreground);
            ctx.paint_widget(
                Line::from("Release queue").style(text).bold(),
                title.centered_vertically(Constraint::Length(1)),
            );
            let block = Block::bordered().border_style(Style::default().fg(theme.border));
            let rows = block.inner(table);
            ctx.paint_widget(block, table);
            for (row, &(task, owner, blocked)) in rows.rows().zip(&tasks) {
                let status = if blocked { "Blocked" } else { "" };
                let line = Line::from(format!(" {task:<26}{owner:<6}{status}")).style(text);
                ctx.paint_widget(line, row);
            }
            ctx.paint_widget(
                Line::from("/ open   Type to filter   Enter run   Esc close")
                    .style(Style::default().fg(theme.muted_foreground)),
                help,
            );

            ctx.component(
                "open",
                Button::new("Commands").on_press(|| Msg::Open),
                trigger,
            );
            if state.modals.is_open("palette") {
                ctx.modal(
                    "palette",
                    palette(state)
                        .outer_width(38)
                        .outer_height(12)
                        .dismiss_on_backdrop(),
                    area,
                );
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use demo_shared::Demo;
    use ratcn::runtime::KeyEvent;

    #[test]
    fn filter_and_sort_compose_across_palette_sessions() {
        let mut app = App::new();
        let area = Rect::new(0, 0, 60, 20);
        let mut buf = Buffer::empty(area);
        for query in ["blocked", "owner"] {
            app.draw(&mut buf, area, &App::THEME);
            for ch in query.chars() {
                app.handle_event(Event::Key(KeyEvent::new(KeyCode::Char(ch))));
            }
            app.handle_event(Event::Key(KeyEvent::new(KeyCode::Enter)));
            assert!(!app.state.modals.is_open("palette"));
            app.draw(&mut buf, area, &App::THEME);
            app.handle_event(Event::Key(KeyEvent::new(KeyCode::Char('/'))));
            assert!(app.state.query.value().is_empty());
        }
        assert!(app.state.filter == Filter::Blocked);
        assert!(app.state.by_owner);
    }
}
