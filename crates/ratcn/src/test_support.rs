//! Fixtures the crate's own tests share: a terminal-backed driver and the
//! event constructors that go with it.

use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::{Buffer, Cell},
    layout::Rect,
};

use crate::runtime::{
    DeclareCtx, Event, EventResult, KeyCode, KeyEvent, Modifiers, MouseEvent, MouseKind, Ratcn,
};
use crate::theme::{BorderStyle, Theme};

/// A [`Ratcn`] wired to a `TestBackend` terminal.
///
/// One frame is one [`render`](Driver::render); what it painted is read back
/// with [`row`](Driver::row), [`cell`](Driver::cell), or [`buffer`](Driver::buffer).
pub(crate) struct Driver<State, Msg> {
    pub(crate) terminal: Terminal<TestBackend>,
    pub(crate) ratcn: Ratcn<State, Msg>,
}

impl<State, Msg> Driver<State, Msg> {
    /// A driver over a `width` × `height` terminal.
    pub(crate) fn new(width: u16, height: u16) -> Self {
        Self::with(Ratcn::new(), width, height)
    }

    /// The same, for a runtime the test configured first.
    pub(crate) fn with(ratcn: Ratcn<State, Msg>, width: u16, height: u16) -> Self {
        Self {
            terminal: Terminal::new(TestBackend::new(width, height)).expect("terminal"),
            ratcn,
        }
    }

    /// The whole terminal, which is the area the root closure declares into.
    pub(crate) fn area(&self) -> Rect {
        self.buffer().area
    }

    /// Declare and paint one frame with the dark theme.
    pub(crate) fn render(
        &mut self,
        state: &State,
        declare: impl FnMut(&mut DeclareCtx<'_, State, Msg>),
    ) {
        let theme = Theme::default_dark();
        let Self { terminal, ratcn } = self;
        terminal
            .draw(|frame| ratcn.render(frame, frame.area(), state, &theme, declare))
            .expect("draw");
    }

    /// Route one event through the retained surface.
    pub(crate) fn event(&mut self, event: Event, state: &State) -> EventResult<Msg> {
        self.ratcn.handle_event(event, state)
    }

    /// What the last frame painted.
    pub(crate) fn buffer(&self) -> &Buffer {
        self.terminal.backend().buffer()
    }

    /// The symbols on one painted row, left to right.
    pub(crate) fn row(&self, row: u16) -> String {
        let buffer = self.buffer();
        (0..buffer.area.width)
            .map(|column| buffer.cell((column, row)).expect("cell").symbol())
            .collect()
    }

    /// One painted cell, with the style it was painted in.
    pub(crate) fn cell(&self, column: u16, row: u16) -> &Cell {
        self.buffer().cell((column, row)).expect("cell")
    }
}

/// Everything `buffer` shows, as text a test can pin: each row's symbols, then
/// the same row with every cell replaced by a letter naming its style, then
/// what each letter stands for.
///
/// A refactor that must not change a pixel compares against this, so a
/// regression reads as the rows and colors that moved rather than a bare
/// inequality.
pub(crate) fn styled_snapshot(buffer: &Buffer) -> String {
    use std::fmt::Write;

    let letter = |index: usize| char::from(b'a' + u8::try_from(index).expect("few styles"));
    let mut styles = Vec::new();
    let mut symbols = String::new();
    let mut letters = String::new();
    for y in buffer.area.top()..buffer.area.bottom() {
        for x in buffer.area.left()..buffer.area.right() {
            let cell = buffer.cell((x, y)).expect("cell");
            let style = (cell.fg, cell.bg, cell.modifier);
            let index = styles
                .iter()
                .position(|seen| *seen == style)
                .unwrap_or_else(|| {
                    styles.push(style);
                    styles.len() - 1
                });
            symbols.push_str(cell.symbol());
            letters.push(letter(index));
        }
        // Closed off, so a row's trailing blanks survive an editor.
        symbols.push_str("|\n");
        letters.push('\n');
    }
    let mut snapshot = symbols + &letters;
    for (index, (fg, bg, modifier)) in styles.iter().enumerate() {
        writeln!(snapshot, "{}: {fg} on {bg} {modifier:?}", letter(index)).expect("infallible");
    }
    snapshot
}

/// Assert that the box around `area` is drawn with the glyphs of `style`. The
/// top side is read next to its right corner, clear of a title.
pub(crate) fn assert_border(buffer: &Buffer, area: Rect, style: BorderStyle) {
    let set = style.to_border_set();
    let (left, top) = (area.x, area.y);
    let (right, bottom) = (area.right() - 1, area.bottom() - 1);
    for (x, y, symbol) in [
        (left, top, set.top_left),
        (right - 1, top, set.horizontal_top),
        (right, top, set.top_right),
        (left, top + 1, set.vertical_left),
        (right, top + 1, set.vertical_right),
        (left, bottom, set.bottom_left),
        (left + 1, bottom, set.horizontal_bottom),
        (right, bottom, set.bottom_right),
    ] {
        assert_eq!(buffer[(x, y)].symbol(), symbol, "{style:?} at ({x}, {y})");
    }
}

/// A mouse event at one cell, with no modifiers held.
pub(crate) fn mouse(kind: MouseKind, column: u16, row: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: Modifiers::NONE,
    })
}

/// A key event with no modifiers held.
pub(crate) fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent::new(code))
}

/// The release of a key with no modifiers held.
pub(crate) fn release(code: KeyCode) -> Event {
    Event::KeyRelease(KeyEvent::new(code))
}

/// A key event with `modifiers` held.
pub(crate) fn key_with(code: KeyCode, modifiers: Modifiers) -> Event {
    Event::Key(KeyEvent { code, modifiers })
}
