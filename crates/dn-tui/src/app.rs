//! Screen and selection state.
//!
//! Kept free of any terminal or ratatui type so key handling can be tested as
//! plain state transitions, and so [`crate::render`] stays a pure function of
//! this struct.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use dn_core::{DevnetSnapshot, NodeSnapshot};

/// Which screen is in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Overview,
    Nodes,
    NodeDetail,
}

impl Screen {
    pub fn title(&self) -> &'static str {
        match self {
            Screen::Overview => "overview",
            Screen::Nodes => "nodes",
            Screen::NodeDetail => "node detail",
        }
    }
}

/// What the caller should do after a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    None,
    Quit,
}

/// Everything the renderer needs: one snapshot plus where the user is.
#[derive(Clone, Debug)]
pub struct AppState {
    snapshot: DevnetSnapshot,
    screen: Screen,
    /// Index into `snapshot.nodes`, always clamped to a valid row when there is
    /// at least one node.
    selected: usize,
    /// Why the last refresh failed, if it did.
    ///
    /// Held rather than propagated so a dropped poll degrades to a labelled
    /// stale frame instead of tearing the dashboard down.
    error: Option<String>,
    /// Consecutive failed refreshes, so the banner can say how stale this is.
    stale_refreshes: u32,
}

impl AppState {
    pub fn new(snapshot: DevnetSnapshot) -> Self {
        AppState {
            snapshot,
            screen: Screen::Overview,
            selected: 0,
            error: None,
            stale_refreshes: 0,
        }
    }

    /// Record a failed refresh, keeping the last good snapshot on screen.
    pub fn set_error(&mut self, message: String) {
        self.error = Some(message);
        self.stale_refreshes = self.stale_refreshes.saturating_add(1);
    }

    /// The current refresh failure, if the last one failed.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// How many refreshes in a row have failed.
    pub fn stale_refreshes(&self) -> u32 {
        self.stale_refreshes
    }

    /// Swap in fresh data without moving the cursor out from under the user.
    ///
    /// The selection follows the index rather than the node id: node lists are
    /// stable for the life of a devnet, and an id lookup would silently jump
    /// the cursor when a node is renamed.
    pub fn update(&mut self, snapshot: DevnetSnapshot) {
        self.snapshot = snapshot;
        self.error = None;
        self.stale_refreshes = 0;
        self.clamp_selection();
    }

    pub fn snapshot(&self) -> &DevnetSnapshot {
        &self.snapshot
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected_node(&self) -> Option<&NodeSnapshot> {
        self.snapshot.nodes.get(self.selected)
    }

    /// Handle a key press.
    ///
    /// Takes the whole event rather than just the code because raw mode turns
    /// off `ISIG`: the terminal stops translating ctrl-c into `SIGINT` and
    /// delivers it as an ordinary key instead. Without the modifiers, ctrl-c is
    /// indistinguishable from a bare `c` and the dashboard silently ignores the
    /// most common way anyone tries to leave a full-screen program.
    pub fn on_key(&mut self, key: KeyEvent) -> Action {
        // ctrl-d is the other reflex, and neither should be confused with the
        // plain letters, which are free for future bindings.
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('d'))
        {
            return Action::Quit;
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Char('Q') => return Action::Quit,
            KeyCode::Char('1') => self.screen = Screen::Overview,
            KeyCode::Char('2') => self.screen = Screen::Nodes,
            KeyCode::Tab | KeyCode::BackTab => {
                self.screen = match self.screen {
                    Screen::Overview => Screen::Nodes,
                    // Tab out of a detail view returns to the top level instead
                    // of bouncing between the list and the detail.
                    Screen::Nodes | Screen::NodeDetail => Screen::Overview,
                }
            }
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(-1),
            KeyCode::Home | KeyCode::Char('g') => self.selected = 0,
            KeyCode::End | KeyCode::Char('G') => self.selected = self.last_index(),
            // Detail is a drill-down from the list, so it opens from there and
            // only when there is a node under the cursor.
            KeyCode::Enter if self.screen == Screen::Nodes && !self.snapshot.nodes.is_empty() => {
                self.screen = Screen::NodeDetail
            }
            KeyCode::Esc => {
                self.screen = match self.screen {
                    Screen::NodeDetail => Screen::Nodes,
                    Screen::Nodes | Screen::Overview => Screen::Overview,
                }
            }
            _ => {}
        }
        Action::None
    }

    /// Slots elapsed in the current epoch, and the epoch length.
    ///
    /// Derived from the wall slot, not the head, so a stalled devnet still
    /// shows the epoch boundary approaching.
    pub fn epoch_progress(&self) -> (u64, u64) {
        let per = self.snapshot.slots_per_epoch;
        if per == 0 {
            return (0, 0);
        }
        (self.snapshot.wall_slot % per, per)
    }

    /// Seconds since genesis, inferred from the wall slot.
    ///
    /// `DevnetSnapshot` carries no observation timestamp, and reading the
    /// system clock here would make frames untestable, so the wall slot (which
    /// the daemon already derives from the clock) stands in for "now".
    pub fn genesis_age_secs(&self) -> u64 {
        self.snapshot.genesis_age_secs()
    }

    fn last_index(&self) -> usize {
        self.snapshot.nodes.len().saturating_sub(1)
    }

    fn move_selection(&mut self, delta: isize) {
        let last = self.last_index() as isize;
        // Clamp rather than wrap: holding `j` should rest at the last node, not
        // silently loop back to the first.
        self.selected = (self.selected as isize + delta).clamp(0, last) as usize;
    }

