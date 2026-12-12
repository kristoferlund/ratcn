//! Running a ratatui app on a terminal that can be asked about itself.
//!
//! [`Session`] opens the terminal — raw mode, the alternate screen, the input
//! modes an app asked for — and puts every one of them back on the way out, on
//! a `?`, a quit, or a panic.
//!
//! # Choosing a theme
//!
//! Paint with a preset:
//!
//! ```no_run
//! use ratcn::{Theme, terminal::{Session, SessionOptions}};
//!
//! # fn main() -> std::io::Result<()> {
//! let mut session = Session::open(SessionOptions::new().mouse())?;
//! let theme = Theme::gruvbox();
//!
//! loop {
//!     session.terminal_mut().draw(|frame| {
//!         let _paint_with = theme;
//!     })?;
//!     let _event = session.next(None)?;
//!     # break;
//! }
//! # Ok(())
//! # }
//! ```
//!
//! Or paint with the terminal's own colors. [`SessionOptions::adaptive`] asks
//! the terminal what it looks like and follows it as the user changes it: it
//! asks again when the window regains focus, shortly after every change signal,
//! and when input resumes after a pause. Read
//! [`theme_with_fallback`](Session::theme_with_fallback) each frame and paint
//! from what it says.
//!
//! ```no_run
//! use ratcn::{Theme, terminal::{Session, SessionEvent, SessionOptions}};
//!
//! # fn main() -> std::io::Result<()> {
//! let mut session = Session::open(SessionOptions::new().mouse().adaptive())?;
//!
//! loop {
//!     let theme = session.theme_with_fallback(Theme::gruvbox());
//!     session.terminal_mut().draw(|frame| {
//!         let _paint_with = theme;
//!     })?;
//!
//!     match session.next(None)? {
//!         Some(SessionEvent::Input(event)) => {
//!             // Route it: quit keys first, then ratcn's components.
//!             let _ = event;
//!         }
//!         Some(SessionEvent::ThemeChanged(theme)) => {
//!             // React to the change — persist it, animate it.
//!             let _ = theme;
//!         }
//!         None => {}
//!     }
//!     # break;
//! }
//! # Ok(())
//! # }
//! ```

mod backend;
mod depth;
#[cfg(test)]
mod fake;
mod query;
mod status;
mod watch;

use std::{
    io,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use ratatui::Terminal;
use ratatui_termina::TerminaBackend;
use termina::{
    EventReader, PlatformTerminal, Terminal as _,
    escape::{
        csi::{Csi, DecPrivateMode, DecPrivateModeCode, Keyboard, KittyKeyboardFlags, Mode},
        osc::{Osc, Selection},
    },
};

use crate::{Theme, runtime::PointerShape};
use watch::Watch;

use depth::ColorDepth;
use query::{Ask, TerminalColors, query};
/// The terminal library this module is built on, re-exported so an integrator
/// names the types inside [`SessionEvent::Input`] through ratcn, at the version
/// ratcn builds against.
pub use termina;

pub use backend::SessionBackend;
pub use status::{BlockedKind, ProgramState, ProgramStatus};

/// What came out of a [`Session`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// Something the user did. Convert it with
    /// [`Event::try_from`](crate::runtime::Event) to route it at components.
    Input(termina::Event),
    /// The terminal re-themed, and this is the theme to paint with now.
    ///
    /// A session opened with [`SessionOptions::adaptive`] reports this each
    /// time the theme changes. Match it to react to a change — persist it,
    /// animate it; [`Session::theme`] already carries it.
    ThemeChanged(Theme),
}

/// The terminal an app runs on, and the modes it switched on to get there.
///
/// Dropping it switches them back off, on every path out — a `?`, a quit, or an
/// unwinding panic.
#[derive(Debug)]
pub struct Session {
    terminal: Terminal<SessionBackend>,
    /// Taken before the terminal was wrapped: the backend keeps the handle to
    /// itself behind an unstable feature.
    events: EventReader,
    /// Present where the terminal answered the startup query, which is where
    /// mode 2031 is switched on for it.
    watch: Option<Watch>,
    /// What the terminal last said it looks like, once it has said anything.
    theme: Option<Theme>,
    modes: Vec<DecPrivateModeCode>,
    /// Whether [`SessionOptions::key_releases`] asked for kitty keyboard
    /// flags, which the session pushes once its modes are on.
    key_releases: bool,
    /// Whether the session pushed kitty keyboard flags, which exit owes a pop.
    /// Shared with the panic hook, like `live`.
    keyboard_pushed: Arc<AtomicBool>,
    /// Whether the panic hook still owes the terminal its modes: set once the
    /// session switches them on, cleared when it drops. The hook is
    /// process-global and outlives the session, so this is what keeps a later
    /// panic from writing into a terminal the session already gave back.
    live: Arc<AtomicBool>,
    /// The pointer shape last written, [`PointerShape::Default`] until one is.
    pointer: PointerShape,
    /// Whether a shape went onto the terminal's pointer stack, which exit owes
    /// a pop. Shared with the panic hook, like `live`.
    pointer_pushed: Arc<AtomicBool>,
    /// The progress indicator last written, [`TerminalProgress::Hidden`] until
    /// one is.
    progress: TerminalProgress,
    /// Whether an indicator is up, which exit owes a clear. Shared with the
    /// panic hook, like `live`.
    progress_shown: Arc<AtomicBool>,
    /// The window title last written, [`None`] until one is.
    title: Option<String>,
    /// Whether the user's title went onto the terminal's title stack, which
    /// exit owes a pop. Shared with the panic hook, like `live`.
    title_pushed: Arc<AtomicBool>,
    /// What each program status record shows, which exit owes a take-back
    /// for the ones still in progress. Shared with the panic hook, like
    /// `live`.
    program_status: Arc<Mutex<status::Records>>,
}

/// The progress indicator a terminal draws in its own chrome — a bar along the
/// window, the tab, the Windows taskbar — set with [`Session::set_progress`].
///
/// There is one per tab, so it belongs to the app, like the window title.
/// Percentages above 100 are written as 100.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum TerminalProgress {
    /// No indicator.
    #[default]
    Hidden,
    /// Under way, at this percentage.
    Normal(u8),
    /// Failed, red, at this percentage or at whatever it last showed.
    Error(Option<u8>),
    /// Under way, with no idea how far.
    Indeterminate,
    /// Paused, yellow, at this percentage.
    Paused(u8),
}

/// What an app wants of its [`Session`]. Each builder switches on the terminal
/// mode it names.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[must_use]
#[expect(clippy::struct_excessive_bools, reason = "independent opt-in modes")]
pub struct SessionOptions {
    mouse: bool,
    paste: bool,
    adaptive: bool,
    key_releases: bool,
}

impl SessionOptions {
    /// The alternate screen, and nothing else.
    pub const fn new() -> Self {
        Self {
            mouse: false,
            paste: false,
            adaptive: false,
            key_releases: false,
        }
    }

    /// Report mouse movement, clicks, and scrolling as events. Required for
    /// any of ratcn's mouse handling.
    pub const fn mouse(mut self) -> Self {
        self.mouse = true;
        self
    }

    /// Deliver pasted text as a single [`SessionEvent::Input`] carrying the
    /// whole paste.
    pub const fn paste(mut self) -> Self {
        self.paste = true;
        self
    }

