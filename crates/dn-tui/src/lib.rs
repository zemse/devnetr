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
use dn_core::DevnetSnapshot;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

pub use app::{Action, AppState, Screen};
pub use demo::demo_snapshot;
pub use ui::render;

/// How often the snapshot source is asked for fresh data. One slot is 12s on a
/// mainnet-like devnet, so a second is fast enough to look live and slow enough
/// not to hammer the daemon.
const REFRESH: Duration = Duration::from_millis(1_000);

/// How long a frame waits for a key before it redraws anyway.
const TICK: Duration = Duration::from_millis(100);

type Tui = Terminal<CrosstermBackend<Stdout>>;

/// Run the dashboard until the user quits.
///
/// `poll` is called for the initial snapshot and then once per refresh; a
/// failing poll aborts the loop rather than showing data that is silently
/// stale. The terminal is restored on every exit path, including an error, so a
/// failure never leaves the user's shell in raw mode.
pub fn run<F>(mut poll: F) -> Result<()>
where
    F: FnMut() -> Result<DevnetSnapshot>,
{
    // Fetch before touching the terminal: a source that cannot produce even one
    // snapshot should fail as a plain CLI error, not a blank alternate screen.
    let mut state = AppState::new(poll()?);

    let mut terminal = init_terminal()?;
    let result = event_loop(&mut terminal, &mut state, &mut poll);
    let restored = restore_terminal(&mut terminal);
    result.and(restored)
}

fn event_loop<F>(terminal: &mut Tui, state: &mut AppState, poll: &mut F) -> Result<()>
where
    F: FnMut() -> Result<DevnetSnapshot>,
{
    let mut last_refresh = Instant::now();
    loop {
        terminal.draw(|frame| render(frame, state))?;

        if event::poll(TICK)? {
            if let Event::Key(key) = event::read()? {
                // Windows reports press and release; acting on both would move
                // the selection twice per keystroke.
                if key.kind == KeyEventKind::Press && state.on_key(key) == Action::Quit {
                    return Ok(());
                }
            }
        }

        if last_refresh.elapsed() >= REFRESH {
            // A failed refresh is reported in the frame rather than ending the
            // session. The source is a daemon over a socket now, so a single
            // slow or dropped poll is an ordinary event, and tearing the
            // dashboard down for one would be worse than showing stale data
            // clearly labelled as stale.
            match poll() {
                Ok(snapshot) => state.update(snapshot),
                Err(e) => state.set_error(format!("{e:#}")),
            }
            last_refresh = Instant::now();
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