    fn clamp_selection(&mut self) {
        self.selected = self.selected.min(self.last_index());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo_snapshot;

    #[test]
    fn selection_clamps_at_both_ends() {
        let mut app = AppState::new(demo_snapshot());
        let last = app.snapshot().nodes.len() - 1;
        assert!(last > 0, "the demo needs several nodes to be a useful test");

        app.on_key(KeyCode::Char('k').into());
        assert_eq!(app.selected_index(), 0, "up at the top must not wrap");

        for _ in 0..(last + 5) {
            app.on_key(KeyCode::Char('j').into());
        }
        assert_eq!(app.selected_index(), last, "down at the end must not wrap");
    }

    #[test]
    fn update_keeps_the_selection_but_clamps_to_the_new_node_list() {
        let mut app = AppState::new(demo_snapshot());
        app.on_key(KeyCode::End.into());
        let last = app.selected_index();
        assert!(last > 0);

        app.update(demo_snapshot());
        assert_eq!(
            app.selected_index(),
            last,
            "a refresh must not move the cursor"
        );

        let mut shrunk = demo_snapshot();
        shrunk.nodes.truncate(1);
        app.update(shrunk);
        assert_eq!(app.selected_index(), 0);
    }

    #[test]
    fn enter_only_opens_detail_from_the_node_list() {
        let mut app = AppState::new(demo_snapshot());
        app.on_key(KeyCode::Enter.into());
        assert_eq!(app.screen(), Screen::Overview);

        app.on_key(KeyCode::Char('2').into());
        app.on_key(KeyCode::Enter.into());
        assert_eq!(app.screen(), Screen::NodeDetail);
        assert!(app.selected_node().is_some());

        app.on_key(KeyCode::Esc.into());
        assert_eq!(app.screen(), Screen::Nodes);
        app.on_key(KeyCode::Esc.into());
        assert_eq!(app.screen(), Screen::Overview);
    }

    #[test]
    fn enter_on_an_empty_devnet_stays_on_the_list() {
        let mut snapshot = demo_snapshot();
        snapshot.nodes.clear();
        let mut app = AppState::new(snapshot);
        app.on_key(KeyCode::Char('2').into());
        app.on_key(KeyCode::Enter.into());
        assert_eq!(app.screen(), Screen::Nodes);
        assert!(app.selected_node().is_none());
    }

    #[test]
    fn tab_cycles_and_q_quits() {
        let mut app = AppState::new(demo_snapshot());
        assert_eq!(app.on_key(KeyCode::Tab.into()), Action::None);
        assert_eq!(app.screen(), Screen::Nodes);
        app.on_key(KeyCode::Tab.into());
        assert_eq!(app.screen(), Screen::Overview);
        assert_eq!(app.on_key(KeyCode::Char('q').into()), Action::Quit);
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    /// Raw mode turns off `ISIG`, so ctrl-c never becomes a `SIGINT` and the
    /// dashboard has to recognise it as a key or it cannot be left the way
    /// almost everyone first tries.
    #[test]
    fn ctrl_c_and_ctrl_d_quit() {
        let mut app = AppState::new(demo_snapshot());
        assert_eq!(app.on_key(ctrl('c')), Action::Quit);
        assert_eq!(app.on_key(ctrl('d')), Action::Quit);
    }

    /// The modifier has to be what distinguishes them, or ctrl-c would quit by
    /// accident through the plain-letter path and every future letter binding
    /// would inherit the same trap.
    #[test]
    fn the_plain_letters_are_not_quit() {
        let mut app = AppState::new(demo_snapshot());
        assert_eq!(app.on_key(KeyCode::Char('c').into()), Action::None);
        assert_eq!(app.on_key(KeyCode::Char('d').into()), Action::None);
        // ...and an unrelated modifier does not turn them into one either.
        let alt_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::ALT);
        assert_eq!(app.on_key(alt_c), Action::None);
    }

    #[test]
    fn a_failed_refresh_keeps_the_last_good_frame() {
        let mut app = AppState::new(demo_snapshot());
        let before = app.snapshot().head_slot;

        app.set_error("connection refused".into());
        assert_eq!(app.error(), Some("connection refused"));
        assert_eq!(app.stale_refreshes(), 1);
        assert_eq!(
            app.snapshot().head_slot,
            before,
            "the last good data must survive a failed poll"
        );

        app.set_error("still refused".into());
        assert_eq!(app.stale_refreshes(), 2, "staleness accumulates");

        app.update(demo_snapshot());
        assert_eq!(app.error(), None, "a good poll clears the banner");
        assert_eq!(app.stale_refreshes(), 0);
    }

    #[test]
    fn navigation_still_works_while_the_source_is_down() {
        // The dashboard is most useful exactly when something is broken, so a
        // dead daemon must not freeze the keyboard too.
        let mut app = AppState::new(demo_snapshot());
        app.set_error("connection refused".into());
        app.on_key(KeyCode::Char('2').into());
        assert_eq!(app.screen(), Screen::Nodes);
        app.on_key(KeyCode::Char('j').into());
        assert_eq!(app.selected_index(), 1);
    }

    #[test]
    fn epoch_progress_survives_a_zero_length_epoch() {
        let mut snapshot = demo_snapshot();
        snapshot.slots_per_epoch = 0;
        let app = AppState::new(snapshot);
        assert_eq!(app.epoch_progress(), (0, 0));
    }
}
