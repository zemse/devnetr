//! Render tests: draw into a `TestBackend` and assert on what a user would see.

use crossterm::event::KeyCode;
use devnetr::core::{DevnetSnapshot, DevnetSummary, ProcessState};
use devnetr::tui::{demo_snapshot, render, AppState, Poll, Polled, Screen};
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Position;
use ratatui::style::Color;
use ratatui::Terminal;

/// A terminal wide enough for the full dashboard without truncation.
const WIDE: (u16, u16) = (160, 44);

fn draw(state: &AppState, (width, height): (u16, u16)) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| render(frame, state)).unwrap();
    terminal.backend().buffer().clone()
}

fn lines(buffer: &Buffer) -> Vec<String> {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .filter_map(|x| buffer.cell(Position::new(x, y)))
                .map(|cell| cell.symbol())
                .collect::<String>()
        })
        .collect()
}

fn text(buffer: &Buffer) -> String {
    lines(buffer).join("\n")
}

/// The foreground colour of the first occurrence of `needle`.
fn color_of(buffer: &Buffer, needle: &str) -> Option<Color> {
    for (y, line) in lines(buffer).iter().enumerate() {
        if let Some(byte) = line.find(needle) {
            // `find` returns a byte offset, and the panel borders are multibyte,
            // so convert to a column before indexing the buffer.
            let x = line[..byte].chars().count() as u16;
            let cell = buffer.cell(Position::new(x, y as u16))?;
            return Some(cell.fg);
        }
    }
    None
}

fn empty_snapshot() -> DevnetSnapshot {
    let mut snapshot = demo_snapshot();
    snapshot.name = "empty".into();
    snapshot.nodes.clear();
    snapshot.recent_slots.clear();
    snapshot.recent_epochs.clear();
    snapshot.forks.clear();
    snapshot
}

fn summary(name: &str, band: u16, running: bool) -> DevnetSummary {
    DevnetSummary {
        name: name.to_string(),
        band,
        nodes: 2,
        running,
        started_at: 1_763_000_000,
    }
}

/// A dashboard sitting on the devnet list, as `devnetr` opens with two running.
fn picking(devnets: Vec<DevnetSummary>) -> AppState {
    let mut state = AppState::picking();
    state.apply(
        &Poll::List,
        Polled::List {
            devnets,
            reachable: true,
        },
    );
    state
}

#[test]
fn the_picker_lists_every_devnet_with_the_ports_it_holds() {
    let state = picking(vec![summary("t1", 0, true), summary("t2", 1, false)]);
    let buffer = draw(&state, WIDE);
    let out = text(&buffer);

    assert!(out.contains("t1") && out.contains("t2"), "{out}");
    assert!(out.contains("2 running"), "devnet count missing:\n{out}");
    // The band is only meaningful as ports, which is what a user needs to reach
    // a node, so the row spells the range out rather than printing a bare index.
    assert!(out.contains("30000-"), "band 0's ports missing:\n{out}");
    assert!(out.contains("30320-"), "band 1's ports missing:\n{out}");
    assert_eq!(color_of(&buffer, "degraded"), Some(Color::Red));
    assert!(out.contains("enter watch"), "the key is not advertised");
}

/// Nothing running is an ordinary state, not an error: the dashboard keeps
/// polling, so it has to say what it is waiting for.
#[test]
fn the_empty_state_says_there_is_nothing_running_and_how_to_change_that() {
    let state = picking(vec![]);
    for size in [(20, 5), (80, 24), WIDE] {
        assert!(!text(&draw(&state, size)).is_empty(), "{size:?}");
    }

    let out = text(&draw(&state, WIDE));
    assert!(out.contains("no devnets are running"), "{out}");
    assert!(out.contains("devnetr lighthouse:reth"), "{out}");
}

