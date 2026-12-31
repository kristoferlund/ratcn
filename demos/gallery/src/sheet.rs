//! The sheet itself: one entry per component, one cell per state.
//!
//! Everything here is painted with the components' paint-only widgets, whose
//! states are plain arguments, so a row can show all of them at once.

use std::time::Duration;

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Rect},
    style::{Color, Modifier, Style},
    text::Text,
    widgets::{Bar, Row, StatefulWidget, TableState, Widget},
};
use ratcn::{
    BarChartWidget, ButtonSize, ButtonVariant, ButtonWidget, CheckboxWidget, CommandPaletteItem,
    CommandPaletteWidget, CycleWidget, InputState, InputWidget, ListWidget, MenuItem, MenuWidget,
    ProgressWidget, SelectWidget, SliderWidget, TableWidget, TabsSize, TabsWidget, TextAreaState,
    TextAreaWidget, Theme, Toast, ToastEntry, ToastKind, ToastPosition, ToasterWidget,
    TooltipWidget, TreeItem, TreeWidget,
};

/// The interaction state a cell shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Rest,
    Focused,
    Hovered,
    Disabled,
    Invalid,
}

impl State {
    pub const ALL: [Self; 5] = [
        Self::Rest,
        Self::Focused,
        Self::Hovered,
        Self::Disabled,
        Self::Invalid,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rest => "Rest",
            Self::Focused => "Focused",
            Self::Hovered => "Hovered",
            Self::Disabled => "Disabled",
            Self::Invalid => "Invalid",
        }
    }
}

/// Where and how one sample paints.
struct Cell<'a> {
    state: State,
    /// The cell's position in its row, for rows that vary something else.
    index: usize,
    area: Rect,
    buf: &'a mut Buffer,
    /// `None` paints the unthemed fallback style.
    theme: Option<&'a Theme>,
}

enum Columns {
    /// One cell per state. The bool says whether the component can be invalid.
    States { invalid: bool },
    /// One captioned cell per variation.
    Captions(&'static [&'static str]),
}

struct Entry {
    name: &'static str,
    height: u16,
    columns: Columns,
    paint: fn(&mut Cell<'_>),
}

/// Rows around an entry: its name above, a blank below.
const CHROME: u16 = 2;
const GAP: u16 = 1;
/// Past this a cell only gets emptier.
const MAX_CELL: u16 = 32;

/// The cells of `area` split in `count`, all on one grid.
pub fn cells(area: Rect, count: u16) -> impl Iterator<Item = Rect> {
    let width = (area.width / count).min(MAX_CELL * 5 / count);
    (0..count).map(move |i| Rect {
        x: area.x + i * width,
        width: width.saturating_sub(GAP),
        ..area
    })
}

/// Rows the whole sheet takes.
pub fn height() -> u16 {
    ENTRIES.iter().map(Entry::rows).sum()
}

/// Paint every entry. `area` is the whole sheet.
pub fn paint(area: Rect, buf: &mut Buffer, theme: Option<&Theme>) {
    let (name, muted) = match theme {
        Some(theme) => (theme.foreground, theme.muted_foreground),
        None => (Color::Reset, Color::DarkGray),
    };
    let name = Style::new().fg(name).add_modifier(Modifier::BOLD);
    let muted = Style::new().fg(muted);
    let mut y = area.y;
    for entry in ENTRIES {
        buf.set_stringn(area.x, y, entry.name, usize::from(area.width), name);
        let mut row = Rect {
            y: y + 1,
            height: entry.height,
            ..area
        };
        y += entry.rows();
        match entry.columns {
            Columns::States { invalid } => {
                for (index, (state, area)) in State::ALL.into_iter().zip(cells(row, 5)).enumerate()
                {
                    if state == State::Invalid && !invalid {
                        buf.set_string(area.x, area.y, "–", muted);
                        continue;
                    }
                    (entry.paint)(&mut Cell {
                        state,
                        index,
                        area,
                        buf,
                        theme,
                    });
                }
            }
            Columns::Captions(captions) => {
                let count = u16::try_from(captions.len()).unwrap_or(1);
                for (caption, area) in captions.iter().zip(cells(row, count)) {
                    buf.set_stringn(area.x, area.y, caption, usize::from(area.width), muted);
                }
                row.y += 1;
                for (index, area) in cells(row, count).enumerate() {
                    (entry.paint)(&mut Cell {
                        state: State::Rest,
                        index,
                        area,
                        buf,
                        theme,
                    });
                }
            }
        }
    }
}

impl Entry {
    const fn states(name: &'static str, height: u16, paint: fn(&mut Cell<'_>)) -> Self {
        Self {
            name,
            height,
            columns: Columns::States { invalid: false },
            paint,
        }
    }

