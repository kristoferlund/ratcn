//! The components in their states, side by side, in any theme.
//!
//! For looking rather than clicking: it shows at a glance how a theme sits on
//! the whole library, and whether two components at rest, focused, hovered,
//! disabled or invalid look like they belong together. A dash marks a state a
//! component does not have.
//!
//! The samples are the paint-only widgets with their states set by hand. A
//! Dialog has none, so the one at the end is live. ScrollArea is the page
//! itself, and Canvas is left out, since an app draws its content.
//!
//! To add a sample, add an entry to `ENTRIES` in `sheet.rs`.

mod sheet;

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
};
use ratcn::{
    Button, Dialog, ListItem, ScrollArea, Select, Theme,
    runtime::{
        Component, DeclareCtx, Event, EventResult, FocusState, KeyCode, PaintCtx, PointerShape,
        Ratcn, TabWrap,
    },
};

const SHEET: &str = "sheet";
const PICKER: &str = "theme";
/// The theme picker, the state headings, and a blank row after each.
const HEADER: u16 = 6;
/// Rows the live Dialog takes at the end of the sheet, with its name.
const DIALOG: u16 = 11;
/// Rows a `j` or an arrow key scrolls.
const STEP: u16 = 2;

/// What the sheet is painted in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Look {
    /// The theme solved from this terminal's own colors. Not offered when the
    /// terminal did not say what they are.
    Adaptive,
    /// An entry of [`Theme::presets`].
    Preset(usize),
    /// No theme at all: what a widget paints before `.themed(...)`.
    Unthemed,
}

impl Look {
    /// Every look there is, in picker order. `solved` says whether the terminal
    /// had colors to solve a theme from.
    fn all(solved: bool) -> impl Iterator<Item = Self> {
        solved
            .then_some(Self::Adaptive)
            .into_iter()
            .chain((0..Theme::presets().len()).map(Self::Preset))
            .chain([Self::Unthemed])
    }

    fn name(self) -> &'static str {
        match self {
            Self::Adaptive => "This terminal (adaptive)",
            Self::Preset(i) => Theme::presets()[i].name,
            Self::Unthemed => "Unthemed (fallback styles)",
        }
    }

    /// The look `by` places along, wrapping at the ends.
    fn step(self, by: isize, solved: bool) -> Self {
        let all: Vec<_> = Self::all(solved).collect();
        let at = all.iter().position(|look| *look == self).unwrap_or(0);
        let len = all.len();
        all[(at + len).wrapping_add_signed(by) % len]
    }
}

struct State {
    focus: FocusState,
    look: Look,
    /// The preset the host passed for the last frame because the terminal did
    /// not say what its colors are.
    fallback: Option<usize>,
    /// Whether the sheet lies on the dialog surface instead of the background.
    raised: bool,
    open: bool,
    cursor: Option<Look>,
    scroll: u16,
}

impl State {
    /// The look on screen: the chosen one, or the preset standing in for a
    /// theme there are no colors to solve.
    fn look(&self) -> Look {
        match (self.look, self.fallback) {
            (Look::Adaptive, Some(preset)) => Look::Preset(preset),
            (look, _) => look,
        }
    }
}

#[derive(Clone)]
enum Msg {
    Focus(FocusState),
    Look(Look),
    Raise,
    Open(bool),
    Cursor(Look),
    Scroll(u16),
    /// The Dialog's buttons are there to look at.
    Nothing,
}

pub struct App {
    state: State,
    ratcn: Ratcn<State, Msg>,
    /// Rows the viewport shows and the furthest it scrolls, from the last draw.
    page: u16,
    max_scroll: u16,
}

impl App {
    pub fn new() -> Self {
        Self {
            state: State {
                // Unset, focus would start on the Dialog and scroll down to it.
                focus: FocusState::intent([PICKER]),
                look: Look::Adaptive,
                fallback: None,
                raised: false,
                open: false,
                cursor: None,
                scroll: 0,
            },
            ratcn: Ratcn::new()
                .focus(|s: &State| &s.focus, Msg::Focus)
                .tab_wrap(TabWrap::Wrap),
            page: 0,
            max_scroll: 0,
        }
    }

    fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Focus(focus) => self.state.focus = focus,
            Msg::Look(look) => {
                self.state.look = look;
                self.state.open = false;
            }
            Msg::Raise => self.state.raised = !self.state.raised,
            Msg::Open(open) => {
                self.state.open = open;
                self.state.cursor = Some(self.state.look());
                self.state.focus = FocusState::intent([PICKER]);
            }
            Msg::Cursor(look) => self.state.cursor = Some(look),
            Msg::Scroll(row) => self.state.scroll = row,
            Msg::Nothing => {}
        }
    }

    fn shortcut(&self, code: KeyCode) -> Option<Msg> {
        let (look, scroll) = (self.state.look(), self.state.scroll);
        let solved = self.state.fallback.is_none();
        let to = match code {
            KeyCode::Left | KeyCode::Char('h') => return Some(Msg::Look(look.step(-1, solved))),
            KeyCode::Right | KeyCode::Char('l') => return Some(Msg::Look(look.step(1, solved))),
            KeyCode::Char('t') => return Some(Msg::Open(true)),
            // Without a theme there is no dialog surface.
            KeyCode::Char('d') if look != Look::Unthemed => return Some(Msg::Raise),
            KeyCode::Up | KeyCode::Char('k') => scroll.saturating_sub(STEP),
            KeyCode::Down | KeyCode::Char('j') => scroll.saturating_add(STEP),
            KeyCode::PageUp => scroll.saturating_sub(self.page),
            KeyCode::PageDown => scroll.saturating_add(self.page),
            KeyCode::Home => 0,
            KeyCode::End => self.max_scroll,
            _ => return None,
        };
        Some(Msg::Scroll(to.min(self.max_scroll)))
    }
}

impl demo_shared::Demo for App {
    /// The first look is the theme solved from the terminal's own colors.
    const ADAPTIVE: bool = true;

