//! Screen and selection state.
//!
//! Kept free of any terminal or ratatui type so key handling can be tested as
//! plain state transitions, and so [`crate::render`] stays a pure function of
//! this struct.

use crossterm::event::KeyCode;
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
}

impl AppState {
    pub fn new(snapshot: DevnetSnapshot) -> Self {
        AppState {
            snapshot,
            screen: Screen::Overview,
            selected: 0,
        }
    }

    /// Swap in fresh data without moving the cursor out from under the user.
    ///
    /// The selection follows the index rather than the node id: node lists are
    /// stable for the life of a devnet, and an id lookup would silently jump
    /// the cursor when a node is renamed.
    pub fn update(&mut self, snapshot: DevnetSnapshot) {
        self.snapshot = snapshot;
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

    pub fn on_key(&mut self, key: KeyCode) -> Action {
        match key {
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

        app.on_key(KeyCode::Char('k'));
        assert_eq!(app.selected_index(), 0, "up at the top must not wrap");

        for _ in 0..(last + 5) {
            app.on_key(KeyCode::Char('j'));
        }
        assert_eq!(app.selected_index(), last, "down at the end must not wrap");
    }

    #[test]
    fn update_keeps_the_selection_but_clamps_to_the_new_node_list() {
        let mut app = AppState::new(demo_snapshot());
        app.on_key(KeyCode::End);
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
        app.on_key(KeyCode::Enter);
        assert_eq!(app.screen(), Screen::Overview);

        app.on_key(KeyCode::Char('2'));
        app.on_key(KeyCode::Enter);
        assert_eq!(app.screen(), Screen::NodeDetail);
        assert!(app.selected_node().is_some());

        app.on_key(KeyCode::Esc);
        assert_eq!(app.screen(), Screen::Nodes);
        app.on_key(KeyCode::Esc);
        assert_eq!(app.screen(), Screen::Overview);
    }

    #[test]
    fn enter_on_an_empty_devnet_stays_on_the_list() {
        let mut snapshot = demo_snapshot();
        snapshot.nodes.clear();
        let mut app = AppState::new(snapshot);
        app.on_key(KeyCode::Char('2'));
        app.on_key(KeyCode::Enter);
        assert_eq!(app.screen(), Screen::Nodes);
        assert!(app.selected_node().is_none());
    }

    #[test]
    fn tab_cycles_and_q_quits() {
        let mut app = AppState::new(demo_snapshot());
        assert_eq!(app.on_key(KeyCode::Tab), Action::None);
        assert_eq!(app.screen(), Screen::Nodes);
        app.on_key(KeyCode::Tab);
        assert_eq!(app.screen(), Screen::Overview);
        assert_eq!(app.on_key(KeyCode::Char('q')), Action::Quit);
    }

    #[test]
    fn epoch_progress_survives_a_zero_length_epoch() {
        let mut snapshot = demo_snapshot();
        snapshot.slots_per_epoch = 0;
        let app = AppState::new(snapshot);
        assert_eq!(app.epoch_progress(), (0, 0));
    }
}