    /// Paint with the terminal's own colors, and follow them as they change.
    ///
    /// The session asks the terminal what it looks like while opening,
    /// subscribes to changes it reports, and asks again when the window regains
    /// focus, shortly after every change signal, and when input resumes after a
    /// pause. [`Session::theme`] answers with what it said.
    pub const fn adaptive(mut self) -> Self {
        self.adaptive = true;
        self
    }

    /// Report key releases, as
    /// [`Event::KeyRelease`](crate::runtime::Event::KeyRelease), as well as
    /// presses, for apps that track held keys.
    ///
    /// The session pushes kitty keyboard protocol flags on open and pops them
    /// on exit, a panic included. Every key then arrives as an escape code,
    /// which is what lets a terminal report a letter's release; Shift is
    /// reported with the character it makes, so `A` stays `A`. Terminals
    /// without the protocol ignore the request, and the app sees presses only.
    ///
    /// Two things change while the flags are on. Shift+Enter and Shift+Space
    /// carry Shift, so components that act only on the bare key ignore them.
    /// And the protocol's associated text is not asked for, so dead keys,
    /// compose sequences, and input methods may not compose: leave this off
    /// in apps that take free text.
    pub const fn key_releases(mut self) -> Self {
        self.key_releases = true;
        self
    }
}

impl Session {
    /// Open the terminal and switch on the modes `options` asked for.
    ///
    /// Under [`SessionOptions::adaptive`] the terminal is asked what colors it
    /// uses while the session opens, subscribed to for changes it reports, and
    /// asked again when the window regains focus, shortly after every change
    /// signal, and when input resumes after a pause; [`theme`](Self::theme)
    /// answers with what it said.
    ///
    /// Whatever the options, a terminal whose environment does not say it
    /// shows 24-bit color is asked whether it does, in the same exchange. That
    /// costs a round trip while the session opens, or up to a second from a
    /// terminal that answers nothing.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the terminal cannot be opened, cannot be put
    /// into raw mode, cannot be measured, or will not accept the modes or the
    /// query. A terminal that stays silent leaves [`theme`](Self::theme) at its
    /// fallback.
    pub fn open(options: SessionOptions) -> io::Result<Self> {
        // The wiring in this function needs a real terminal, so no test in the
        // suite reaches it; it is exercised by hand against a pty.
        let mut output = PlatformTerminal::new()?;
        // Raw mode first: nothing below reads a reply that the line discipline
        // would otherwise hold back until Enter.
        output.enter_raw_mode()?;

        // The query's one window: raw mode is on and no event reader has taken
        // a byte yet, so the terminal's answers are the only thing in the
        // stream that is not the user typing. It runs before the alternate
        // screen, so a slow terminal is answered against the shell the user can
        // still see.
        //
        // The probe for 24-bit color goes out only where the environment does
        // not already say so; a terminal's own answer can only raise it.
        let env_depth = ColorDepth::from_env();
        let answer = query(
            &mut output,
            Ask {
                colors: options.adaptive,
                rgb: env_depth != ColorDepth::TrueColor && ColorDepth::probed(),
            },
        )?;
        let depth = if answer.rgb {
            ColorDepth::TrueColor
        } else {
            env_depth
        };
        // A terminal that answered is followed; one that would not say, or was
        // never asked, is not, so the watch exists exactly where mode 2031 is
        // switched on. Now is the quiet the first event is measured against.
        let watch = answer
            .colors
            .map(|colors| Watch::new(colors, Instant::now()));
        let theme = answer.colors.map(TerminalColors::theme);

        let modes = modes(options, watch.is_some());
        // Termina restores raw mode after this hook runs, so the hook owes only
        // the modes below. It writes through a handle of its own, so it works
        // while the session is being unwound.
        let live = Arc::new(AtomicBool::new(false));
        let pointer_pushed = Arc::new(AtomicBool::new(false));
        let progress_shown = Arc::new(AtomicBool::new(false));
        let title_pushed = Arc::new(AtomicBool::new(false));
        let keyboard_pushed = Arc::new(AtomicBool::new(false));
        let program_status = Arc::default();
        output.set_panic_hook(panic_restore(
            Arc::clone(&live),
            Owed {
                pointer: Arc::clone(&pointer_pushed),
                progress: Arc::clone(&progress_shown),
                title: Arc::clone(&title_pushed),
                keyboard: Arc::clone(&keyboard_pushed),
                program_status: Arc::clone(&program_status),
            },
            modes.clone(),
        ));

        // `Terminal::new` measures the grid and can fail. The modes are still
        // off here, so a failure has nothing to restore.
        let events = output.event_reader();
        let session = Self {
            terminal: Terminal::new(SessionBackend::new(TerminaBackend::new(output), depth))?,
            events,
            watch,
            theme,
            modes,
            key_releases: options.key_releases,
            keyboard_pushed,
            live,
            pointer: PointerShape::Default,
            pointer_pushed,
            progress: TerminalProgress::Hidden,
            progress_shown,
            title: None,
            title_pushed,
            program_status,
        };
        session.enable()
    }

    /// What the terminal says it looks like, or [`Theme::default_dark`].
    ///
    /// Read it each frame and paint from what it says: under
    /// [`SessionOptions::adaptive`] it changes as the user changes their
    /// terminal.
    #[must_use]
    pub fn theme(&self) -> Theme {
        self.theme_with_fallback(Theme::default_dark())
    }

    /// What the terminal says it looks like, or `fallback` — the app's own
    /// preset for the terminals that stay silent.
    #[must_use]
    pub fn theme_with_fallback(&self, fallback: Theme) -> Theme {
        self.theme.unwrap_or(fallback)
    }

    /// The ratatui terminal to draw on.
    pub const fn terminal_mut(&mut self) -> &mut Terminal<SessionBackend> {
        &mut self.terminal
    }

    /// Wait for the next thing worth telling the app about, for at most
    /// `timeout` — indefinitely when it is [`None`]. `Ok(None)` means the wait
    /// ran out with nothing to report.
    ///
    /// On a session that follows the terminal this also keeps the theme
    /// current, shortening the wait as needed to meet its deadlines and
    /// reporting each change as
    /// [`ThemeChanged`](SessionEvent::ThemeChanged).
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the terminal cannot be read or a re-query
    /// cannot be written.
    pub fn next(&mut self, timeout: Option<Duration>) -> io::Result<Option<SessionEvent>> {
        self.terminal.backend_mut().end_frame()?;
        pump(
            &self.events,
            self.terminal.backend_mut(),
            self.watch.as_mut(),
            &mut self.theme,
            timeout,
        )
    }

    /// Put `text` on the system clipboard, with the OSC 52 escape sequence.
    ///
    /// It goes through the terminal, so it works over SSH too. Most terminals
    /// honor it, but iTerm2 only with its clipboard-access setting on, tmux
    /// only with `set -g set-clipboard on`, and macOS Terminal.app and the VTE
    /// terminals (GNOME Terminal, xfce4-terminal, Tilix) not at all. Nothing
    /// answers either way, so a terminal that ignores it fails silently.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the terminal will not take the write.
    pub fn set_clipboard(&mut self, text: &str) -> io::Result<()> {
        write_clipboard(self.terminal.backend_mut(), text)
    }