    const fn with_invalid(mut self) -> Self {
        self.columns = Columns::States { invalid: true };
        self
    }

    const fn captions(
        name: &'static str,
        height: u16,
        captions: &'static [&'static str],
        paint: fn(&mut Cell<'_>),
    ) -> Self {
        Self {
            name,
            height,
            columns: Columns::Captions(captions),
            paint,
        }
    }

    const fn rows(&self) -> u16 {
        let caption = matches!(self.columns, Columns::Captions(_)) as u16;
        self.height + caption + CHROME
    }
}

/// `widget` in the cell's theme, or left in its unthemed fallback style.
macro_rules! themed {
    ($cell:expr, $widget:expr) => {
        match $cell.theme {
            Some(theme) => $widget.themed(theme),
            None => $widget,
        }
    };
}

/// `widget` in the cell's theme and state.
macro_rules! styled {
    ($cell:expr, $widget:expr) => {
        themed!($cell, $widget)
            .focused($cell.state == State::Focused)
            .hovered($cell.state == State::Hovered)
            .disabled($cell.state == State::Disabled)
    };
}

/// As `styled!`, for a component that shows its cursor row under the pointer as
/// well as in focus.
macro_rules! with_cursor {
    ($cell:expr, $widget:expr) => {
        styled!($cell, $widget).focused(matches!($cell.state, State::Focused | State::Hovered))
    };
}