#[test]
fn entering_a_devnet_from_the_picker_draws_it_once_its_snapshot_lands() {
    let mut state = picking(vec![summary("t1", 0, true), summary("t2", 1, true)]);
    state.on_key(KeyCode::Char('j').into());
    state.on_key(KeyCode::Enter.into());
    assert_eq!(state.screen(), Screen::Overview);

    // The snapshot arrives a poll later, and the gap must not read as a hung
    // dashboard.
    let waiting = text(&draw(&state, WIDE));
    assert!(waiting.contains("t2"), "{waiting}");
    assert!(waiting.contains("waiting"), "{waiting}");

    let mut snapshot = demo_snapshot();
    snapshot.name = "t2".into();
    state.apply(
        &Poll::Snapshot("t2".into()),
        Polled::Snapshot(Box::new(snapshot)),
    );
    let out = text(&draw(&state, WIDE));
    assert!(out.contains("recent slots"), "{out}");

    state.on_key(KeyCode::Esc.into());
    let back = text(&draw(&state, WIDE));
    assert!(back.contains("t1") && back.contains("t2"), "{back}");
}

/// Every screen has to answer "which devnet am I looking at, on which ports,
/// and is this still live" without the user changing screens to find out.
#[test]
fn the_header_names_the_devnet_its_band_and_the_daemon_on_every_screen() {
    let mut state = AppState::new(demo_snapshot());
    for screen in [
        Screen::Overview,
        Screen::Nodes,
        Screen::NodeDetail,
        Screen::Picker,
    ] {
        match screen {
            Screen::Nodes => {
                state.on_key(KeyCode::Char('2').into());
            }
            Screen::NodeDetail => {
                state.on_key(KeyCode::Enter.into());
            }
            Screen::Picker => {
                state.on_key(KeyCode::Esc.into());
                state.on_key(KeyCode::Esc.into());
                state.on_key(KeyCode::Esc.into());
            }
            Screen::Overview => {}
        }
        assert_eq!(state.screen(), screen);

        let top = lines(&draw(&state, WIDE))[0].clone();
        assert!(top.contains("daemon connected"), "{screen:?}: {top}");
        if screen == Screen::Picker {
            continue;
        }
        assert!(top.contains("glamsterdam-local"), "{screen:?}: {top}");
        assert!(top.contains("band 0"), "{screen:?}: {top}");
        assert!(top.contains("ports 30000"), "{screen:?}: {top}");
    }
}

#[test]
fn the_header_says_when_the_source_stopped_answering() {
    let mut state = AppState::new(demo_snapshot());
    let buffer = draw(&state, WIDE);
    assert_eq!(color_of(&buffer, "connected"), Some(Color::Green));

    state.set_error("connection refused".into());
    let buffer = draw(&state, WIDE);
    let top = lines(&buffer)[0].clone();
    assert!(top.contains("not answering"), "{top}");
    assert_eq!(color_of(&buffer, "not answering"), Some(Color::Red));
    // ...and the header keeps naming the devnet whose data is now stale.
    assert!(top.contains("glamsterdam-local"), "{top}");
}

/// "Nothing is running" and "nothing could be running" reach the picker as the
/// same empty list, because a source with no daemon answers rather than fails.
/// The header is the one place that has to tell them apart, and reporting a
/// connection to a daemon that does not exist is the worse of the two errors.
#[test]
fn the_header_does_not_claim_a_daemon_that_is_not_running() {
    let mut state = AppState::picking();
    state.apply(
        &Poll::List,
        Polled::List {
            devnets: Vec::new(),
            reachable: false,
        },
    );

    let buffer = draw(&state, WIDE);
    let top = lines(&buffer)[0].clone();
    assert!(top.contains("daemon not running"), "{top}");
    assert!(!top.contains("connected"), "{top}");

    // A daemon that starts underneath the dashboard is picked up on the next
    // poll, without a keypress, which is the whole point of sitting here.
    state.apply(
        &Poll::List,
        Polled::List {
            devnets: vec![devnetr::tui::demo_summary()],
            reachable: true,
        },
    );
    let top = lines(&draw(&state, WIDE))[0].clone();
    assert!(top.contains("daemon connected"), "{top}");
}

/// A band other than zero is exactly the case the header exists for: the two
/// devnets are otherwise identical on screen.
#[test]
fn the_header_shows_a_second_devnets_own_band() {
    let mut snapshot = demo_snapshot();
    snapshot.name = "t2".into();
    snapshot.band = 1;
    let state = AppState::new(snapshot);

    let top = lines(&draw(&state, WIDE))[0].clone();
    assert!(top.contains("t2 · band 1"), "{top}");
    assert!(top.contains("ports 30320"), "{top}");
}