    /// Show `shape` as the mouse pointer, with the OSC 22 escape sequence.
    ///
    /// Hand it [`Ratcn::pointer_shape`](crate::runtime::Ratcn::pointer_shape)
    /// after every frame: it writes only when the shape changed, and nothing
    /// at all until the first shape other than the default. Before that first
    /// shape it pushes an empty entry onto kitty's pointer stack (a bare
    /// `ESC ] 22 ; >`, which other terminals ignore); every shape is then a
    /// plain set. On the way out — a drop or a panic, once — the session pops
    /// that entry and sends the empty reset, both before it leaves the
    /// alternate screen, which hands the pointer back to the terminal rather
    /// than leaving an arrow behind.
    ///
    /// | Terminal | OSC 22 |
    /// |---|---|
    /// | kitty | Full support |
    /// | foot | Supported, resets on exit |
    /// | iTerm2 | Supported |
    /// | Ghostty | Supported; 1.3.1 ignores the exit's reset (fixed later, [ghostty#14495](https://github.com/ghostty-org/ghostty/pull/14495)), but switching mouse reporting off on exit resets it anyway |
    /// | [WezTerm](https://github.com/wezterm/wezterm/pull/6292) | Not yet: the support is in review |
    /// | Alacritty, Windows Terminal, VTE (GNOME Terminal) | Ignored |
    /// | tmux (mainline), herdr | Not forwarded to the outer terminal, so no shapes inside them |
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the terminal will not take the write.
    pub fn set_pointer_shape(&mut self, shape: PointerShape) -> io::Result<()> {
        write_pointer_shape(
            self.terminal.backend_mut(),
            &mut self.pointer,
            &self.pointer_pushed,
            shape,
        )
    }

    /// Show `progress` in the terminal's own chrome, with the OSC 9;4 escape
    /// sequence.
    ///
    /// Hand it the app's progress every frame: it writes only when the
    /// indicator changed. It goes through the terminal, so it works over SSH
    /// too. The indicator outlives the app unless cleared, so the session
    /// clears it on the way out — a drop or a panic, once.
    ///
    /// | Terminal | OSC 9;4 |
    /// |---|---|
    /// | iTerm2, kitty | Supported |
    /// | Windows Terminal | Supported, in the tab and the taskbar |
    /// | [ConEmu](https://conemu.github.io/en/AnsiEscapeCodes.html#ConEmu_specific_OSC) | Supported; it originated there |
    /// | Ghostty | Supported from 1.2, over SSH too |
    /// | herdr | Not forwarded to the outer terminal, so no indicator inside it |
    ///
    /// A terminal that reads plain OSC 9 as a desktop notification, and does
    /// not know 9;4, would show one reading `4;1;42` on every change.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the terminal will not take the write.
    pub fn set_progress(&mut self, progress: TerminalProgress) -> io::Result<()> {
        write_progress(
            self.terminal.backend_mut(),
            &mut self.progress,
            &self.progress_shown,
            progress,
        )
    }

    /// Show `title` as the terminal's window and tab title, with the OSC 2
    /// escape sequence.
    ///
    /// Hand it the app's title every frame: it writes only when the title
    /// changed. Control characters are left out, since one would end the
    /// sequence early. Before the first title it pushes the user's own onto
    /// xterm's title stack (`CSI 22 ; 2 t`), and on the way out — a drop or a
    /// panic, once — it pops it back (`CSI 23 ; 2 t`). A terminal without the
    /// stack keeps the app's title until something else sets one, usually the
    /// shell's next prompt.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the terminal will not take the write.
    pub fn set_title(&mut self, title: &str) -> io::Result<()> {
        write_title(
            self.terminal.backend_mut(),
            &mut self.title,
            &self.title_pushed,
            title,
        )
    }

    /// Tell the terminal what the app is doing — working, blocked on the user,
    /// done, failed — with the OSC 7501 Program Status Protocol.
    ///
    /// ```no_run
    /// # use ratcn::terminal::{ProgramState, ProgramStatus, Session, SessionOptions};
    /// # fn main() -> std::io::Result<()> {
    /// # let mut session = Session::open(SessionOptions::new())?;
    /// session.set_program_status(
    ///     &ProgramStatus::new(ProgramState::Working { progress: Some(40) })
    ///         .app("deploy")
    ///         .message("Pushing image"),
    /// )?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The terminal decides how to show it: a tab glyph, a session list, a
    /// notification. Hand it the app's status every frame: a report its
    /// record already shows is not written again. Give tasks of their own an
    /// [`id`](ProgramStatus::id) for records of their own.
    ///
    /// The terminal keeps the records after the app has gone: it drops
    /// `Working` and `Blocked` only when the shell exits or prompts again,
    /// and keeps `Done` and `Error` until the user has seen them. So on the
    /// way out — a drop or a panic, once — the session takes back what is
    /// still in progress: it clears each task's record and reports the
    /// program's own as `Idle`. Report `Done` or `Error` before quitting to
    /// leave a result behind, and `Idle` when the user cancels.
    ///
    /// | Terminal | OSC 7501 |
    /// |---|---|
    /// | [Rex](https://www.superlogical.com/rex/docs/build/program-status) | The reference implementation |
    /// | kitty | From 0.50.0, in the tab bar's `tab.program_status` |
    /// | Ghostty | Parsed, but the app does not show it yet |
    /// | tmux | Not forwarded; ratcn does not wrap it for passthrough, since the outer terminal cannot tell panes apart |
    ///
    /// Terminals that do not know it ignore it.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidInput`], writing nothing, for an `id`
    /// or `app` the terminal would drop without a word: outside the
    /// protocol's characters or lengths. A title or message never fails; it
    /// is made to fit. Returns another I/O error if the terminal will not
    /// take the write.
    pub fn set_program_status(&mut self, status: &ProgramStatus) -> io::Result<()> {
        let mut records = self
            .program_status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        status::write_status(self.terminal.backend_mut(), &mut records, status)
    }

    /// Remove the program status record `id` and every task beneath it. The
    /// program's own record has no clear of its own; report a state for it
    /// instead.
    ///
    /// # Errors
    ///
    /// Returns [`io::ErrorKind::InvalidInput`] for an `id` the terminal would
    /// not take, and another I/O error if the terminal will not take the
    /// write.
    pub fn clear_program_status(&mut self, id: &str) -> io::Result<()> {
        let mut records = self
            .program_status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        status::write_clear(self.terminal.backend_mut(), &mut records, id)
    }

    /// Switch the modes on. A failure part-way through still restores, because
    /// the session already owns them: resetting a mode that never went on is
    /// what a terminal does with any mode it does not know.
    fn enable(mut self) -> io::Result<Self> {
        self.live.store(true, Ordering::Relaxed);
        set_modes(self.terminal.backend_mut(), &self.modes)?;
        if self.key_releases {
            push_keyboard(self.terminal.backend_mut(), &self.keyboard_pushed)?;
        }
        Ok(self)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Relaxed);
        let _ = restore_pointer(self.terminal.backend_mut(), &self.pointer_pushed);
        let _ = restore_progress(self.terminal.backend_mut(), &self.progress_shown);
        let _ = restore_title(self.terminal.backend_mut(), &self.title_pushed);
        let mut records = self
            .program_status
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _ = status::restore_records(self.terminal.backend_mut(), &mut records);
        let _ = restore_keyboard(self.terminal.backend_mut(), &self.keyboard_pushed);
        let _ = restore_modes(self.terminal.backend_mut(), &self.modes);
    }
}

