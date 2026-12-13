use ratatui::{
    buffer::Buffer,
    layout::{Constraint::*, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Widget},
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
struct State {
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
    state: State,
    ratcn: Ratcn<State, Msg>,
}
impl App {
    pub fn new() -> Self {
        let mut app = Self {
            state: State::default(),
            ratcn: Ratcn::new()
                .focus(|s: &State| &s.focus, Msg::Focus)
                .modals(|s| &s.modals),
        };
        app.update(Msg::Open);
        app
    }
    fn update(&mut self, msg: Msg) {
        let s = &mut self.state;
        match msg {
            Msg::Focus(f) => s.focus = f,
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

fn palette(s: &State) -> CommandPalette<Command, State, Msg> {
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
    .query(|s: &State| &s.query, Msg::Query)
    .item_focus(|s| s.cursor, Msg::Cursor)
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
    fn draw(&mut self, buf: &mut Buffer, area: Rect, t: &Theme) {
        let s = &self.state;
        buf.set_style(area, Style::default().bg(t.background).fg(t.foreground));
        let [header, table, help] =
            Layout::vertical([Length(ButtonSize::Small.height()), Min(1), Length(1)])
                .areas(area.centered(Length(48), Length(14)));
        let [title, trigger] = Layout::horizontal([Min(1), Length(14)]).areas(header);
        Line::from("Release queue")
            .bold()
            .render(title.centered_vertically(Length(1)), buf);

        let mut tasks: Vec<_> = TASKS
            .into_iter()
            .filter(|&(_, owner, blocked)| match s.filter {
                Filter::All => true,
                Filter::Mine => owner == "You",
                Filter::Blocked => blocked,
            })
            .collect();
        if s.by_owner {
            tasks.sort_by_key(|&(_, owner, _)| owner);
        }
        let block = Block::bordered().border_style(Style::default().fg(t.border));
        let rows = block.inner(table);
        block.render(table, buf);
        for (row, (task, owner, blocked)) in rows.rows().zip(tasks) {
            let status = if blocked { "Blocked" } else { "" };
            Line::from(format!(" {task:<26}{owner:<6}{status}")).render(row, buf);
        }

        Line::from("/ open   Type to filter   Enter run   Esc close")
            .fg(t.muted_foreground)
            .render(help, buf);
        self.ratcn.render_into(buf, area, s, t, |ctx| {
            ctx.component(
                "open",
                Button::new("Commands").on_press(|| Msg::Open),
                trigger,
            );
            if s.modals.is_open("palette") {
                ctx.modal(
                    "palette",
                    palette(s)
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