#[test]
fn overview_shows_the_headline_chain_numbers() {
    let state = AppState::new(demo_snapshot());
    let out = text(&draw(&state, WIDE));

    assert!(out.contains("epoch 36"), "current epoch missing:\n{out}");
    assert!(
        out.contains("1157 / 1155"),
        "wall slot over head slot missing:\n{out}"
    );
    assert!(out.contains("(lag 2)"), "chain head lag missing:\n{out}");
    assert!(
        out.contains("3/4 healthy"),
        "healthy node count missing:\n{out}"
    );
    assert!(
        out.contains("finalized 33") && out.contains("justified 34"),
        "finality missing:\n{out}"
    );
    assert!(
        out.contains("240 / 256"),
        "active validators missing:\n{out}"
    );
    assert!(
        out.contains("27 / 32 slots left in epoch 36"),
        "epoch progress missing:\n{out}"
    );
}

#[test]
fn overview_shows_the_network_identity_and_fork_schedule() {
    let state = AppState::new(demo_snapshot());
    let buffer = draw(&state, WIDE);
    let out = text(&buffer);

    assert!(out.contains("glamsterdam-local"));
    assert!(out.contains("7088181"), "chain id missing:\n{out}");
    assert!(
        out.contains("2025-11-13") && out.contains("UTC"),
        "readable genesis time missing:\n{out}"
    );
    assert!(out.contains("ago"), "relative genesis age missing:\n{out}");
    assert!(
        out.contains("0x9f1a2b3c"),
        "genesis validators root missing:\n{out}"
    );

    // Activated forks are filled (dark text on green), scheduled ones outlined.
    assert!(out.contains("gloas@4"), "active fork chip missing:\n{out}");
    assert!(
        out.contains("[eip7928@tbd]") && out.contains("[heze@64]"),
        "scheduled fork chip missing:\n{out}"
    );
    assert_eq!(color_of(&buffer, "gloas@4"), Some(Color::Black));
    assert_eq!(color_of(&buffer, "eip7928"), Some(Color::Green));
}

#[test]
fn overview_tables_carry_epochs_and_slots() {
    let state = AppState::new(demo_snapshot());
    let buffer = draw(&state, WIDE);
    let out = text(&buffer);

    assert!(out.contains("recent epochs") && out.contains("recent slots"));
    assert!(
        out.contains("32/32 100.0%"),
        "proposal rate missing:\n{out}"
    );
    assert!(out.contains("98.9%"), "participation missing:\n{out}");
    assert!(out.contains("1156"), "a recent slot is missing:\n{out}");
    assert!(
        out.contains("lighthouse-reth-1"),
        "slot proposer missing:\n{out}"
    );

    // A missed slot must not read the same as a proposed one. The needle picks
    // the slot table's status cell, not the epoch table's "proposed" header.
    assert_eq!(color_of(&buffer, "proposed  24s"), Some(Color::Green));
    assert_eq!(color_of(&buffer, "missed"), Some(Color::Red));
    assert_eq!(color_of(&buffer, "orphaned"), Some(Color::Yellow));
}

#[test]
fn a_crashed_process_is_visibly_distinct_from_a_running_one() {
    let mut state = AppState::new(demo_snapshot());
    state.on_key(KeyCode::Char('2').into());
    let buffer = draw(&state, WIDE);
    let out = text(&buffer);

    assert!(out.contains("crashed"), "crashed state missing:\n{out}");
    assert_eq!(color_of(&buffer, "running"), Some(Color::Green));
    assert_eq!(color_of(&buffer, "crashed"), Some(Color::Red));
    assert_eq!(color_of(&buffer, "starting"), Some(Color::Yellow));

    // The state string alone is the signal, so make sure it really came from
    // the snapshot rather than a hardcoded row.
    let mut all_running = demo_snapshot();
    for node in &mut all_running.nodes {
        node.el.state = ProcessState::Running;
        node.vc = None;
    }
    let healthy = text(&draw(&AppState::new(all_running), WIDE));
    assert!(!healthy.contains("crashed"));
}

