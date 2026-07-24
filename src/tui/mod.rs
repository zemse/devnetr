//! The devnetr terminal dashboard.
//!
//! Modelled on the dora block explorer: a chain stat bar, the network's
//! identity and fork schedule, recent epochs and slots, then a per-node view.
//!
//! The crate is split so the terminal is only involved at the edge. [`render`]
//! is a pure function of [`AppState`], and [`AppState::on_key`] is a plain state
//! transition, so both are testable against a `TestBackend` with no tty.

mod app;
mod demo;
mod format;
mod ui;

use std::io::{self, Stdout};
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

pub use app::{Action, AppState, LogStream, Poll, Polled, Screen, LOG_TAIL_LINES};
pub use demo::{demo_logs, demo_snapshot, demo_summary};
pub use ui::render;

/// How often the snapshot source is asked for fresh data. One slot is 12s on a
/// mainnet-like devnet, so a second is fast enough to look live and slow enough
/// not to hammer the daemon.
const REFRESH: Duration = Duration::from_millis(1_000);

/// How long a frame waits for a key before it redraws anyway.
const TICK: Duration = Duration::from_millis(100);

type Tui = Terminal<CrosstermBackend<Stdout>>;

/// Which screen the dashboard opens on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// Watching one named devnet, for `up` and for an explicit `-n`.
    Devnet(String),
    /// On the devnet list, which is also the empty state.
    Pick,
}

/// Run the dashboard until the user quits.
///
/// `poll` answers whatever the dashboard is currently asking for; what that is
/// changes as the user enters and leaves devnets. It is called once before the
/// terminal is touched and then once per refresh. A failing poll during the
/// session is reported in the frame rather than ending it. The terminal is
/// restored on every exit path, including an error, so a failure never leaves
/// the user's shell in raw mode.
pub fn run<F>(start: Start, mut poll: F) -> Result<()>
where
    F: FnMut(Poll) -> Result<Polled>,
{
    let mut state = match start {
        Start::Devnet(name) => AppState::attaching(name),
        Start::Pick => AppState::picking(),
    };

    // Fetch before touching the terminal: a source that cannot answer at all,
    // or a named devnet that is not running, should fail as a plain CLI error
    // rather than a blank alternate screen. Answering "no devnets" is not a
    // failure, and lands on the empty state like any other frame.
    for request in state.requests() {
        let first = poll(request.clone())?;
        state.apply(&request, first);
    }

    let mut terminal = init_terminal()?;
    let result = event_loop(&mut terminal, &mut state, &mut poll);
    let restored = restore_terminal(&mut terminal);
    result.and(restored)
}

fn event_loop<F>(terminal: &mut Tui, state: &mut AppState, poll: &mut F) -> Result<()>
where
    F: FnMut(Poll) -> Result<Polled>,
{
    let mut last_refresh = Instant::now();
    loop {
        terminal.draw(|frame| render(frame, state))?;

        if event::poll(TICK)? {
            if let Event::Key(key) = event::read()? {
                // Windows reports press and release; acting on both would move
                // the selection twice per keystroke.
                if key.kind == KeyEventKind::Press {
                    let before = state.requests();
                    if state.on_key(key) == Action::Quit {
                        return Ok(());
                    }
                    // Entering or leaving a devnet changes the question, and
                    // waiting out the refresh interval to ask it would leave
                    // the new screen blank for up to a second.
                    if state.requests() != before {
                        refresh(state, poll);
                        last_refresh = Instant::now();
                    }
                }
            }
        }

        if last_refresh.elapsed() >= REFRESH {
            refresh(state, poll);
            last_refresh = Instant::now();
        }
    }
}

/// Ask the source for whatever the current screen needs.
///
/// A failure is reported in the frame rather than ending the session. The
/// source is a daemon over a socket, so a single slow or dropped poll is an
/// ordinary event, and tearing the dashboard down for one would be worse than
/// showing stale data clearly labelled as stale.
fn refresh<F>(state: &mut AppState, poll: &mut F)
where
    F: FnMut(Poll) -> Result<Polled>,
{
    for request in state.requests() {
        match poll(request.clone()) {
            Ok(polled) => state.apply(&request, polled),
            // Stopping at the first failure keeps one dead poll from counting
            // as several against the staleness banner.
            Err(e) => {
                state.set_error(format!("{e:#}"));
                return;
            }
        }
    }
}

fn init_terminal() -> Result<Tui> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    Ok(Terminal::new(CrosstermBackend::new(stdout))?)
}

fn restore_terminal(terminal: &mut Tui) -> Result<()> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}
