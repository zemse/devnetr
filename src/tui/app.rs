//! Screen and selection state.
//!
//! Kept free of any terminal or ratatui type so key handling can be tested as
//! plain state transitions, and so [`crate::tui::render`] stays a pure function of
//! this struct.

use crate::core::{DevnetSnapshot, DevnetSummary, NodeSnapshot};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What the dashboard wants from its source next.
///
/// The dashboard asks for different things at different moments, so the source
/// cannot simply be "a function returning a snapshot": on the picker there may
/// be no devnet to snapshot at all, and there is no snapshot that can express
/// that. The source stays ignorant of where the data comes from, which is what
/// keeps `--demo` working.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Poll {
    /// Every devnet that is running.
    List,
    /// One devnet's current state.
    Snapshot(String),
    /// The tail of one process's log file.
    Logs {
        devnet: String,
        node: String,
        stream: LogStream,
        /// How many lines from the end. Asked for rather than left to the
        /// source, so where the log is read from stays the source's business
        /// and how much of it is shown stays the dashboard's.
        lines: usize,
    },
}

/// How much of a log the detail screen keeps in hand.
///
/// More than fits on screen, so scrollback is there the moment the pane learns
/// to scroll, and small enough that a poll a second costs nothing.
pub const LOG_TAIL_LINES: usize = 200;

/// Which of a node's three processes the log pane is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogStream {
    /// The beacon node, where a devnet that is not progressing says so first.
    #[default]
    Cl,
    El,
    Vc,
}

impl LogStream {
    pub fn as_str(&self) -> &'static str {
        match self {
            LogStream::Cl => "cl",
            LogStream::El => "el",
            LogStream::Vc => "vc",
        }
    }

    fn next(self) -> LogStream {
        match self {
            LogStream::Cl => LogStream::El,
            LogStream::El => LogStream::Vc,
            LogStream::Vc => LogStream::Cl,
        }
    }
}

/// What a source answered with.
#[derive(Clone, Debug, PartialEq)]
pub enum Polled {
    /// Every devnet the source knows about.
    ///
    /// `reachable` is false when the source answered with no daemon behind it.
    /// An empty list means "nothing is running" in one case and "nothing could
    /// be running" in the other, and the header has to tell them apart: with no
    /// daemon at all it would otherwise report a connection that does not
    /// exist, which is worse than reporting nothing.
    List {
        devnets: Vec<DevnetSummary>,
        reachable: bool,
    },
    Logs(Vec<String>),
    /// Boxed for the reason the daemon boxes it too: a snapshot dwarfs every
    /// other variant, and an enum is as large as its largest member.
    Snapshot(Box<DevnetSnapshot>),
}

impl Poll {
    fn describe(&self) -> String {
        match self {
            Poll::List => "the devnet list".to_string(),
            Poll::Snapshot(name) => format!("a snapshot of '{name}'"),
            Poll::Logs { node, stream, .. } => {
                format!("the {} log of '{node}'", stream.as_str())
            }
        }
    }
}

impl Polled {
    fn describe(&self) -> &'static str {
        match self {
            Polled::List { .. } => "a devnet list",
            Polled::Logs(_) => "a log tail",
            Polled::Snapshot(_) => "a snapshot",
        }
    }
}

/// Which screen is in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    /// The devnets that are running, and the empty state when there are none.
    Picker,
    #[default]
    Overview,
    Nodes,
    NodeDetail,
}