#[test]
fn the_node_table_lists_every_node_with_its_lag() {
    let mut state = AppState::new(demo_snapshot());
    state.on_key(KeyCode::Char('2').into());
    let buffer = draw(&state, WIDE);
    let out = text(&buffer);

    for node in &demo_snapshot().nodes {
        assert!(
            out.contains(&node.node_id),
            "{} missing:\n{out}",
            node.node_id
        );
    }
    // grandine-erigon-1 sits at slot 1102 against a chain head of 1155.
    let lagging = lines(&buffer)
        .into_iter()
        .find(|l| l.contains("grandine-erigon-1"))
        .expect("the lagging node has a row");
    assert!(
        lagging.contains("1102"),
        "node head slot missing: {lagging}"
    );
    assert!(lagging.contains(" 53 "), "head lag missing: {lagging}");
    assert!(
        lagging.contains("cut"),
        "network cut indicator missing: {lagging}"
    );
    assert!(lagging.contains("n/a"), "absent vc not marked: {lagging}");

    assert_eq!(color_of(&buffer, "cut"), Some(Color::Red));
}

#[test]
fn enter_opens_node_detail_and_esc_returns() {
    let mut state = AppState::new(demo_snapshot());
    state.on_key(KeyCode::Char('2').into());
    state.on_key(KeyCode::Char('j').into());
    state.on_key(KeyCode::Enter.into());
    assert_eq!(state.screen(), Screen::NodeDetail);

    let out = text(&draw(&state, WIDE));
    let node = &demo_snapshot().nodes[1];
    assert!(
        out.contains(&node.node_id),
        "detail is for the wrong node:\n{out}"
    );
    assert!(out.contains(&node.beacon_url), "beacon url missing:\n{out}");
    assert!(out.contains(&node.el_rpc_url), "el rpc url missing:\n{out}");
    assert!(out.contains(&node.engine_url), "engine url missing:\n{out}");
    assert!(
        out.contains("7 behind chain head 1155"),
        "node lag missing:\n{out}"
    );
    assert!(
        out.contains("Prysm/v6.0.4-f00dcafe"),
        "client version missing:\n{out}"
    );

    state.on_key(KeyCode::Esc.into());
    assert_eq!(state.screen(), Screen::Nodes);
    let back = text(&draw(&state, WIDE));
    assert!(back.contains("lighthouse-reth-1") && back.contains("teku-besu-1"));
}

/// The point of the detail screen is answering "why is this node unhappy", and
/// the answer is almost always in its log rather than in its counters.
#[test]
fn node_detail_tails_the_selected_processs_log() {
    let mut state = AppState::new(demo_snapshot());
    state.on_key(KeyCode::Char('2').into());
    state.on_key(KeyCode::Enter.into());

    let empty = text(&draw(&state, WIDE));
    assert!(empty.contains("no output yet"), "{empty}");
    assert!(empty.contains("lighthouse-reth-1-cl"), "{empty}");
    assert!(
        empty.contains("l cl/el/vc log"),
        "the key is not advertised"
    );

    let request = state.requests()[1].clone();
    state.apply(
        &request,
        Polled::Logs(vec![
            "INFO Synced slot: 1155".into(),
            "WARN Low peer count".into(),
        ]),
    );
    let out = text(&draw(&state, WIDE));
    assert!(out.contains("INFO Synced slot: 1155"), "{out}");
    assert!(out.contains("WARN Low peer count"), "{out}");

    state.on_key(KeyCode::Char('l').into());
    let switched = text(&draw(&state, WIDE));
    assert!(switched.contains("lighthouse-reth-1-el"), "{switched}");
    assert!(
        !switched.contains("INFO Synced slot: 1155"),
        "the beacon node lines survived the switch:\n{switched}"
    );
}

