use std::collections::BTreeSet;

use ratatui::{
    buffer::Buffer,
    layout::{Constraint::*, Layout, Rect},
    style::{Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, Paragraph, Widget},
};
use ratcn::{
    Theme, Tree, TreeItem,
    runtime::{Event, EventResult, FocusState, PointerShape, Ratcn},
};

// Account numbers are stable keys, independent of the order of the rows.
const ACCOUNTS: [(u16, &str, &str, &str); 7] = [
    (1010, "Checking", "$ 48,320", "▂▃▂▅▄▃▅▆▅▇▆█"),
    (1020, "Reserve", "$ 21,800", "▁▂▂▂▃▄▄▅▆▇▇█"),
    (1200, "Receivables", "$ 12,460", "▇▆▄▃▂▆▇█▅▄▂▃"),
    (2100, "Payables", "$  6,310", "▃▅█▇▃▁▄▃▆▄▃▂"),
    (2200, "Sales tax", "$  1,904", "▃▅▇▁▄▅▆▁▃▄▅▆"),
    (4100, "Subscriptions", "$ 34,600", "▁▂▃▂▄▄▅▅▅▆▇█"),
    (4200, "Services", "$ 14,300", "▃▅▃▁▄▂▆▇▃▅█▆"),
];

fn accounts() -> [TreeItem<u16>; 3] {
    let leaf = |i: usize| {
        let (id, name, ..) = ACCOUNTS[i];
        TreeItem::new(id, name)
    };
    [
        TreeItem::new(1000, "Assets").children([
            TreeItem::new(1001, "Bank").children([leaf(0), leaf(1)]),
            leaf(2),
        ]),
        TreeItem::new(2000, "Liabilities").children([leaf(3), leaf(4)]),
        TreeItem::new(4000, "Revenue").children([leaf(5), leaf(6)]),
    ]
}

struct State {
    focus: FocusState,
    open: BTreeSet<u16>,
    cursor: u16,
    account: u16,
}
#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Cursor(u16),
    Expand(u16, bool),
    Inspect(u16),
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
                open: BTreeSet::from([1000, 1001, 2000]),
                cursor: 1010,
                account: 1010,
            },
            ratcn: Ratcn::new().focus(|s: &State| &s.focus, Msg::Focus),
        }
    }
    fn update(&mut self, msg: Msg) {
        let s = &mut self.state;
        match msg {
            Msg::Focus(f) => s.focus = f,
            Msg::Cursor(id) => s.cursor = id,
            Msg::Expand(id, open) => {
                if open {
                    s.open.insert(id);
                } else {
                    s.open.remove(&id);
                }
            }
            Msg::Inspect(id) => {
                s.cursor = id;
                s.account = id;
            }
        }
    }
}
impl demo_shared::Demo for App {
    const THEME: Theme = Theme::tokyo_night();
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
        let card = area.centered(Length(56), Length(15));
        let [title, _, body, _, help] =
            Layout::vertical([Length(1), Length(1), Min(1), Length(1), Length(1)]).areas(card);
        Line::from(vec![
            " LEDGER  ".bold().fg(t.primary),
            "Chart of accounts".into(),
        ])
        .render(title, buf);
        let (id, name, balance, trend) = ACCOUNTS
            .iter()
            .find(|row| row.0 == self.state.account)
            .expect("account");
        let [tree, detail] = if body.width >= 48 {
            Layout::horizontal([Percentage(55), Min(1)]).areas(body)
        } else {
            Layout::vertical([Min(1), Length(1)]).areas(body)
        };
        if detail.height < 7 {
            Line::from(format!("{name}  {balance}"))
                .fg(t.primary)
                .render(detail, buf);
        } else {
            let block = Block::bordered()
                .border_style(Style::default().fg(t.border))
                .title(format!(" {id} "));
            let inner = block.inner(detail);
            block.render(detail, buf);
            Paragraph::new(vec![
                Line::default(),
                Line::from(*name),
                Line::from(*balance).bold().fg(t.primary),
                Line::default(),
                Line::from(*trend).fg(t.primary),
                Line::from("Jan      Dec").fg(t.muted_foreground),
            ])
            .centered()
            .render(inner, buf);
        }
        Line::from(" Up/Down browse   Left/Right fold   Enter inspect")
            .fg(t.muted_foreground)
            .render(help, buf);
        self.ratcn.render_into(buf, area, &self.state, t, |ctx| {
            ctx.component(
                "accounts",
                Tree::new(accounts())
                    .item_focus(|s: &State| Some(s.cursor), Msg::Cursor)
                    .expanded(|s, key| s.open.contains(key), Msg::Expand)
                    .selection(|s| Some(s.account), Msg::Inspect)
                    .paint_item(|_, row| {
                        // Nerd Font icons, which the browser demo bundles.
                        let icon = match (row.branch, row.open, row.value / 1000) {
                            (true, true, _) => "\u{f07c}",  // open folder
                            (true, false, _) => "\u{f07b}", // closed folder
                            (false, _, 1) => "\u{f19c}",    // asset: bank
                            (false, _, 2) => "\u{f09d}",    // liability: card
                            _ => "\u{f201}",                // revenue: chart
                        };
                        let number = if row.branch {
                            String::new()
                        } else {
                            format!("{} ", row.value)
                        };
                        Line::from(vec![
                            Span::raw(format!("{icon} ")),
                            Span::styled(number, Style::default().add_modifier(Modifier::DIM)),
                            Span::raw(row.label.to_owned()),
                        ])
                    }),
                tree,
            );
        });
    }
}