impl Screen {
    pub fn title(&self) -> &'static str {
        match self {
            Screen::Picker => "devnets",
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

/// Everything the renderer needs: what the source last said plus where the user
/// is.
#[derive(Clone, Debug)]
pub struct AppState {
    /// The devnets the source last listed, which is what the picker draws.
    devnets: Vec<DevnetSummary>,
    /// The devnet on screen. Absent on the picker, and for the frame between
    /// entering a devnet and its first snapshot arriving.
    snapshot: Option<DevnetSnapshot>,
    /// Which devnet the snapshot polls name.
    ///
    /// Held apart from the snapshot because it outlives it: a devnet that has
    /// stopped answering still has to be named, both in the header and in the
    /// next poll.
    attached: Option<String>,
    screen: Screen,
    /// Index into `snapshot.nodes`, always clamped to a valid row when there is
    /// at least one node.
    selected: usize,
    /// Index into `devnets`, the picker's cursor.
    picked: usize,
    /// The tail of the selected node's log, as of the last poll.
    logs: Vec<String>,
    /// Which process's log the detail screen is showing.
    log_stream: LogStream,
    /// Whether the first devnet to appear should be entered without a keypress.
    ///
    /// True only while the dashboard has never had a devnet to show. Backing
    /// out of one clears it, or stopping and restarting a devnet elsewhere
    /// would drag the user out of the picker they deliberately went back to.
    auto_enter: bool,
    /// Whether anything was actually behind the last answer.
    ///
    /// A source with no daemon to ask still answers the list, with nothing in
    /// it, because "no daemon" and "no devnets" mean the same thing to the
    /// picker: sit on the empty state and keep asking. They do not mean the
    /// same thing in the header, which would otherwise report a healthy
    /// connection to a daemon that is not running.
    ///
    /// Starts true and is corrected by the first poll a moment later. The
    /// alternative, starting false, spends the first frame accusing a daemon
    /// that is fine of being down.
    source_reachable: bool,
    /// Why the last refresh failed, if it did.
    ///
    /// Held rather than propagated so a dropped poll degrades to a labelled
    /// stale frame instead of tearing the dashboard down.
    error: Option<String>,
    /// Consecutive failed refreshes, so the banner can say how stale this is.
    stale_refreshes: u32,
}

impl AppState {
    /// Watching one devnet.
    pub fn new(snapshot: DevnetSnapshot) -> Self {
        let mut state = AppState::attaching(snapshot.name.clone());
        state.snapshot = Some(snapshot);
        state
    }

    /// Attached to a devnet whose first snapshot has not arrived yet.
    pub fn attaching(name: String) -> Self {
        AppState {
            devnets: Vec::new(),
            snapshot: None,
            attached: Some(name),
            screen: Screen::Overview,
            selected: 0,
            picked: 0,
            logs: Vec::new(),
            log_stream: LogStream::default(),
            auto_enter: false,
            source_reachable: true,
            error: None,
            stale_refreshes: 0,
        }
    }

    /// On the picker, with nothing listed yet.
    pub fn picking() -> Self {
        AppState {
            devnets: Vec::new(),
            snapshot: None,
            attached: None,
            screen: Screen::Picker,
            selected: 0,
            picked: 0,
            logs: Vec::new(),
            log_stream: LogStream::default(),
            auto_enter: true,
            source_reachable: true,
            error: None,
            stale_refreshes: 0,
        }
    }

    /// What the source should be asked for, given where the user is.
    ///
    /// More than one thing on the detail screen, which wants a log tail as well
    /// as the numbers. Ordered, and applied in order, so a failure part way
    /// through leaves the earlier answers in place.
    pub fn requests(&self) -> Vec<Poll> {
        let Some(name) = &self.attached else {
            return vec![Poll::List];
        };
        let mut requests = vec![Poll::Snapshot(name.clone())];
        if self.screen == Screen::NodeDetail {
            if let Some(node) = self.selected_node() {
                requests.push(Poll::Logs {
                    devnet: name.clone(),
                    node: node.node_id.clone(),
                    stream: self.log_stream,
                    lines: LOG_TAIL_LINES,
                });
            }
        }
        requests
    }

    /// Take a source's answer to [`AppState::request`].
    ///
    /// A source answering the wrong shape is a bug in that source, but it lands
    /// as an error frame rather than a panic: unwinding through a draw leaves
    /// the terminal in raw mode with the alternate screen still up.
    pub fn apply(&mut self, request: &Poll, polled: Polled) {
        match (request, polled) {
            (Poll::List, Polled::List { devnets, reachable }) => {
                self.set_devnets(devnets, reachable)
            }
            (Poll::Snapshot(_), Polled::Snapshot(snapshot)) => self.update(*snapshot),
            (Poll::Logs { .. }, Polled::Logs(lines)) => self.logs = lines,
            (request, polled) => self.set_error(format!(
                "asked the source for {} and got {}",
                request.describe(),
                polled.describe()
            )),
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

    /// Whether the last answer had a live source behind it.
    pub fn source_reachable(&self) -> bool {
        self.source_reachable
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
        self.attached = Some(snapshot.name.clone());
        // A snapshot can only have come from a daemon that answered.
        self.source_reachable = true;
        self.snapshot = Some(snapshot);
        self.error = None;
        self.stale_refreshes = 0;
        self.clamp_selection();
    }

    fn set_devnets(&mut self, devnets: Vec<DevnetSummary>, reachable: bool) {
        let was_empty = self.devnets.is_empty();
        self.source_reachable = reachable;
        self.devnets = devnets;
        self.error = None;
        self.stale_refreshes = 0;
        self.picked = self.picked.min(self.last_picked());

        // One devnet where a moment ago there were none is unambiguous: there
        // is nothing to choose between and nothing on screen worth staying for.
        if self.auto_enter && was_empty && self.devnets.len() == 1 {
            self.enter(0);
        }
    }

    pub fn snapshot(&self) -> Option<&DevnetSnapshot> {
        self.snapshot.as_ref()
    }

    /// The devnets the source last listed.
    pub fn devnets(&self) -> &[DevnetSummary] {
        &self.devnets
    }

    /// Which devnet is being watched, if any.
    pub fn attached(&self) -> Option<&str> {
        self.attached.as_deref()
    }

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected_node(&self) -> Option<&NodeSnapshot> {
        self.snapshot.as_ref()?.nodes.get(self.selected)
    }

    /// The selected node's log tail, oldest line first.
    pub fn logs(&self) -> &[String] {
        &self.logs
    }

    pub fn log_stream(&self) -> LogStream {
        self.log_stream
    }

    pub fn picked_index(&self) -> usize {
        self.picked
    }

    pub fn picked_devnet(&self) -> Option<&DevnetSummary> {
        self.devnets.get(self.picked)
    }

    /// Watch the devnet under the picker's cursor.
    fn enter(&mut self, index: usize) {
        let Some(devnet) = self.devnets.get(index) else {
            return;
        };
        self.attached = Some(devnet.name.clone());
        self.snapshot = None;
        self.screen = Screen::Overview;
        self.selected = 0;
    }

    /// Go back to the list of devnets.
    fn leave(&mut self) {
        self.attached = None;
        self.snapshot = None;
        self.screen = Screen::Picker;
        self.auto_enter = false;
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
            // The numbered screens describe one devnet, so they are meaningless
            // until one is being watched.
            KeyCode::Char('1') if self.attached.is_some() => self.screen = Screen::Overview,
            KeyCode::Char('2') if self.attached.is_some() => self.screen = Screen::Nodes,
            KeyCode::Tab | KeyCode::BackTab if self.attached.is_some() => {
                self.screen = match self.screen {
                    Screen::Overview => Screen::Nodes,
                    // Tab out of a detail view returns to the top level instead
                    // of bouncing between the list and the detail.
                    Screen::Nodes | Screen::NodeDetail => Screen::Overview,
                    Screen::Picker => Screen::Picker,
                }
            }
            KeyCode::Char('j') | KeyCode::Down => self.move_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_selection(-1),
            KeyCode::Home | KeyCode::Char('g') => self.set_selection(0),
            KeyCode::End | KeyCode::Char('G') => self.set_selection(self.last_selectable()),
            // The three logs are one pane rather than three, because a node
            // detail screen with room for three tails has room for none.
            KeyCode::Char('l') if self.screen == Screen::NodeDetail => {
                self.log_stream = self.log_stream.next();
                self.logs.clear();
            }
            KeyCode::Enter if self.screen == Screen::Picker => self.enter(self.picked),
            // Detail is a drill-down from the list, so it opens from there and
            // only when there is a node under the cursor.
            KeyCode::Enter if self.screen == Screen::Nodes && self.selected_node().is_some() => {
                self.screen = Screen::NodeDetail
            }
            KeyCode::Esc => match self.screen {
                Screen::NodeDetail => self.screen = Screen::Nodes,
                Screen::Nodes => self.screen = Screen::Overview,
                Screen::Overview => self.leave(),
                Screen::Picker => {}
            },
            _ => {}
        }
        Action::None
    }

    /// Slots elapsed in the current epoch, and the epoch length.
    ///
    /// Derived from the wall slot, not the head, so a stalled devnet still
    /// shows the epoch boundary approaching.
    pub fn epoch_progress(&self) -> (u64, u64) {
        let Some(snapshot) = &self.snapshot else {
            return (0, 0);
        };
        let per = snapshot.slots_per_epoch;
        if per == 0 {
            return (0, 0);
        }
        (snapshot.wall_slot % per, per)
    }

    /// Seconds since genesis, inferred from the wall slot.
    ///
    /// `DevnetSnapshot` carries no observation timestamp, and reading the
    /// system clock here would make frames untestable, so the wall slot (which
    /// the daemon already derives from the clock) stands in for "now".
    pub fn genesis_age_secs(&self) -> u64 {
        self.snapshot
            .as_ref()
            .map(|s| s.genesis_age_secs())
            .unwrap_or(0)
    }

    fn last_index(&self) -> usize {
        self.snapshot
            .as_ref()
            .map(|s| s.nodes.len())
            .unwrap_or(0)
            .saturating_sub(1)
    }

    fn last_picked(&self) -> usize {
        self.devnets.len().saturating_sub(1)
    }

    /// The bottom row of whichever list the cursor is in.
    fn last_selectable(&self) -> usize {
        match self.screen {
            Screen::Picker => self.last_picked(),
            _ => self.last_index(),
        }
    }

    fn set_selection(&mut self, index: usize) {
        match self.screen {
            Screen::Picker => self.picked = index.min(self.last_picked()),
            _ => {
                let next = index.min(self.last_index());
                if next != self.selected {
                    // These lines belong to the node being left, and showing
                    // them under another node's title is worse than a blank
                    // pane for the one poll it takes to replace them.
                    self.logs.clear();
                }
                self.selected = next;
            }
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let current = match self.screen {
            Screen::Picker => self.picked,
            _ => self.selected,
        } as isize;
        // Clamp rather than wrap: holding `j` should rest at the last row, not
        // silently loop back to the first.
        let next = (current + delta).clamp(0, self.last_selectable() as isize) as usize;
        self.set_selection(next);
    }

    fn clamp_selection(&mut self) {
        self.selected = self.selected.min(self.last_index());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::demo_snapshot;

    fn summary(name: &str, band: u16) -> DevnetSummary {
        DevnetSummary {
            name: name.to_string(),
            band,
            nodes: 2,
            running: true,
            started_at: 1_763_000_000,
        }
    }

    fn list(state: &mut AppState, devnets: Vec<DevnetSummary>) {
        state.apply(
            &Poll::List,
            Polled::List {
                devnets,
                reachable: true,
            },
        );
    }

    #[test]
    fn selection_clamps_at_both_ends() {
        let mut app = AppState::new(demo_snapshot());
        let last = app.snapshot().unwrap().nodes.len() - 1;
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
        let before = app.snapshot().unwrap().head_slot;

        app.set_error("connection refused".into());
        assert_eq!(app.error(), Some("connection refused"));
        assert_eq!(app.stale_refreshes(), 1);
        assert_eq!(
            app.snapshot().unwrap().head_slot,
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

    #[test]
    fn an_empty_dashboard_asks_for_the_list_and_a_watching_one_for_a_snapshot() {
        let mut app = AppState::picking();
        assert_eq!(app.requests(), [Poll::List]);

        list(&mut app, vec![summary("a", 0), summary("b", 1)]);
        assert_eq!(app.requests(), [Poll::List], "the picker still lists");

        app.on_key(KeyCode::Enter.into());
        assert_eq!(app.requests(), [Poll::Snapshot("a".into())]);
    }

    /// The whole point of the empty state: a devnet started in another terminal
    /// has to arrive on its own, and with nothing else on screen there is
    /// nothing to choose between.
    #[test]
    fn the_first_devnet_to_appear_is_entered_without_a_keypress() {
        let mut app = AppState::picking();
        list(&mut app, vec![]);
        assert_eq!(app.screen(), Screen::Picker);
        assert!(app.attached().is_none());

        list(&mut app, vec![summary("t1", 0)]);
        assert_eq!(app.screen(), Screen::Overview);
        assert_eq!(app.attached(), Some("t1"));
    }

    #[test]
    fn a_second_devnet_does_not_move_the_user() {
        let mut app = AppState::picking();
        list(&mut app, vec![summary("a", 0), summary("b", 1)]);
        assert_eq!(app.screen(), Screen::Picker, "two devnets is a choice");

        // ...and the choice stays open when a third turns up.
        list(
            &mut app,
            vec![summary("a", 0), summary("b", 1), summary("c", 2)],
        );
        assert_eq!(app.screen(), Screen::Picker);
        assert!(app.attached().is_none());
    }

    #[test]
    fn the_picker_moves_and_enter_takes_the_highlighted_devnet() {
        let mut app = AppState::picking();
        list(
            &mut app,
            vec![summary("a", 0), summary("b", 1), summary("c", 2)],
        );

        app.on_key(KeyCode::Char('k').into());
        assert_eq!(app.picked_index(), 0, "up at the top must not wrap");
        app.on_key(KeyCode::Char('j').into());
        app.on_key(KeyCode::Char('j').into());
        app.on_key(KeyCode::Char('j').into());
        assert_eq!(app.picked_index(), 2, "down at the end must not wrap");
        assert_eq!(app.picked_devnet().unwrap().name, "c");

        app.on_key(KeyCode::Enter.into());
        assert_eq!(app.screen(), Screen::Overview);
        assert_eq!(app.attached(), Some("c"));
        assert!(
            app.snapshot().is_none(),
            "entering must not show another devnet's numbers"
        );
    }

    #[test]
    fn enter_on_an_empty_picker_does_nothing() {
        let mut app = AppState::picking();
        list(&mut app, vec![]);
        app.on_key(KeyCode::Enter.into());
        assert_eq!(app.screen(), Screen::Picker);
        assert_eq!(app.requests(), [Poll::List]);
    }

    #[test]
    fn backing_out_of_a_devnet_returns_to_the_picker_and_stays_there() {
        let mut app = AppState::picking();
        list(&mut app, vec![summary("a", 0), summary("b", 1)]);
        app.on_key(KeyCode::Enter.into());
        app.apply(
            &Poll::Snapshot("a".into()),
            Polled::Snapshot(Box::new(demo_snapshot())),
        );
        assert!(app.snapshot().is_some());

        app.on_key(KeyCode::Esc.into());
        assert_eq!(app.screen(), Screen::Picker);
        assert!(app.attached().is_none());
        assert!(app.snapshot().is_none(), "stale numbers must not linger");
        assert_eq!(app.requests(), [Poll::List]);

        // Everything stopping and one devnet coming back must not yank the user
        // out of the picker they chose.
        list(&mut app, vec![]);
        list(&mut app, vec![summary("a", 0)]);
        assert_eq!(app.screen(), Screen::Picker);
    }

    /// Two screens deep, esc walks back out one at a time rather than dropping
    /// straight to the devnet list.
    #[test]
    fn esc_unwinds_the_screens_before_it_leaves_the_devnet() {
        let mut app = AppState::new(demo_snapshot());
        app.on_key(KeyCode::Char('2').into());
        app.on_key(KeyCode::Enter.into());
        assert_eq!(app.screen(), Screen::NodeDetail);

        app.on_key(KeyCode::Esc.into());
        assert_eq!(app.screen(), Screen::Nodes);
        app.on_key(KeyCode::Esc.into());
        assert_eq!(app.screen(), Screen::Overview);
        app.on_key(KeyCode::Esc.into());
        assert_eq!(app.screen(), Screen::Picker);
    }

    #[test]
    fn the_devnet_screens_are_unreachable_from_the_picker() {
        let mut app = AppState::picking();
        list(&mut app, vec![summary("a", 0), summary("b", 1)]);
        for key in [KeyCode::Char('1'), KeyCode::Char('2'), KeyCode::Tab] {
            app.on_key(key.into());
            assert_eq!(app.screen(), Screen::Picker, "{key:?} left the picker");
        }
    }

    /// The detail screen is the only one that wants two answers, and the log it
    /// wants has to follow both the cursor and the stream key.
    #[test]
    fn the_detail_screen_asks_for_the_selected_nodes_log() {
        let mut app = AppState::new(demo_snapshot());
        assert_eq!(app.requests().len(), 1, "only the detail screen tails");

        app.on_key(KeyCode::Char('2').into());
        app.on_key(KeyCode::Enter.into());
        let node = app.selected_node().unwrap().node_id.clone();
        assert_eq!(
            app.requests()[1],
            Poll::Logs {
                devnet: "glamsterdam-local".into(),
                node: node.clone(),
                stream: LogStream::Cl,
                lines: LOG_TAIL_LINES,
            }
        );

        app.apply(
            &app.requests()[1].clone(),
            Polled::Logs(vec!["INFO synced".into()]),
        );
        assert_eq!(app.logs(), ["INFO synced"]);

        app.on_key(KeyCode::Char('l').into());
        assert_eq!(app.log_stream(), LogStream::El);
        assert!(
            app.logs().is_empty(),
            "the beacon node's lines must not sit under the execution title"
        );

        // ...and the same when the cursor moves to another node.
        app.apply(
            &app.requests()[1].clone(),
            Polled::Logs(vec!["INFO imported".into()]),
        );
        app.on_key(KeyCode::Char('j').into());
        assert!(app.logs().is_empty());
        let Poll::Logs { node: next, .. } = app.requests()[1].clone() else {
            panic!("the detail screen must still be tailing");
        };
        assert_ne!(next, node);
    }

    /// Cycling has to come back round, or the pane can only be opened on the
    /// beacon log once.
    #[test]
    fn the_log_stream_cycles_through_all_three() {
        let mut app = AppState::new(demo_snapshot());
        app.on_key(KeyCode::Char('2').into());
        app.on_key(KeyCode::Enter.into());
        for expected in [LogStream::El, LogStream::Vc, LogStream::Cl] {
            app.on_key(KeyCode::Char('l').into());
            assert_eq!(app.log_stream(), expected);
        }
    }

    /// A source that answers the wrong question is a bug in the source, but the
    /// dashboard has to survive it: a panic here unwinds through a draw and
    /// leaves the shell in raw mode.
    #[test]
    fn a_source_answering_the_wrong_question_is_an_error_frame_not_a_panic() {
        let mut app = AppState::new(demo_snapshot());
        app.apply(
            &Poll::Snapshot("t1".into()),
            Polled::List {
                devnets: vec![],
                reachable: true,
            },
        );
        let error = app.error().expect("the mismatch has to be visible");
        assert!(error.contains("snapshot of 't1'"), "{error}");
        assert!(error.contains("devnet list"), "{error}");
        assert!(
            app.snapshot().is_some(),
            "the last good frame must survive a bad answer"
        );

        let mut app = AppState::picking();
        app.apply(&Poll::List, Polled::Snapshot(Box::new(demo_snapshot())));
        assert!(app.error().is_some());
        assert_eq!(app.screen(), Screen::Picker);
    }
}