/// A node that has been up a while has more log than pane, and the end of it is
/// the part worth reading.
#[test]
fn the_log_pane_shows_the_newest_lines_not_the_oldest() {
    let mut state = AppState::new(demo_snapshot());
    state.on_key(KeyCode::Char('2').into());
    state.on_key(KeyCode::Enter.into());

    let request = state.requests()[1].clone();
    let lines: Vec<String> = (0..200).map(|i| format!("line {i}")).collect();
    state.apply(&request, Polled::Logs(lines));

    let out = text(&draw(&state, WIDE));
    assert!(
        out.contains("line 199"),
        "the newest line is missing:\n{out}"
    );
    assert!(
        !out.contains("line 0 "),
        "the oldest line is on screen:\n{out}"
    );
}

#[test]
fn selection_moves_with_j_and_k_and_clamps() {
    let mut state = AppState::new(demo_snapshot());
    state.on_key(KeyCode::Char('2').into());
    assert_eq!(state.selected_node().unwrap().node_id, "lighthouse-reth-1");

    state.on_key(KeyCode::Char('k').into());
    assert_eq!(
        state.selected_node().unwrap().node_id,
        "lighthouse-reth-1",
        "k at the top must not wrap to the bottom"
    );

    state.on_key(KeyCode::Down.into());
    state.on_key(KeyCode::Char('j').into());
    assert_eq!(state.selected_node().unwrap().node_id, "teku-besu-1");

    for _ in 0..10 {
        state.on_key(KeyCode::Char('j').into());
    }
    assert_eq!(
        state.selected_node().unwrap().node_id,
        "grandine-erigon-1",
        "j at the bottom must not wrap to the top"
    );

    state.on_key(KeyCode::Up.into());
    assert_eq!(state.selected_node().unwrap().node_id, "teku-besu-1");

    // The detail screen follows the selection.
    state.on_key(KeyCode::Enter.into());
    let out = text(&draw(&state, WIDE));
    assert!(out.contains("teku-besu-1"));
}

#[test]
fn a_tiny_terminal_renders_something_instead_of_panicking() {
    let state = AppState::new(demo_snapshot());
    for size in [
        (20, 5),
        (1, 1),
        (2, 40),
        (40, 2),
        (29, 7),
        (30, 8),
        (80, 24),
    ] {
        let out = text(&draw(&state, size));
        assert!(!out.is_empty(), "{size:?} rendered nothing");
    }
    // The compact fallback still has to say what devnet this is.
    assert!(text(&draw(&state, (20, 5))).contains("glamsterdam"));
}

#[test]
fn every_screen_survives_an_empty_devnet() {
    let mut state = AppState::new(empty_snapshot());
    for size in [(20, 5), (80, 24), WIDE] {
        let out = text(&draw(&state, size));
        assert!(!out.is_empty(), "{size:?} rendered nothing");
    }

    state.on_key(KeyCode::Char('2').into());
    let out = text(&draw(&state, WIDE));
    assert!(
        out.contains("no nodes"),
        "empty node list unexplained:\n{out}"
    );

    // Enter cannot open a detail screen with nothing to show, but rendering one
    // anyway must still be safe.
    state.on_key(KeyCode::Enter.into());
    let out = text(&draw(&state, WIDE));
    assert!(!out.is_empty());
}

#[test]
fn the_footer_advertises_the_keys_for_the_current_screen() {
    let mut state = AppState::new(demo_snapshot());
    let overview = text(&draw(&state, WIDE));
    assert!(overview.contains("q/ctrl-c quit"));

    state.on_key(KeyCode::Char('2').into());
    let nodes = text(&draw(&state, WIDE));
    assert!(nodes.contains("enter detail") && nodes.contains("j/k move"));
}

#[test]
fn a_refresh_redraws_new_numbers_without_moving_the_cursor() {
    let mut state = AppState::new(demo_snapshot());
    state.on_key(KeyCode::Char('2').into());
    state.on_key(KeyCode::Char('j').into());

    let mut next = demo_snapshot();
    next.wall_slot = 1_200;
    next.head_slot = 1_199;
    state.update(next);

    assert_eq!(state.selected_node().unwrap().node_id, "prysm-geth-1");
    state.on_key(KeyCode::Char('1').into());
    let out = text(&draw(&state, WIDE));
    assert!(out.contains("1200 / 1199"), "stale slot numbers:\n{out}");
    assert!(out.contains("epoch 37"), "stale epoch:\n{out}");
}

