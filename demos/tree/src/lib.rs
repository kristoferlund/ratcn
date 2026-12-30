//! A file browser: folders fold and unfold, and the opened file stays selected.
//!
//! `item_focus` is the cursor, `selection` the opened file, and `expanded` the
//! set of open folders, all keyed by path, so folding a folder keeps the
//! expansion inside it. Fold `src` while a file in it is open: the folder
//! stands in for the hidden cursor, and opening it again shows the file still
//! selected. `paint_item` adds icons in the terminal and marks folders with
//! a trailing slash in the browser.

use std::collections::BTreeSet;

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::Style,
    widgets::Paragraph,
};
use ratcn::{
    Theme, Tree, TreeItem,
    runtime::{Event, EventResult, FocusState, PointerShape, Ratcn, TabWrap},
};

const TREE_WIDTH: u16 = 48;
const TREE_HEIGHT: u16 = 12;
const CONTENT_HEIGHT: u16 = TREE_HEIGHT + 4;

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

// In a terminal without a Nerd Font, use the browser fallback below.
fn icon(path: &str, branch: bool, open: bool) -> &'static str {
    match (branch, open) {
        (true, true) => "\u{f07c}",  // open folder
        (true, false) => "\u{f07b}", // closed folder
        _ if path.ends_with(".rs") => "\u{e7a8}",
        _ if path.ends_with(".md") => "\u{f48a}",
        _ => "\u{f013}", // config
    }
}

struct AppState {
    focus: FocusState,
    open_folders: BTreeSet<&'static str>,
    focused_file: Option<&'static str>,
    opened_file: Option<&'static str>,
}

impl AppState {
    fn update(&mut self, msg: Msg) {
        match msg {
            Msg::FocusChanged(focus) => self.focus = focus,
            Msg::FileFocusChanged(path) => self.focused_file = Some(path),
            Msg::FolderToggled(path, true) => {
                self.open_folders.insert(path);
            }
            Msg::FolderToggled(path, false) => {
                self.open_folders.remove(path);
            }
            Msg::FileOpened(path) => {
                // A click can open without a preceding move, so keep the
                // cursor with the row the user acted on.
                self.focused_file = Some(path);
                self.opened_file = Some(path);
            }
        }
    }
}

enum Msg {
    FocusChanged(FocusState),
    FileFocusChanged(&'static str),
    FolderToggled(&'static str, bool),
    FileOpened(&'static str),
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
                open_folders: BTreeSet::from(["src", "src/components"]),
                focused_file: Some("src/components/tree.rs"),
                opened_file: None,
            },
            ratcn: Ratcn::new()
                .focus(|state: &AppState| &state.focus, Msg::FocusChanged)
                .tab_wrap(TabWrap::Wrap),
        }
    }
}

impl demo_shared::Demo for App {
    fn handle_event(&mut self, event: Event) -> bool {
        match self.ratcn.handle_event(event, &self.state) {
            EventResult::Emit(msg) => {
                self.state.update(msg);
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
            let muted = ctx.theme.muted_foreground;
            let tree = Tree::new(files())
                .item_focus(|state: &AppState| state.focused_file, Msg::FileFocusChanged)
                .expanded(
                    |state: &AppState, path| state.open_folders.contains(path),
                    Msg::FolderToggled,
                )
                .selection(|state: &AppState| state.opened_file, Msg::FileOpened)
                .paint_item(|_, row| {
                    // The WebGL glyph atlas lacks Nerd Font icons.
                    if cfg!(target_arch = "wasm32") {
                        format!("{}{}", row.label, if row.branch { "/" } else { "" })
                    } else {
                        format!("{} {}", icon(row.value, row.branch, row.open), row.label)
                    }
                });
            let content_area = area.centered(
                Constraint::Length(TREE_WIDTH),
                Constraint::Length(CONTENT_HEIGHT),
            );
            let [tree_area, opened_area, help_area] = content_area.layout(
                &Layout::vertical([
                    Constraint::Length(TREE_HEIGHT),
                    Constraint::Length(1),
                    Constraint::Length(1),
                ])
                .spacing(1),
            );

            ctx.component("files", tree, tree_area);

            let opened = format!("Opened: {}", state.opened_file.unwrap_or("None"));
            ctx.paint_widget(
                Paragraph::new(opened).style(Style::default().fg(muted)),
                opened_area,
            );
            ctx.paint_widget(
                Paragraph::new("Up/Down browse   Left/Right fold   Enter open")
                    .style(Style::default().fg(muted)),
                help_area,
            );
        });
    }
}
