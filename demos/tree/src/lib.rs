use std::collections::BTreeSet;

use ratatui::{
    buffer::Buffer,
    layout::{Constraint::*, Layout, Rect},
    style::{Style, Stylize},
    text::Line,
    widgets::Widget,
};
use ratcn::{
    Theme, Tree, TreeItem,
    runtime::{Event, EventResult, FocusState, PointerShape, Ratcn},
};

// Each item's value is its path, a stable key that does not depend on which
// folders are open.
fn files() -> [TreeItem<&'static str>; 4] {
    let file = |path: &'static str| TreeItem::new(path, path.rsplit('/').next().unwrap_or(path));
    [
        TreeItem::new("src", "src").children([
            TreeItem::new("src/components", "components").children([
                file("src/components/button.rs"),
                file("src/components/list.rs"),
                file("src/components/tree.rs"),
            ]),
            file("src/lib.rs"),
            file("src/theme.rs"),
        ]),
        TreeItem::new("docs", "docs").children([file("docs/intro.md"), file("docs/tree.md")]),
        file("Cargo.toml"),
        file("README.md"),
    ]
}

// Nerd Font icons, which the browser demo bundles.
fn icon(path: &str, branch: bool, open: bool) -> &'static str {
    match (branch, open) {
        (true, true) => "\u{f07c}",  // open folder
        (true, false) => "\u{f07b}", // closed folder
        _ if path.ends_with(".rs") => "\u{e7a8}",
        _ if path.ends_with(".md") => "\u{f48a}",
        _ => "\u{f013}", // config
    }
}

struct State {
    focus: FocusState,
    open: BTreeSet<&'static str>,
    cursor: &'static str,
    selected: Option<&'static str>,
}
#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Cursor(&'static str),
    Expand(&'static str, bool),
    Select(&'static str),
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
                open: BTreeSet::from(["src", "src/components"]),
                cursor: "src/components/tree.rs",
                selected: None,
            },
            ratcn: Ratcn::new().focus(|s: &State| &s.focus, Msg::Focus),
        }
    }
    fn update(&mut self, msg: Msg) {
        let s = &mut self.state;
        match msg {
            Msg::Focus(f) => s.focus = f,
            Msg::Cursor(path) => s.cursor = path,
            Msg::Expand(path, true) => {
                s.open.insert(path);
            }
            Msg::Expand(path, false) => {
                s.open.remove(path);
            }
            Msg::Select(path) => {
                s.cursor = path;
                s.selected = Some(path);
            }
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
        buf.set_style(area, Style::default().bg(t.background).fg(t.foreground));
        let [tree, selected, help] = Layout::vertical([Length(12), Length(1), Length(1)])
            .spacing(1)
            .areas(area.centered(Length(48), Length(16)));
        Line::from(format!("Opened: {}", self.state.selected.unwrap_or("None")))
            .fg(t.muted_foreground)
            .render(selected, buf);
        Line::from("Up/Down browse   Left/Right fold   Enter open")
            .fg(t.muted_foreground)
            .render(help, buf);
        self.ratcn.render_into(buf, area, &self.state, t, |ctx| {
            ctx.component(
                "files",
                Tree::new(files())
                    .item_focus(|s: &State| Some(s.cursor), Msg::Cursor)
                    .expanded(|s, path| s.open.contains(path), Msg::Expand)
                    .selection(|s| s.selected, Msg::Select)
                    .paint_item(|_, row| {
                        format!("{} {}", icon(row.value, row.branch, row.open), row.label)
                    }),
                tree,
            );
        });
    }
}