const ENTRIES: &[Entry] = &[
    Entry::states("Button", 1, |c| button(c, ButtonVariant::Default)),
    Entry::states("Button, secondary", 1, |c| {
        button(c, ButtonVariant::Secondary);
    }),
    Entry::states("Button, destructive", 1, |c| {
        button(c, ButtonVariant::Destructive);
    }),
    Entry::states("Button, outline", 1, |c| button(c, ButtonVariant::Outline)),
    Entry::states("Button, ghost", 1, |c| button(c, ButtonVariant::Ghost)),
    Entry::states("Button, large", 3, |c| {
        large_button(c, ButtonVariant::Default);
    }),
    Entry::states("Button, large outline", 3, |c| {
        large_button(c, ButtonVariant::Outline);
    }),
    Entry::states("Tabs", 1, |c| tabs(c, TabsSize::Small)),
    Entry::states("Tabs, large", 3, |c| tabs(c, TabsSize::Large)),
    Entry::states("Input", 1, |c| input(c, "Ada", None)).with_invalid(),
    Entry::states("Input, placeholder", 1, |c| input(c, "", None)).with_invalid(),
    Entry::states("Input, titled", 3, |c| input(c, "Ada", Some("Name"))).with_invalid(),
    Entry::states("Select", 1, |c| select(c, Some("Ada"), None)).with_invalid(),
    Entry::states("Select, placeholder", 1, |c| select(c, None, None)).with_invalid(),
    Entry::states("Select, titled", 3, |c| {
        select(c, Some("Ada"), Some("Name"))
    })
    .with_invalid(),
    Entry::states("TextArea, titled", 4, |c| {
        let text = TextAreaState::new("Ada\nLovelace");
        let widget = TextAreaWidget::new(&text)
            .title("Name")
            .invalid(c.state == State::Invalid);
        styled!(c, widget).render(c.area, c.buf);
    })
    .with_invalid(),
    Entry::states("Checkbox", 2, |c| {
        for (row, checked) in c.area.rows().zip([true, false]) {
            let label = if checked { "Checked" } else { "Unchecked" };
            let widget = CheckboxWidget::new(label, checked).invalid(c.state == State::Invalid);
            styled!(c, widget).render(row, c.buf);
        }
    })
    .with_invalid(),
    Entry::states("Cycle", 1, |c| {
        styled!(c, CycleWidget::new("Medium")).render(c.area, c.buf);
    }),
    Entry::states("Menu", 1, |c| {
        let items = menu_items();
        styled!(c, MenuWidget::new("Actions", &items)).render(c.area, c.buf);
    }),
    Entry::states("Slider", 1, |c| {
        styled!(c, SliderWidget::new(0..=10, 6)).render(c.area, c.buf);
    }),
    Entry::states("List, last row disabled", 4, |c| {
        let rows = ["● Ada", "○ Grace", "○ Edsger", "○ Alan"].map(Text::from);
        let widget = ListWidget::new(&rows)
            .selected_items(&[0])
            .focused_item(Some(1))
            .disabled_items(&[false, false, false, true]);
        with_cursor!(c, widget).render(c.area, c.buf);
    }),
    Entry::states("Tree, last row disabled", 4, |c| {
        let items = [
            TreeItem::new(1, "src")
                .children([TreeItem::new(2, "lib.rs"), TreeItem::new(3, "ui.rs")]),
            TreeItem::new(4, "target").disabled(true),
        ];
        let widget = TreeWidget::new(&items, |_| true)
            .selected_item(Some(&2))
            .focused_item(Some(&3));
        with_cursor!(c, widget).render(c.area, c.buf);
    }),
    Entry::states("Table", 4, |c| {
        let rows = [["Ada", "36"], ["Grace", "85"], ["Edsger", "72"]].map(Row::new);
        let widget = TableWidget::new(rows, [Constraint::Fill(1), Constraint::Length(3)])
            .header(Row::new(["Name", "Age"]));
        let mut state = TableState::new().with_selected(1);
        StatefulWidget::render(
            with_cursor!(c, widget).into_inner(),
            c.area,
            c.buf,
            &mut state,
        );
    }),
    Entry::states("CommandPalette, last command disabled", 8, |c| {
        let query = InputState::default();
        let items = [
            CommandPaletteItem::heading("File"),
            CommandPaletteItem::new(1, "Open"),
            CommandPaletteItem::new(2, "Save"),
            CommandPaletteItem::new(3, "Close").disabled(true),
        ];
        let widget = CommandPaletteWidget::new(&items, &query)
            .placeholder("Search")
            .focused_item(Some(&2));
        styled!(c, widget).render(c.area, c.buf);
    }),
    Entry::captions(
        "Open panels",
        9,
        &["Select", "Select, titled", "Menu"],
        |c| {
            if c.index == 2 {
                let items = menu_items();
                let widget = MenuWidget::new("Actions", &items)
                    .open(true)
                    .focused_item(Some(&2));
                themed!(c, widget).focused(true).render(c.area, c.buf);
                return;
            }
            let mut widget = SelectWidget::new(Some("Ada"))
                .options(&["Ada", "Grace", "Edsger", "Alan"])
                .selected_item(Some(0))
                .focused_item(Some(1))
                .disabled_items(&[false, false, false, true])
                .open(true);
            if c.index == 1 {
                widget = widget.title("Name");
            }
            themed!(c, widget).focused(true).render(c.area, c.buf);
        },
    ),
    Entry::captions("Progress", 2, &["Empty", "Part", "Full"], |c| {
        let ratio = [0.0, 0.6, 1.0][c.index];
        let widget = ProgressWidget::new(ratio).label("Copying").show_value(true);
        themed!(c, widget).render(c.area, c.buf);
    }),
    Entry::captions("Tooltip", 3, &["Bubble"], |c| {
        let widget = themed!(c, TooltipWidget::new("Saves the file"));
        let area = Rect {
            width: widget.width().min(c.area.width),
            ..c.area
        };
        widget.render(area, c.buf);
    }),
    Entry::captions("Toast", 4, &["Default", "Success", "Error"], |c| {
        let kinds = [ToastKind::Default, ToastKind::Success, ToastKind::Error];
        toast(c, kinds[c.index]);
    }),
    Entry::captions("Toast", 4, &["Warning", "Info", "Loading"], |c| {
        let kinds = [ToastKind::Warning, ToastKind::Info, ToastKind::Loading];
        toast(c, kinds[c.index]);
    }),
    Entry::captions("BarChart", 6, &["Vertical", "Horizontal"], |c| {
        let bars = [("Mon", 4), ("Tue", 9), ("Wed", 6)]
            .map(|(day, value)| Bar::default().label(day).value(value));
        let widget = if c.index == 0 {
            BarChartWidget::new(bars).bar_width(5)
        } else {
            BarChartWidget::horizontal(bars).bar_width(1)
        };
        themed!(c, widget).render(c.area, c.buf);
    }),
];