/// The terminal modes a session switches on, in the order it switches them on.
///
/// Termina manages none of these: they are protocol, and the application
/// decides. Restoring walks the list back off in reverse, so the
/// theme subscription goes on last and comes off first — a terminal being put
/// back reports no change into a session that is closing.
fn modes(options: SessionOptions, subscribe: bool) -> Vec<DecPrivateModeCode> {
    use DecPrivateModeCode as M;

    let mut modes = vec![M::ClearAndEnableAlternateScreen];
    if options.mouse {
        // Presses, motion with a button held, motion without one, and SGR
        // coordinates — without the last, a click past column 223 cannot be
        // encoded at all.
        modes.extend([
            M::MouseTracking,
            M::ButtonEventMouse,
            M::AnyEventMouse,
            M::SGRMouse,
        ]);
    }
    if options.paste {
        modes.push(M::BracketedPaste);
    }
    if subscribe {
        // Focus tracking is the second trigger for a re-query: a terminal
        // recoloured from outside its own theme selector reports nothing, and
        // some terminals have no mode 2031 to report through.
        modes.extend([M::FocusTracking, M::Theme]);
    }
    modes
}

/// Where a session's events come from. [`EventReader`] is the one that matters;
/// a scripted one is how the routing below is checked without a terminal.
trait Source {
    fn poll(&self, timeout: Option<Duration>) -> io::Result<bool>;
    fn read(&self) -> io::Result<termina::Event>;
}

impl Source for EventReader {
    fn poll(&self, timeout: Option<Duration>) -> io::Result<bool> {
        Self::poll(self, timeout, |_| true)
    }

    fn read(&self) -> io::Result<termina::Event> {
        Self::read(self, |_| true)
    }
}

/// Wait for the next thing worth telling the app about, keeping `watch` fed on
/// the way and `theme` in step with what it reports.
///
/// Reporting a change and remembering it are one step: a caller that read
/// [`Session::theme`] after a [`SessionEvent::ThemeChanged`] would otherwise
/// see the theme the change replaced.
fn pump<S: Source, W: io::Write>(
    source: &S,
    out: &mut W,
    mut watch: Option<&mut Watch>,
    theme: &mut Option<Theme>,
    timeout: Option<Duration>,
) -> io::Result<Option<SessionEvent>> {
    let deadline = timeout.map(|timeout| watch::deadline(Instant::now(), timeout));
    loop {
        let now = Instant::now();
        let left = deadline.map(|at| at.saturating_duration_since(now));
        if left == Some(Duration::ZERO) {
            return Ok(None);
        }
        let wake = watch.as_ref().and_then(|watch| watch.wake(now));
        let ready = source.poll(soonest(left, wake))?;
        let event = if ready { Some(source.read()?) } else { None };

        let now = Instant::now();
        if let Some(watch) = watch.as_mut() {
            if let Some(event) = &event {
                watch.absorb(event, now);
            }
            // This preempts no input: the watch completes a theme only on the
            // pass whose event was the reply that completed it, which is an
            // escape the match below would drop anyway.
            if let Some(colors) = watch.step(out, now)? {
                let changed = colors.theme();
                *theme = Some(changed);
                return Ok(Some(SessionEvent::ThemeChanged(changed)));
            }
        }
        match event {
            // A terminal's answer is never input, subscription or not: the app
            // cannot read it and would only have to discard it.
            Some(event) if event.is_escape() => {}
            Some(event) => return Ok(Some(SessionEvent::Input(event))),
            // A deadline fired. If it was the caller's, say so; if it was the
            // watch's, it has just been served.
            None if deadline.is_some_and(|at| Instant::now() >= at) => return Ok(None),
            None => {}
        }
    }
}

/// The nearer of two waits, where [`None`] is "no deadline of my own".
fn soonest(one: Option<Duration>, other: Option<Duration>) -> Option<Duration> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.min(other)),
        (only, None) | (None, only) => only,
    }
}

/// OSC 52 for the clipboard selection: `ESC ] 52 ; c ; <base64> ST`.
fn write_clipboard(out: &mut impl io::Write, text: &str) -> io::Result<()> {
    write!(out, "{}", Osc::SetSelection(Selection::CLIPBOARD, text))?;
    out.flush()
}

/// OSC 22, `ESC ] 22 ; <shape> ST`, when `shape` is not what `shown` already
/// is. The first write is preceded by a bare push (`>` with no name), so the
/// exit's pop has something to take: Ghostty and foot reject a name after `>`.
fn write_pointer_shape(
    out: &mut impl io::Write,
    shown: &mut PointerShape,
    pushed: &AtomicBool,
    shape: PointerShape,
) -> io::Result<()> {
    if shape == *shown {
        return Ok(());
    }
    if !pushed.swap(true, Ordering::Relaxed) {
        write!(out, "\x1b]22;>\x1b\\")?;
    }
    write!(out, "\x1b]22;{}\x1b\\", shape.css_name())?;
    *shown = shape;
    out.flush()
}

/// Give the pointer back, once, if a shape was ever pushed: pop kitty's
/// stack, then the empty reset foot, iTerm2, and newer Ghostty read. Never
/// `default`, which would leave kitty showing an arrow over text after the app
/// has gone. Clearing `pushed` is what keeps a panic, restored by the hook and
/// then again by the unwinding drop, from popping a second entry — one the
/// shell pushed on the main screen.
fn restore_pointer(out: &mut impl io::Write, pushed: &AtomicBool) -> io::Result<()> {
    if !pushed.swap(false, Ordering::Relaxed) {
        return Ok(());
    }
    write!(out, "\x1b]22;<\x1b\\\x1b]22;\x1b\\")?;
    out.flush()
}

/// OSC 9;4, `ESC ] 9 ; 4 ; <state> [; <percent>] ST`, when `progress` is not
/// what `shown` already is.
fn write_progress(
    out: &mut impl io::Write,
    shown: &mut TerminalProgress,
    up: &AtomicBool,
    progress: TerminalProgress,
) -> io::Result<()> {
    use TerminalProgress as P;

    if progress == *shown {
        return Ok(());
    }
    match progress {
        P::Hidden => write!(out, "\x1b]9;4;0\x1b\\")?,
        P::Normal(percent) => write!(out, "\x1b]9;4;1;{}\x1b\\", percent.min(100))?,
        P::Error(None) => write!(out, "\x1b]9;4;2\x1b\\")?,
        P::Error(Some(percent)) => write!(out, "\x1b]9;4;2;{}\x1b\\", percent.min(100))?,
        P::Indeterminate => write!(out, "\x1b]9;4;3\x1b\\")?,
        P::Paused(percent) => write!(out, "\x1b]9;4;4;{}\x1b\\", percent.min(100))?,
    }
    up.store(progress != P::Hidden, Ordering::Relaxed);
    *shown = progress;
    out.flush()
}

/// Clear the indicator, once, if one is up. Clearing `up` is what keeps a
/// panic, restored by the hook and then again by the unwinding drop, from
/// clearing twice.
fn restore_progress(out: &mut impl io::Write, up: &AtomicBool) -> io::Result<()> {
    if !up.swap(false, Ordering::Relaxed) {
        return Ok(());
    }
    write!(out, "\x1b]9;4;0\x1b\\")?;
    out.flush()
}