    fn handle_event(&mut self, event: Event) -> bool {
        // The closed picker would open on the arrow keys, so the sheet's own
        // keys go first. While it is open they are the picker's.
        if !self.state.open
            && let Event::Key(key) = &event
            && !key.modifiers.any()
            && let Some(msg) = self.shortcut(key.code)
        {
            self.update(msg);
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

    fn draw(&mut self, buffer: &mut Buffer, area: Rect, adaptive: &Theme) {
        self.state.fallback = Theme::presets().iter().position(|theme| theme == adaptive);
        let (look, solved) = (self.state.look(), self.state.fallback.is_none());
        let theme = match look {
            // Unthemed samples still need a picker that reads around them.
            Look::Adaptive | Look::Unthemed => *adaptive,
            Look::Preset(i) => Theme::presets()[i],
        };
        let background = if look == Look::Unthemed {
            Color::Reset
        } else if self.state.raised {
            theme.surface
        } else {
            theme.background
        };
        buffer.set_style(area, Style::new().bg(background).fg(theme.foreground));

        let [header, body] =
            Layout::vertical([Constraint::Length(HEADER), Constraint::Fill(1)]).areas(area);
        if look == Look::Unthemed {
            // The header is themed, so it brings the background it reads on.
            buffer.set_style(header, Style::new().bg(theme.background));
        }
        let header = Rect {
            x: header.x + 1,
            width: header.width.saturating_sub(2),
            ..header
        };
        let body = Rect {
            x: body.x + 1,
            width: body.width.saturating_sub(1),
            ..body
        };
        self.page = body.height.saturating_sub(STEP).max(1);
        paint_header(header, buffer, &theme);

        self.ratcn
            .render_into(buffer, area, &self.state, &theme, |ctx| {
                let sheet = sheet::height();
                let scroll = ScrollArea::new(sheet + DIALOG)
                    .scroll(|s: &State| s.scroll, Msg::Scroll)
                    .content(move |ctx| {
                        let content = ctx.area();
                        let area = Rect {
                            height: sheet,
                            ..content
                        };
                        ctx.component("states", Sheet { look }, area);
                        let area = Rect {
                            y: content.y + sheet + 1,
                            height: DIALOG - 2,
                            width: content.width.min(52),
                            ..content
                        };
                        ctx.component("dialog", dialog(look), area);
                    });
                ctx.component(SHEET, scroll, body);

                let picker =
                    Select::new(Look::all(solved).map(|look| ListItem::new(look, look.name())))
                        .title("Theme")
                        .open(|s: &State| s.open, Msg::Open)
                        .item_focus(|s: &State| s.cursor, Msg::Cursor)
                        .selection(|s: &State| Some(s.look()), Msg::Look)
                        .max_visible_items(12);
                let area = Rect {
                    width: header.width.min(34),
                    height: picker.height().min(header.height),
                    ..header
                };
                ctx.component(PICKER, picker, area);
            });
        if let Some(info) = self.ratcn.scroll_info(&[SHEET.into()]) {
            self.max_scroll = info.max_offset;
            // Focus moving to the Dialog scrolls too, and without a message. The
            // area holds that view until it is declared with an offset that
            // moved, so declare it again or Home, back to the old offset, would
            // change nothing.
            if self.state.scroll != info.offset {
                self.state.scroll = info.offset;
                self.draw(buffer, area, adaptive);
            }
        }
    }
}

/// The key hints and the headings that stay put while the sheet scrolls.
fn paint_header(area: Rect, buffer: &mut Buffer, theme: &Theme) {
    let muted = Style::new().fg(theme.muted_foreground);
    let hints = [
        "←/→ or t theme   ↑/↓ scroll",
        "PgUp/PgDn page   d on a dialog",
    ];
    for (hint, y) in hints.into_iter().zip(area.y + 1..area.bottom()) {
        let x = area.x + 36;
        let width = usize::from(area.right().saturating_sub(x));
        if width > 0 {
            buffer.set_stringn(x, y, hint, width, muted);
        }
    }
    let row = Rect {
        y: area.y + HEADER - 2,
        height: 1,
        ..area
    };
    if row.bottom() > area.bottom() {
        return;
    }
    let heading = Style::new()
        .fg(theme.foreground)
        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    for (state, cell) in sheet::State::ALL.into_iter().zip(sheet::cells(row, 5)) {
        buffer.set_stringn(
            cell.x,
            cell.y,
            state.label(),
            usize::from(cell.width),
            heading,
        );
    }
}

/// A Dialog has no paint-only widget, so this one is live. That also means it
/// always has a theme, which the unthemed look has to say.
fn dialog(look: Look) -> Dialog<State, Msg> {
    Dialog::new()
        .title("Dialog")
        .description(if look == Look::Unthemed {
            "Never unthemed: a Dialog always has a theme."
        } else {
            "The one live sample: Tab reaches its buttons."
        })
        .action(
            "cancel",
            Button::new("Cancel").secondary().on_press(|| Msg::Nothing),
        )
        .action("save", Button::new("Save").on_press(|| Msg::Nothing))
        .action("off", Button::new("Disabled").secondary().disabled(true))
}

struct Sheet {
    look: Look,
}

impl Component<State, Msg> for Sheet {
    fn declare(&mut self, _: &mut DeclareCtx<'_, State, Msg>) {}

    fn paint(&mut self, ctx: &mut PaintCtx<'_, State>) {
        let theme = (self.look != Look::Unthemed).then_some(*ctx.theme);
        ctx.with_buffer(ctx.area(), |area, buffer| {
            sheet::paint(area, buffer, theme.as_ref());
        });
    }
}

#[cfg(test)]
mod tests {
    use demo_shared::Demo;
    use ratcn::runtime::{KeyEvent, MouseEvent, MouseKind};

    use super::*;

    /// A theme no preset is, as one solved from a terminal.
    fn solved() -> Theme {
        Theme::adaptive(Color::Rgb(20, 20, 30), Color::Rgb(220, 220, 230), None)
    }

    fn draw_with(app: &mut App, width: u16, height: u16, theme: &Theme) -> Vec<String> {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        app.draw(&mut buffer, area, theme);
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    fn draw(app: &mut App, width: u16, height: u16) -> Vec<String> {
        draw_with(app, width, height, &solved())
    }

    fn press(app: &mut App, code: KeyCode) {
        app.handle_event(code.into());
    }

    /// Any terminal and any theme: nothing panics, however little fits.
    #[test]
    fn every_look_paints_at_every_size() {
        for look in Look::all(true) {
            for (width, height) in [(1, 1), (10, 4), (40, 12), (80, 24), (250, 60)] {
                let mut app = App::new();
                app.state.look = look;
                draw(&mut app, width, height);
                press(&mut app, KeyCode::End);
                draw(&mut app, width, height);
            }
        }
    }

    #[test]
    fn end_reaches_the_dialog_and_home_returns() {
        let mut app = App::new();
        assert!(
            draw(&mut app, 80, 24)
                .iter()
                .any(|row| row.contains("Button"))
        );
        press(&mut app, KeyCode::End);
        let end = draw(&mut app, 80, 24);
        assert!(end.iter().any(|row| row.contains("Save")), "{end:#?}");
        assert!(end[4].contains("Disabled"), "the headings stay put");
        press(&mut app, KeyCode::Home);
        assert_eq!(app.state.scroll, 0);
    }

    #[test]
    fn d_lays_the_sheet_on_the_dialog_surface_and_back() {
        let theme = solved();
        let area = Rect::new(0, 0, 80, 24);
        let mut app = App::new();
        for expected in [theme.background, theme.surface, theme.background] {
            let mut buffer = Buffer::empty(area);
            app.draw(&mut buffer, area, &theme);
            assert_eq!(buffer[(0, 23)].bg, expected);
            press(&mut app, KeyCode::Char('d'));
        }
    }

    #[test]
    fn the_dropdown_and_the_arrows_both_change_the_theme() {
        let mut app = App::new();
        draw(&mut app, 80, 24);
        press(&mut app, KeyCode::Char('t'));
        draw(&mut app, 80, 24);
        press(&mut app, KeyCode::Down);
        draw(&mut app, 80, 24);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.state.look, Look::Preset(0));
        assert!(!app.state.open);
        press(&mut app, KeyCode::Left);
        press(&mut app, KeyCode::Left);
        assert_eq!(app.state.look, Look::Unthemed);
        assert_eq!(app.state.scroll, 0, "the picker's arrows do not scroll");
    }

    /// Focus reveals the Dialog without a message, and the sheet's own keys go
    /// on from what is on screen.
    #[test]
    fn tab_reaches_the_dialog_and_scrolling_goes_on_from_there() {
        for (key, moved) in [
            (KeyCode::Up, true),
            (KeyCode::Down, false),
            (KeyCode::Home, true),
        ] {
            let mut app = App::new();
            draw(&mut app, 80, 24);
            press(&mut app, KeyCode::Tab);
            let revealed = draw(&mut app, 80, 24);
            assert!(
                revealed.iter().any(|row| row.contains("Cancel")),
                "{revealed:#?}"
            );
            let offset = app.state.scroll;
            assert!(offset > 0);

            press(&mut app, key);
            let shown = draw(&mut app, 80, 24);
            let expected = match key {
                KeyCode::Up => offset - STEP,
                KeyCode::Down => (offset + STEP).min(app.max_scroll),
                _ => 0,
            };
            assert_eq!(app.state.scroll, expected, "{key:?}");
            if moved {
                assert_ne!(shown, revealed, "{key:?} left the view where it was");
            }
        }
    }

    /// A live list shows its cursor row under the pointer as well as in focus,
    /// so a hovered sample without one would show a state nobody sees.
    #[test]
    fn a_hovered_list_sample_looks_like_a_hovered_list() {
        let theme = solved();
        let area = Rect::new(0, 0, 20, 4);
        let list = || {
            ratcn::List::new(["Ada", "Grace"].map(|name| ListItem::new(name, name)))
                .item_focus(|_: &()| Some("Grace"), |_, _| ())
                .selection(|_: &()| Some("Ada"), |_| ())
        };
        let mut ratcn = Ratcn::<(), ()>::new();
        let mut live = Buffer::empty(area);
        ratcn.render_into(&mut live, area, &(), &theme, |ctx| {
            ctx.component("list", list(), area);
        });
        let moved = MouseEvent {
            kind: MouseKind::Moved,
            column: 2,
            row: 3,
            modifiers: ratcn::runtime::Modifiers::NONE,
        };
        ratcn.handle_event(Event::Mouse(moved), &());
        ratcn.render_into(&mut live, area, &(), &theme, |ctx| {
            ctx.component("list", list(), area);
        });

        let sheet = Rect::new(0, 0, 80, sheet::height());
        let mut sample = Buffer::empty(sheet);
        sheet::paint(sheet, &mut sample, Some(&theme));
        let top = (0..sheet.height)
            .find(|y| {
                (0..4)
                    .map(|x| sample[(x, *y)].symbol())
                    .eq(["L", "i", "s", "t"])
            })
            .expect("the sheet has a list");
        let hovered = 2 * sheet.width / 5;
        for row in [1, 2] {
            assert_eq!(
                sample[(hovered, top + 1 + row)].bg,
                live[(0, row)].bg,
                "row {row}"
            );
        }
    }

    /// A terminal that does not answer gets a preset from the host. Offering that
    /// one as "This terminal" too would be untrue.
    #[test]
    fn without_terminal_colors_the_adaptive_look_is_not_offered() {
        let mut app = App::new();
        let shown = draw_with(&mut app, 80, 24, &App::THEME);
        assert_eq!(app.state.look(), Look::Preset(0));
        assert!(shown[1].contains("Default"), "{shown:#?}");
        press(&mut app, KeyCode::Left);
        assert_eq!(app.state.look, Look::Unthemed);
        press(&mut app, KeyCode::Right);
        assert_eq!(app.state.look, Look::Preset(0));

        // One that answers late is followed, unless a theme was chosen.
        let mut app = App::new();
        draw_with(&mut app, 80, 24, &App::THEME);
        draw(&mut app, 80, 24);
        assert_eq!(app.state.look(), Look::Adaptive);
    }

    #[test]
    fn a_key_held_with_a_modifier_is_not_a_shortcut() {
        let mut app = App::new();
        draw(&mut app, 80, 24);
        let mut key = KeyEvent::new(KeyCode::Char('d'));
        key.modifiers.ctrl = true;
        app.handle_event(Event::Key(key));
        assert!(!app.state.raised);
    }
}
