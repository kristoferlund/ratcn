use ratatui::{
    buffer::Buffer,
    layout::{Constraint::*, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::{Block, Widget},
};
use ratcn::{
    Button, ButtonSize, CommandPalette, InputState, ListItem, Theme,
    runtime::{Event, EventResult, FocusState, KeyCode, ModalState, PointerShape, Ratcn},
};

const TASKS: [(&str, &str, u8, bool); 6] = [
    ("Prepare change log", "You", 2, false),
    ("Review billing migration", "Lin", 1, true),
    ("Sign off translations", "Mika", 3, false),
    ("Check export totals", "You", 1, true),
    ("Update help center", "Lin", 3, false),
    ("Deploy preview", "Mika", 2, false),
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
    Priority,
    Owner,
    Reset,
}
#[derive(Default)]
struct State {
    focus: FocusState,
    modals: ModalState,
    query: InputState,
    cursor: Option<Command>,
    filter: Filter,
    sort: Option<Command>,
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
            Msg::Query(next) => {
                if next.value() != s.query.value() {
                    s.cursor = None;
                }
                s.query = next;
            }
            Msg::Cursor(key) => s.cursor = Some(key),
            Msg::Run(cmd) => {
                match cmd {
                    Command::Show(filter) => s.filter = filter,
                    Command::Priority | Command::Owner => s.sort = Some(cmd),
                    Command::Reset => {
                        s.sort = None;
                        s.filter = Filter::All;
                    }
                }
                s.modals.close(&mut s.focus);
            }
        }
    }
}

fn palette(s: &State) -> CommandPalette<Command, State, Msg> {
    use Command::*;
    CommandPalette::new([
        ListItem::new(Show(Filter::Mine), "Show my tasks").disabled(s.filter == Filter::Mine),
        ListItem::new(Show(Filter::Blocked), "Show blocked tasks")
            .disabled(s.filter == Filter::Blocked),
        ListItem::new(Show(Filter::All), "Show all tasks").disabled(s.filter == Filter::All),
        ListItem::new(Priority, "Sort by priority").disabled(s.sort == Some(Priority)),
        ListItem::new(Owner, "Sort by owner").disabled(s.sort == Some(Owner)),
        ListItem::new(Reset, "Reset view").disabled(s.sort.is_none() && s.filter == Filter::All),
    ])
    .query(|s: &State| &s.query, Msg::Query)
    .item_focus(|s| s.cursor, Msg::Cursor)
    .on_select(Msg::Run)
    .on_dismiss(|| Msg::Close)
}

impl demo_shared::Demo for App {
    const THEME: Theme = Theme::nord();
    const CLIPBOARD: bool = true;
    fn handle_event(&mut self, event: Event) -> bool {
        if !self.state.modals.is_open("palette")
            && matches!(&event,Event::Key(k) if k.code==KeyCode::Char('/') && !k.modifiers.ctrl && !k.modifiers.alt)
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
        let card = area.centered(Length(58), Length(16));
        let [header, table, help] =
            Layout::vertical([Length(ButtonSize::Small.height()), Min(1), Length(1)]).areas(card);
        let [title, trigger] = Layout::horizontal([Min(1), Length(16)]).areas(header);
        let [line] = Layout::vertical([Length(1)])
            .flex(ratatui::layout::Flex::Center)
            .areas(title);
        Line::from(vec![
            " ORBIT  ".bold().fg(t.primary),
            "Release queue".into(),
        ])
        .render(line, buf);
        let mut tasks = TASKS;
        let order = match s.sort {
            Some(Command::Owner) => {
                tasks.sort_by_key(|row| row.1);
                " by owner"
            }
            Some(Command::Priority) => {
                tasks.sort_by_key(|row| row.2);
                " by priority"
            }
            _ => "",
        };
        let filter = match s.filter {
            Filter::All => "All tasks",
            Filter::Mine => "My tasks",
            Filter::Blocked => "Blocked",
        };
        let block = Block::bordered()
            .border_style(Style::default().fg(t.border))
            .title(format!(" {filter}{order} "));
        let inner = block.inner(table);
        block.render(table, buf);
        let filtered = tasks.into_iter().filter(|row| match s.filter {
            Filter::All => true,
            Filter::Mine => row.1 == "You",
            Filter::Blocked => row.3,
        });
        for (row, (task, owner, priority, blocked)) in inner.rows().zip(filtered) {
            Line::from(vec![
                format!(" P{priority}  ").fg(if priority == 1 {
                    t.warning
                } else {
                    t.muted_foreground
                }),
                format!("{task:<28}").into(),
                format!("{owner:<8}").fg(t.primary),
                if blocked {
                    "Blocked".fg(t.warning)
                } else {
                    "Ready".fg(t.accent)
                },
            ])
            .render(row, buf);
        }
        let open = s.modals.is_open("palette");
        Line::from(if open {
            " Type to filter   Up/Down choose   Enter run   Esc close"
        } else if s.sort == Some(Command::Owner) {
            " / Commands   Type 'reset' to restore the queue"
        } else {
            " / Commands   Type 'owner' to sort by owner"
        })
        .fg(t.muted_foreground)
        .render(help, buf);
        self.ratcn.render_into(buf, area, s, t, |ctx| {
            ctx.component(
                "open",
                Button::new("Commands /").on_press(|| Msg::Open),
                trigger,
            );
            if open {
                ctx.modal(
                    "palette",
                    palette(s)
                        .outer_width(38)
                        .outer_height(10)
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
    fn filter_and_sort_compose_across_modal_sessions() {
        let mut app = App::new();
        let area = Rect::new(4, 3, 58, 16);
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
        assert!(app.state.sort == Some(Command::Owner));
    }
}