/// OSC 2, `ESC ] 2 ; <title> ST`, when `title`, without its control
/// characters, is not what `shown` already is. The first write is preceded by
/// a push of the user's title, so the exit's pop has it to give back.
fn write_title(
    out: &mut impl io::Write,
    shown: &mut Option<String>,
    pushed: &AtomicBool,
    title: &str,
) -> io::Result<()> {
    let title: String = title.chars().filter(|c| !c.is_control()).collect();
    if shown.as_deref() == Some(title.as_str()) {
        return Ok(());
    }
    if !pushed.swap(true, Ordering::Relaxed) {
        write!(out, "\x1b[22;2t")?;
    }
    write!(out, "\x1b]2;{title}\x1b\\")?;
    *shown = Some(title);
    out.flush()
}

/// Give the user's title back, once, if it was ever pushed. Clearing `pushed`
/// is what keeps a panic, restored by the hook and then again by the unwinding
/// drop, from popping a second entry.
fn restore_title(out: &mut impl io::Write, pushed: &AtomicBool) -> io::Result<()> {
    if !pushed.swap(false, Ordering::Relaxed) {
        return Ok(());
    }
    write!(out, "\x1b[23;2t")?;
    out.flush()
}

/// The kitty keyboard flags [`SessionOptions::key_releases`] pushes.
///
/// Event types alone report releases only for keys that send no text, so
/// every key is reported as an escape code, which also disambiguates them.
/// Alternate keys add the shifted character, without which termina would read
/// Shift+a as a shifted `a` rather than `A`.
const KEY_RELEASE_FLAGS: KittyKeyboardFlags = KittyKeyboardFlags::DISAMBIGUATE_ESCAPE_CODES
    .union(KittyKeyboardFlags::REPORT_EVENT_TYPES)
    .union(KittyKeyboardFlags::REPORT_ALTERNATE_KEYS)
    .union(KittyKeyboardFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES);

/// Push [`KEY_RELEASE_FLAGS`] onto the screen's keyboard stack. `pushed` is set
/// first, so a write that fails part-way is still popped on exit.
fn push_keyboard(out: &mut impl io::Write, pushed: &AtomicBool) -> io::Result<()> {
    pushed.store(true, Ordering::Relaxed);
    write!(
        out,
        "{}",
        Csi::Keyboard(Keyboard::PushFlags(KEY_RELEASE_FLAGS))
    )?;
    out.flush()
}

/// Pop the pushed flags, once, before the alternate screen is left: each
/// screen has its own stack, so a pop after it would take an entry the shell
/// pushed on the main screen. Clearing `pushed` is what keeps a panic,
/// restored by the hook and then again by the unwinding drop, from popping
/// twice.
fn restore_keyboard(out: &mut impl io::Write, pushed: &AtomicBool) -> io::Result<()> {
    if !pushed.swap(false, Ordering::Relaxed) {
        return Ok(());
    }
    write!(out, "{}", Csi::Keyboard(Keyboard::PopFlags(1)))?;
    out.flush()
}

fn set_modes(out: &mut impl io::Write, modes: &[DecPrivateModeCode]) -> io::Result<()> {
    for &code in modes {
        let mode = DecPrivateMode::Code(code);
        write!(out, "{}", Csi::Mode(Mode::SetDecPrivateMode(mode)))?;
    }
    out.flush()
}

/// What exit may owe the terminal besides its modes, each shared between the
/// session and its panic hook.
struct Owed {
    pointer: Arc<AtomicBool>,
    progress: Arc<AtomicBool>,
    title: Arc<AtomicBool>,
    keyboard: Arc<AtomicBool>,
    program_status: Arc<Mutex<status::Records>>,
}

/// The panic hook's share of restoring: the pointer, the progress indicator,
/// the title, the program status, the keyboard flags, and the modes, while
/// `live` says a session still has them on, and nothing once it has ended — or
/// never got that far.
fn panic_restore<W: io::Write>(
    live: Arc<AtomicBool>,
    owed: Owed,
    modes: Vec<DecPrivateModeCode>,
) -> impl Fn(&mut W) + Send + Sync + 'static {
    move |out| {
        if live.load(Ordering::Relaxed) {
            let _ = restore_pointer(out, &owed.pointer);
            let _ = restore_progress(out, &owed.progress);
            let _ = restore_title(out, &owed.title);
            // A panic inside a status write holds the lock on this thread,
            // and waiting for it would hang; that write is the one cut short,
            // and the drop restores the records once unwinding releases it.
            if let Ok(mut records) = owed.program_status.try_lock() {
                let _ = status::restore_records(out, &mut records);
            }
            let _ = restore_keyboard(out, &owed.keyboard);
            let _ = restore_modes(out, &modes);
        }
    }
}