fn button(c: &mut Cell<'_>, variant: ButtonVariant) {
    sized_button(c, variant, ButtonSize::Small);
}

fn large_button(c: &mut Cell<'_>, variant: ButtonVariant) {
    sized_button(c, variant, ButtonSize::Large);
}

fn sized_button(c: &mut Cell<'_>, variant: ButtonVariant, size: ButtonSize) {
    let widget = styled!(c, ButtonWidget::new("Save").variant(variant).size(size));
    let area = Rect {
        width: widget.width().min(c.area.width),
        ..c.area
    };
    widget.render(area, c.buf);
}

fn tabs(c: &mut Cell<'_>, size: TabsSize) {
    let widget = TabsWidget::new(&["A", "B"])
        .size(size)
        .selected_item(Some(0))
        .focused_item((c.state == State::Focused).then_some(1))
        .hovered_item((c.state == State::Hovered).then_some(1))
        .focused(c.state == State::Focused)
        .disabled(c.state == State::Disabled);
    themed!(c, widget).render(c.area, c.buf);
}

fn input(c: &mut Cell<'_>, value: &str, title: Option<&str>) {
    let value = InputState::new(value);
    let mut widget = InputWidget::new(&value)
        .placeholder("Your name")
        .invalid(c.state == State::Invalid);
    if let Some(title) = title {
        widget = widget.title(title);
    }
    styled!(c, widget).render(c.area, c.buf);
}

fn select(c: &mut Cell<'_>, value: Option<&str>, title: Option<&str>) {
    let mut widget = SelectWidget::new(value)
        .placeholder("Your name")
        .invalid(c.state == State::Invalid);
    if let Some(title) = title {
        widget = widget.title(title);
    }
    styled!(c, widget).render(c.area, c.buf);
}

fn toast(c: &mut Cell<'_>, kind: ToastKind) {
    let entries = [ToastEntry::new(
        Toast::new("Report")
            .with_kind(kind)
            .with_description("Ready"),
        Duration::ZERO,
    )];
    let widget = ToasterWidget::from_entries(&entries, Duration::ZERO)
        .position(ToastPosition::TopLeft)
        .toast_width(c.area.width)
        .inset(0, 0);
    themed!(c, widget).render(c.area, c.buf);
}

fn menu_items() -> [MenuItem<u8>; 5] {
    [
        MenuItem::new(1, "Open"),
        MenuItem::new(2, "Wrap").checked(true),
        MenuItem::new(3, "Print").disabled(true),
        MenuItem::separator(),
        MenuItem::new(4, "Delete").destructive(true),
    ]
}