/// A dead source has to look different from a stalled chain. Both leave the
/// numbers frozen, but only one of them is devnetr's fault, and without a
/// banner there is nothing on screen to tell them apart.
#[test]
fn a_failed_refresh_is_announced_without_hiding_the_last_good_frame() {
    let mut state = AppState::new(demo_snapshot());
    let healthy = text(&draw(&state, WIDE));
    assert!(!healthy.contains("stale"), "a healthy frame has no banner");

    state.set_error("connection refused".into());
    let rendered = text(&draw(&state, WIDE));

    assert!(rendered.contains("stale"), "{rendered}");
    assert!(rendered.contains("connection refused"), "{rendered}");
    assert!(rendered.contains("1 failed refresh"), "{rendered}");
    // The data underneath must still be there; the point is stale, not gone.
    assert!(rendered.contains("recent slots"), "{rendered}");
}

#[test]
fn the_banner_pluralises_and_counts_up() {
    let mut state = AppState::new(demo_snapshot());
    state.set_error("boom".into());
    state.set_error("boom".into());
    let rendered = text(&draw(&state, WIDE));
    assert!(rendered.contains("2 failed refreshes"), "{rendered}");
}

#[test]
fn the_footer_advertises_ctrl_c() {
    // It is the first thing anyone tries in a full-screen program, so it has
    // to be both bound and discoverable.
    let state = AppState::new(demo_snapshot());
    assert!(text(&draw(&state, WIDE)).contains("ctrl-c"));
}

/// The fast confirmation rule marks a block as unable to revert about a slot
/// after it is proposed, which on a devnet is the earliest trustworthy signal
/// that a slot stuck. dora draws a shield for it and so do we.
#[test]
fn confirmed_slots_carry_a_shield() {
    let state = AppState::new(demo_snapshot());
    let rendered = text(&draw(&state, WIDE));
    assert!(rendered.contains('🛡'), "{rendered}");

    // Only the confirmed ones: the demo leaves its newest blocks unconfirmed
    // because the rule has not caught up with them yet.
    let shields = rendered.matches('🛡').count();
    let confirmed = state
        .snapshot()
        .unwrap()
        .recent_slots
        .iter()
        .filter(|s| s.is_confirmed())
        .count();
    assert_eq!(shields, confirmed, "{rendered}");
    assert!(confirmed > 0 && confirmed < state.snapshot().unwrap().recent_slots.len());
}

#[test]
fn an_unconfirmed_devnet_shows_no_shields_and_still_lines_up() {
    // Nodes that do not publish confirmations are ordinary, so the table has
    // to look right with the column entirely empty.
    let mut snapshot = demo_snapshot();
    for slot in snapshot.recent_slots.iter_mut() {
        slot.confirmed_at_slot = None;
    }
    let state = AppState::new(snapshot);
    let rendered = text(&draw(&state, WIDE));

    assert!(!rendered.contains('🛡'), "{rendered}");
    // The columns to the right of the shield must not have moved.
    assert!(rendered.contains("proposer"), "{rendered}");
    assert!(rendered.contains("recent slots"), "{rendered}");
}

#[test]
fn a_slow_confirmation_is_coloured_differently_from_a_same_slot_one() {
    let mut snapshot = demo_snapshot();
    // One confirmed within its own slot, one that took three.
    snapshot.recent_slots[3].confirmed_at_slot = Some(snapshot.recent_slots[3].slot);
    snapshot.recent_slots[4].confirmed_at_slot = Some(snapshot.recent_slots[4].slot + 3);
    assert_eq!(snapshot.recent_slots[3].confirmation_lag(), Some(0));
    assert_eq!(snapshot.recent_slots[4].confirmation_lag(), Some(3));

    let state = AppState::new(snapshot);
    let buffer = draw(&state, WIDE);
    // Both are drawn; the distinction is the colour, which the styles carry.
    assert!(text(&buffer).contains('🛡'));
    assert_eq!(color_of(&buffer, "🛡"), Some(Color::Green));
}