/// Switch the modes back off, newest first, end any frame, and show the
/// cursor.
///
/// A frame interrupted part-way — a panic, or an error out of the draw —
/// leaves synchronized output on and the cursor hidden. The terminal would
/// hold the screen until its own timeout, and a hidden cursor is invisible in
/// the shell the user comes back to.
fn restore_modes(out: &mut impl io::Write, modes: &[DecPrivateModeCode]) -> io::Result<()> {
    for &code in modes.iter().rev() {
        let mode = DecPrivateMode::Code(code);
        write!(out, "{}", Csi::Mode(Mode::ResetDecPrivateMode(mode)))?;
    }
    write!(out, "{}", backend::END_FRAME)?;
    let cursor = DecPrivateMode::Code(DecPrivateModeCode::ShowCursor);
    write!(out, "{}", Csi::Mode(Mode::SetDecPrivateMode(cursor)))?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{
        Arc, AtomicBool, DecPrivateModeCode as M, Duration, Instant, Mutex, Ordering, Owed,
        PointerShape, ProgramState, ProgramStatus, SessionEvent, SessionOptions, TerminalColors,
        TerminalProgress, Watch, modes, panic_restore, pump, push_keyboard, restore_keyboard,
        restore_modes, restore_pointer, restore_progress, restore_title,
        watch::{DEBOUNCE, IDLE},
        write_clipboard, write_pointer_shape, write_progress, write_title,
    };
    use crate::terminal::fake::FakeTerminal;
    use crate::terminal::status::Records;
    use ratatui::style::Color;

    const NOTIFIED: &str = "\x1b[?997;2n";
    const LIGHT: &str = "\x1b]10;rgb:6565/7b7b/8383\x07\x1b]11;rgb:fdfd/f6f6/e3e3\x07";

    fn typed(code: char) -> termina::Event {
        termina::Event::Key(termina::event::KeyEvent::from(
            termina::event::KeyCode::Char(code),
        ))
    }

    fn notified() -> termina::Event {
        let mut parser = termina::Parser::default();
        parser.parse(NOTIFIED.as_bytes(), false);
        parser.pop().expect("a notification is one event")
    }

    /// The dark colors the startup query answered.
    fn dark() -> TerminalColors {
        TerminalColors {
            background: Color::Rgb(26, 27, 38),
            foreground: Color::Rgb(192, 202, 245),
        }
    }

    /// `span` ago — an instant the clock is past, so a deadline measured from
    /// it is already due without sitting anything out.
    fn ago(span: Duration) -> Instant {
        Instant::now()
            .checked_sub(span)
            .expect("the process clock has seconds behind it")
    }

    /// A watch whose collapse window closed already, so its re-query goes out
    /// on the next step.
    fn watch_owing_a_re_query() -> Watch {
        let triggered = ago(DEBOUNCE + Duration::from_millis(10));
        let mut watch = Watch::new(dark(), ago(IDLE));
        watch.absorb(&notified(), triggered);
        watch
    }

    /// A writer the terminal has stopped accepting.
    struct Unwritable;

    impl io::Write for Unwritable {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "gone"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The bytes a terminal reads as "put this on the clipboard": OSC 52 on
    /// the `c` selection, the text in base64, ended by ST.
    #[test]
    fn the_clipboard_is_written_as_osc_52() {
        let mut terminal = FakeTerminal::scripted("");

        write_clipboard(&mut terminal, "héllo\nworld").expect("a fake terminal takes writes");

        assert_eq!(terminal.written, b"\x1b]52;c;aMOpbGxvCndvcmxk\x1b\\");
    }

    /// The bytes a run of frames writes for the pointer: nothing while it is
    /// the terminal's own, a bare push before the first shape, every shape a
    /// plain set — Ghostty and foot reject a name after `>` — and nothing for
    /// a frame that asks for the shape already showing.
    #[test]
    fn the_pointer_is_pushed_once_then_set_only_on_change() {
        let mut terminal = FakeTerminal::scripted("");
        let mut shown = PointerShape::Default;
        let pushed = AtomicBool::new(false);
        let mut write = |shape| {
            write_pointer_shape(&mut terminal, &mut shown, &pushed, shape)
                .expect("a fake terminal takes writes");
        };

        write(PointerShape::Default);
        write(PointerShape::Pointer);
        write(PointerShape::Pointer);
        write(PointerShape::Text);
        write(PointerShape::Default);

        assert_eq!(
            String::from_utf8_lossy(&terminal.written),
            "\x1b]22;>\x1b\\\x1b]22;pointer\x1b\\\x1b]22;text\x1b\\\x1b]22;default\x1b\\"
        );
    }

    /// Exit pops what was pushed and then sends the empty reset — never
    /// `default` — and a session that never showed a shape writes nothing.
    #[test]
    fn restoring_the_pointer_pops_then_resets_only_after_a_push() {
        let mut terminal = FakeTerminal::scripted("");
        restore_pointer(&mut terminal, &AtomicBool::new(false)).expect("writable");
        assert!(terminal.written.is_empty(), "{:?}", terminal.written);

        restore_pointer(&mut terminal, &AtomicBool::new(true)).expect("writable");
        assert_eq!(terminal.written, b"\x1b]22;<\x1b\\\x1b]22;\x1b\\");
    }

    /// A panic restores in the hook and then again as the session unwinds.
    /// The pointer is given back once: a second pop would land on the main
    /// screen and take an entry the shell pushed there.
    #[test]
    fn a_panic_then_the_drop_restore_the_pointer_once() {
        let live = Arc::new(AtomicBool::new(true));
        let pushed = Arc::new(AtomicBool::new(true));
        let hook = panic_restore::<Vec<u8>>(
            Arc::clone(&live),
            Owed {
                pointer: Arc::clone(&pushed),
                progress: Arc::new(AtomicBool::new(false)),
                title: Arc::new(AtomicBool::new(false)),
                keyboard: Arc::new(AtomicBool::new(false)),
                program_status: Arc::default(),
            },
            modes(SessionOptions::new().mouse(), false),
        );

        let mut written = Vec::new();
        hook(&mut written);
        // What `Drop` does next, on the same terminal.
        live.store(false, Ordering::Relaxed);
        restore_pointer(&mut written, &pushed).expect("a vector accepts every write");
        restore_modes(&mut written, &modes(SessionOptions::new().mouse(), false))
            .expect("a vector accepts every write");

        let written = String::from_utf8(written).expect("escape sequences are ASCII");
        assert_eq!(written.matches("\x1b]22;<").count(), 1, "{written:?}");
        assert!(
            written.starts_with("\x1b]22;<\x1b\\\x1b]22;\x1b\\\x1b[?1006l"),
            "pop and reset come before any mode, the alternate screen included: {written:?}"
        );
    }

    /// The bytes each state writes: the percentage clamped to 100, and none
    /// at all for the states that carry no amount.
    #[test]
    fn each_progress_state_is_written_as_osc_9_4() {
        use TerminalProgress as P;

        for (progress, bytes) in [
            (P::Normal(42), "\x1b]9;4;1;42\x1b\\"),
            (P::Normal(250), "\x1b]9;4;1;100\x1b\\"),
            (P::Error(Some(250)), "\x1b]9;4;2;100\x1b\\"),
            (P::Error(None), "\x1b]9;4;2\x1b\\"),
            (P::Indeterminate, "\x1b]9;4;3\x1b\\"),
            (P::Paused(250), "\x1b]9;4;4;100\x1b\\"),
        ] {
            let mut terminal = FakeTerminal::scripted("");
            let mut shown = P::Hidden;
            let up = AtomicBool::new(false);

            write_progress(&mut terminal, &mut shown, &up, progress)
                .expect("a fake terminal takes writes");

            assert_eq!(String::from_utf8_lossy(&terminal.written), bytes);
        }
    }

    /// An app hands over its progress every frame, so a frame that repeats the
    /// last one writes nothing — an old OSC 9 notifier would otherwise pop a
    /// notification per frame. Hiding it is a write like any other, and leaves
    /// exit nothing to clear.
    #[test]
    fn progress_is_written_only_on_change() {
        let mut terminal = FakeTerminal::scripted("");
        let mut shown = TerminalProgress::Hidden;
        let up = AtomicBool::new(false);
        let mut write = |progress| {
            write_progress(&mut terminal, &mut shown, &up, progress)
                .expect("a fake terminal takes writes");
        };

        write(TerminalProgress::Hidden);
        write(TerminalProgress::Normal(5));
        assert!(
            up.load(Ordering::Relaxed),
            "an indicator that is up is owed a clear on exit"
        );
        write(TerminalProgress::Normal(5));
        write(TerminalProgress::Hidden);

        assert_eq!(
            String::from_utf8_lossy(&terminal.written),
            "\x1b]9;4;1;5\x1b\\\x1b]9;4;0\x1b\\"
        );
        assert!(
            !up.load(Ordering::Relaxed),
            "a hidden indicator owes no clear"
        );
    }

    /// The indicator outlives the app, so exit clears one that is up — and a
    /// session that never showed one writes nothing.
    #[test]
    fn restoring_clears_progress_only_while_it_is_up() {
        let mut terminal = FakeTerminal::scripted("");
        restore_progress(&mut terminal, &AtomicBool::new(false)).expect("writable");
        assert!(terminal.written.is_empty(), "{:?}", terminal.written);

        let up = AtomicBool::new(true);
        restore_progress(&mut terminal, &up).expect("writable");
        restore_progress(&mut terminal, &up).expect("writable");
        assert_eq!(
            terminal.written, b"\x1b]9;4;0\x1b\\",
            "a panic restores and then the drop does: the clear goes out once"
        );
    }

    /// The user's title is pushed once, before the first title; after that a
    /// title is written only when it changed, so an app can hand it over every
    /// frame.
    #[test]
    fn the_title_is_pushed_once_then_set_only_on_change() {
        let mut terminal = FakeTerminal::scripted("");
        let mut shown = None;
        let pushed = AtomicBool::new(false);
        let mut write = |title| {
            write_title(&mut terminal, &mut shown, &pushed, title)
                .expect("a fake terminal takes writes");
        };

        write("notes.md");
        write("notes.md");
        write("todo.md");

        assert_eq!(
            String::from_utf8_lossy(&terminal.written),
            "\x1b[22;2t\x1b]2;notes.md\x1b\\\x1b]2;todo.md\x1b\\"
        );
    }

    /// A filename can hold an ESC or a BEL, either of which would end the
    /// sequence early and spill the rest onto the screen as text.
    #[test]
    fn control_characters_never_reach_the_title() {
        let mut terminal = FakeTerminal::scripted("");
        let mut shown = None;
        write_title(
            &mut terminal,
            &mut shown,
            &AtomicBool::new(true),
            "a\x1b]0;b\x07c\nd",
        )
        .expect("a fake terminal takes writes");

        assert_eq!(terminal.written, b"\x1b]2;a]0;bcd\x1b\\");
        assert_eq!(shown.as_deref(), Some("a]0;bcd"));
    }

    /// Exit pops the user's title back once, across the panic hook and the
    /// drop, and a session that never set a title writes nothing.
    #[test]
    fn restoring_pops_the_title_once_and_only_after_a_push() {
        let mut terminal = FakeTerminal::scripted("");
        restore_title(&mut terminal, &AtomicBool::new(false)).expect("writable");
        assert!(terminal.written.is_empty(), "{:?}", terminal.written);

        let pushed = AtomicBool::new(true);
        restore_title(&mut terminal, &pushed).expect("writable");
        restore_title(&mut terminal, &pushed).expect("writable");
        assert_eq!(terminal.written, b"\x1b[23;2t");
    }

    #[test]
    fn a_terminals_own_answer_is_never_input() {
        // Unsolicited or left over, an escape report is not something the app
        // can read. The contract is the same with a watch and without one.
        for watched in [false, true] {
            let source = FakeTerminal::scripted("\x1b[?62;1;6cq");
            let mut watch = Watch::new(dark(), Instant::now());
            let mut out = Vec::new();
            let mut theme = None;

            let event = pump(
                &source,
                &mut out,
                watched.then_some(&mut watch),
                &mut theme,
                Some(Duration::from_secs(5)),
            )
            .expect("a scripted source cannot fail");

            assert_eq!(
                event,
                Some(SessionEvent::Input(typed('q'))),
                "the report was stepped over, not handed on (watched: {watched})"
            );
        }
    }

    #[test]
    fn a_pending_watch_shortens_a_wait_the_caller_made_long() {
        // The caller names five seconds; the watch owes a re-query when its
        // window closes, and the poll has to come back in time for it.
        let source = FakeTerminal::scripted("q");
        let mut watch = Watch::new(dark(), Instant::now());
        watch.absorb(&notified(), Instant::now());
        let mut out = Vec::new();
        let mut theme = None;

        let event = pump(
            &source,
            &mut out,
            Some(&mut watch),
            &mut theme,
            Some(Duration::from_secs(5)),
        )
        .expect("a scripted source cannot fail");

        assert_eq!(event, Some(SessionEvent::Input(typed('q'))));
        let shortened = source.poll_at(0).expect("the wait is bounded");
        assert!(
            shortened <= DEBOUNCE,
            "the watch's deadline was not folded into the wait: {shortened:?}"
        );
    }

    #[test]
    fn the_change_reported_is_the_change_remembered() {
        // A caller that reads the theme after the event must see the theme the
        // event carried.
        let mut watch = watch_owing_a_re_query();
        watch
            .step(&mut Vec::new(), Instant::now())
            .expect("writing to a vector cannot fail");
        let source = FakeTerminal::scripted(LIGHT);
        let mut out = Vec::new();
        let mut theme = None;

        let event = pump(&source, &mut out, Some(&mut watch), &mut theme, None)
            .expect("a scripted source cannot fail");

        let solved = TerminalColors {
            background: Color::Rgb(253, 246, 227),
            foreground: Color::Rgb(101, 123, 131),
        }
        .theme();
        assert_eq!(
            event,
            Some(SessionEvent::ThemeChanged(solved)),
            "the theme is solved from what the terminal just said"
        );
        assert_eq!(theme, Some(solved), "and the session answers with it");
    }

    #[test]
    fn a_re_query_that_cannot_be_written_is_an_error() {
        // The contract `Session::next` states: a terminal that will not take
        // the re-query is a terminal the app cannot go on with.
        let mut watch = watch_owing_a_re_query();
        let source = FakeTerminal::scripted("q");
        let mut theme = None;

        let result = pump(
            &source,
            &mut Unwritable,
            Some(&mut watch),
            &mut theme,
            Some(Duration::from_secs(5)),
        );

        assert!(
            matches!(&result, Err(error) if error.kind() == io::ErrorKind::BrokenPipe),
            "the write failure is the caller's to see: {result:?}"
        );
    }

    #[test]
    fn nothing_is_switched_on_that_was_not_asked_for() {
        let bare = modes(SessionOptions::new(), false);

        assert_eq!(
            bare,
            vec![M::ClearAndEnableAlternateScreen],
            "a terminal keeps its own mouse and paste until an app asks"
        );
    }

    #[test]
    fn each_option_brings_only_its_own_modes() {
        let mouse = modes(SessionOptions::new().mouse(), false);
        let paste = modes(SessionOptions::new().paste(), false);

        assert!(mouse.contains(&M::SGRMouse) && !mouse.contains(&M::BracketedPaste));
        assert!(paste.contains(&M::BracketedPaste) && !paste.contains(&M::SGRMouse));
    }

    #[test]
    fn the_subscription_goes_on_last_so_it_comes_off_first() {
        let unanswered = modes(SessionOptions::new().mouse().paste(), false);
        let subscribed = modes(SessionOptions::new().mouse().paste(), true);

        assert!(
            !unanswered.contains(&M::Theme),
            "a terminal that did not answer is not subscribed to"
        );
        assert_eq!(
            subscribed.last(),
            Some(&M::Theme),
            "restoring walks the list backwards, so last on is first off"
        );
        assert_eq!(
            subscribed.first(),
            Some(&M::ClearAndEnableAlternateScreen),
            "and the screen the user came from is the last thing given back"
        );
    }

    #[test]
    fn following_the_terminal_turns_on_focus_reporting_too() {
        let unanswered = modes(SessionOptions::new().mouse(), false);
        let subscribed = modes(SessionOptions::new().mouse(), true);

        assert!(
            !unanswered.contains(&M::FocusTracking),
            "a session with no re-query has nothing for focus to trigger"
        );
        assert!(
            subscribed.contains(&M::FocusTracking),
            "focus is the second trigger for a re-query"
        );
    }

    #[test]
    fn restoring_switches_the_subscription_off_before_anything_else() {
        let modes = modes(SessionOptions::new().mouse().paste(), true);
        let mut written = Vec::new();

        restore_modes(&mut written, &modes).expect("a vector accepts every write");

        let written = String::from_utf8(written).expect("escape sequences are ASCII");
        let subscription_off = written
            .find("\x1b[?2031l")
            .expect("the subscription is switched off");
        let screen_back = written
            .find("\x1b[?1049l")
            .expect("the alternate screen is left");

        assert!(
            subscription_off < screen_back,
            "no change may be reported into a terminal that has started being \
             put back: {written:?}"
        );
        assert!(
            written.ends_with("\x1b[?2026l\x1b[?25h"),
            "a frame cut off mid-way is shown, and the cursor is visible again \
             at the end: {written:?}"
        );
    }

    /// The panic hook is process-global and never removed, so it must go quiet
    /// once its session is over: a later panic would otherwise write mode
    /// resets into a terminal the app has already handed back, or into a
    /// session opened after it.
    #[test]
    fn the_panic_hook_restores_only_while_its_session_is_live() {
        let live = Arc::new(AtomicBool::new(true));
        let hook = panic_restore::<Vec<u8>>(
            Arc::clone(&live),
            Owed {
                pointer: Arc::new(AtomicBool::new(true)),
                progress: Arc::new(AtomicBool::new(true)),
                title: Arc::new(AtomicBool::new(true)),
                keyboard: Arc::new(AtomicBool::new(true)),
                program_status: Arc::new(Mutex::new(Records::from([(
                    String::new(),
                    ProgramStatus::new(ProgramState::Working { progress: None }),
                )]))),
            },
            modes(SessionOptions::new(), false),
        );

        let mut during = Vec::new();
        hook(&mut during);
        assert!(
            during
                .starts_with(b"\x1b]22;<\x1b\\\x1b]22;\x1b\\\x1b]9;4;0\x1b\\\x1b[23;2t\x1b]7501;state=idle\x1b\\\x1b[<1u\x1b[?1049l"),
            "a live session's pointer, progress, title, program status, keyboard flags, and modes \
                 are restored: {during:?}"
        );

        live.store(false, Ordering::Relaxed);
        let mut after = Vec::new();
        hook(&mut after);
        assert!(
            after.is_empty(),
            "an ended session writes nothing: {after:?}"
        );
    }

    /// `CSI > 15 u` on the way in — disambiguation, event types, alternate
    /// keys, and every key as an escape code — and `CSI < 1 u` once on the
    /// way out, nothing for a session that never pushed.
    #[test]
    fn the_keyboard_flags_are_pushed_then_popped_once() {
        let pushed = AtomicBool::new(false);
        let mut written = Vec::new();
        restore_keyboard(&mut written, &pushed).expect("a vector accepts every write");
        assert!(written.is_empty(), "{written:?}");

        push_keyboard(&mut written, &pushed).expect("a vector accepts every write");
        restore_keyboard(&mut written, &pushed).expect("a vector accepts every write");
        restore_keyboard(&mut written, &pushed).expect("a vector accepts every write");
        assert_eq!(written, b"\x1b[>15u\x1b[<1u");
    }

    /// A panic restores in the hook and then again as the session unwinds.
    /// The flags are popped once, and before the alternate screen is left:
    /// each screen keeps its own stack, so a pop after it would take an entry
    /// the shell pushed.
    #[test]
    fn a_panic_then_the_drop_pop_the_keyboard_flags_once_on_the_alternate_screen() {
        let live = Arc::new(AtomicBool::new(true));
        let pushed = Arc::new(AtomicBool::new(true));
        let session_modes = modes(SessionOptions::new().key_releases(), false);
        let hook = panic_restore::<Vec<u8>>(
            Arc::clone(&live),
            Owed {
                pointer: Arc::new(AtomicBool::new(false)),
                progress: Arc::new(AtomicBool::new(false)),
                title: Arc::new(AtomicBool::new(false)),
                keyboard: Arc::clone(&pushed),
                program_status: Arc::default(),
            },
            session_modes.clone(),
        );

        let mut written = Vec::new();
        hook(&mut written);
        // What `Drop` does next, on the same terminal.
        live.store(false, Ordering::Relaxed);
        restore_keyboard(&mut written, &pushed).expect("a vector accepts every write");
        restore_modes(&mut written, &session_modes).expect("a vector accepts every write");

        let written = String::from_utf8(written).expect("escape sequences are ASCII");
        assert_eq!(written.matches("\x1b[<1u").count(), 1, "{written:?}");
        assert!(
            written.starts_with("\x1b[<1u\x1b[?1049l"),
            "the pop comes before the screen is left: {written:?}"
        );
    }

    /// What a kitty-protocol terminal sends under the pushed flags, read the
    /// way the session reads it and converted for the runtime. Releases of
    /// text keys arrive, and every key an app already handles still means
    /// what it did — Shift+a is still `A`, Ctrl+C still Ctrl+C.
    #[test]
    fn keys_under_the_pushed_flags_still_mean_what_they_did() {
        use crate::runtime::{Event, KeyCode, KeyEvent, Modifiers};

        let read = |bytes: &str| {
            let mut parser = termina::Parser::default();
            parser.parse(bytes.as_bytes(), false);
            let event = parser.pop().expect("one sequence is one event");
            assert!(parser.pop().is_none(), "{bytes:?} is one event");
            Event::try_from(event).ok()
        };
        let press = |code| Some(Event::Key(KeyEvent::new(code)));
        let release = |code| Some(Event::KeyRelease(KeyEvent::new(code)));
        let ctrl = |code| {
            Some(Event::Key(KeyEvent {
                code,
                modifiers: Modifiers {
                    ctrl: true,
                    ..Modifiers::NONE
                },
            }))
        };
        let shift = |code| {
            Some(Event::Key(KeyEvent {
                code,
                modifiers: Modifiers {
                    shift: true,
                    ..Modifiers::NONE
                },
            }))
        };

        for (sent, expected) in [
            ("\x1b[119u", press(KeyCode::Char('w'))),
            (
                "\x1b[119;1:2u",
                Some(Event::KeyRepeat(KeyEvent::new(KeyCode::Char('w')))),
            ),
            ("\x1b[119;1:3u", release(KeyCode::Char('w'))),
            ("\x1b[32u", press(KeyCode::Char(' '))),
            ("\x1b[97:65;2u", press(KeyCode::Char('A'))),
            ("\x1b[49:33;2u", press(KeyCode::Char('!'))),
            ("\x1b[13u", press(KeyCode::Enter)),
            ("\x1b[13;1:3u", release(KeyCode::Enter)),
            ("\x1b[9u", press(KeyCode::Tab)),
            ("\x1b[9;2u", shift(KeyCode::BackTab)),
            ("\x1b[127u", press(KeyCode::Backspace)),
            ("\x1b[27u", press(KeyCode::Esc)),
            ("\x1b[99;5u", ctrl(KeyCode::Char('c'))),
            ("\x1b[A", press(KeyCode::Up)),
            ("\x1b[1;1:3A", release(KeyCode::Up)),
            ("\x1b[3;1:3~", release(KeyCode::Delete)),
            // Caps Lock comes beside the unshifted key; Shift undoes it.
            ("\x1b[97;65u", press(KeyCode::Char('A'))),
            ("\x1b[97:65;66u", press(KeyCode::Char('a'))),
            ("\x1b[97;65:3u", release(KeyCode::Char('A'))),
            ("\x1b[49;65u", press(KeyCode::Char('1'))),
            // It types letters, not chords.
            ("\x1b[113;69u", ctrl(KeyCode::Char('q'))),
            (
                "\x1b[113;67u",
                Some(Event::Key(KeyEvent {
                    code: KeyCode::Char('q'),
                    modifiers: Modifiers {
                        alt: true,
                        ..Modifiers::NONE
                    },
                })),
            ),
            // Super, Hyper, and Meta chords are not the bare key: Cmd+l must
            // not type an `l`.
            ("\x1b[108;9u", None),
            ("\x1b[108;17u", None),
            ("\x1b[108;33u", None),
            ("\x1b[108;9:3u", None),
            // Modifier keys are reported too, and have no place in the
            // runtime's vocabulary.
            ("\x1b[57441;2u", None),
            ("\x1b[57441;1:3u", None),
        ] {
            assert_eq!(read(sent), expected, "{sent:?}");
        }
    }
}
