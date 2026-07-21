//! The default screen, laid out after dora's explorer front page: a stat bar,
//! the network's identity, the fork schedule, then recent epochs and slots.

use dn_core::{DevnetSnapshot, EpochRow, SlotRow};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Row, Table, Wrap};
use ratatui::Frame;

use super::field;
use crate::app::AppState;
use crate::format as f;

pub fn render(frame: &mut Frame, area: Rect, state: &AppState) {
    let [stats, middle, tables] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Length(8),
        Constraint::Min(3),
    ])
    .areas(area);

    frame.render_widget(stat_bar(state), stats);

    let [network, forks] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(middle);
    frame.render_widget(network_panel(state), network);
    frame.render_widget(fork_chips(state.snapshot()), forks);

    let [epochs, slots] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(tables);
    frame.render_widget(epoch_table(state.snapshot()), epochs);
    frame.render_widget(slot_table(state.snapshot()), slots);
}

fn stat_bar(state: &AppState) -> Paragraph<'static> {
    let snap = state.snapshot();
    let (into, per) = state.epoch_progress();
    let left = per.saturating_sub(into);
    let healthy = snap.healthy_nodes();
    let total = snap.nodes.len();

    let sep = || Span::styled("  ·  ", f::muted_style());
    let stat = |label: &str, value: String, style: Style| {
        vec![
            Span::styled(format!("{label} "), f::muted_style()),
            Span::styled(value, style),
        ]
    };

    let bold = Style::default().add_modifier(Modifier::BOLD);
    let mut first = stat("epoch", snap.current_epoch().to_string(), bold.fg(f::LABEL));
    first.push(sep());
    first.extend(stat(
        "slot",
        format!("{} / {}", snap.wall_slot, snap.head_slot),
        bold,
    ));
    first.push(Span::styled(
        format!(" (lag {})", snap.head_lag()),
        f::lag_style(snap.head_lag()),
    ));
    first.push(sep());
    first.extend(stat(
        "nodes",
        format!("{healthy}/{total} healthy"),
        if total > 0 && healthy == total {
            f::ok_style()
        } else {
            Style::default().fg(f::BAD)
        },
    ));

    let mut second = stat(
        "finalized",
        snap.finalized_epoch.to_string(),
        if snap.is_finalizing() {
            f::ok_style()
        } else {
            Style::default().fg(f::BAD)
        },
    );
    second.push(sep());
    second.extend(stat(
        "justified",
        snap.justified_epoch.to_string(),
        Style::default().fg(f::WARN),
    ));
    second.push(sep());
    second.extend(stat(
        "validators",
        format!("{} / {}", snap.active_validators, snap.total_validators),
        Style::default(),
    ));
    second.push(sep());
    second.push(Span::styled(f::bar(into, per, 10), f::ok_style()));
    second.push(Span::raw(format!(
        " {left} / {per} slots left in epoch {}",
        snap.current_epoch()
    )));

    Paragraph::new(vec![Line::from(first), Line::from(second)])
        .block(Block::bordered().title(" chain "))
}

fn network_panel(state: &AppState) -> Paragraph<'static> {
    let snap = state.snapshot();
    let root = snap
        .genesis_validators_root
        .as_deref()
        .map(f::short_hash)
        .unwrap_or_else(|| "unknown".to_string());

    Paragraph::new(vec![
        field("devnet", snap.name.clone()),
        field("chain id", snap.chain_id.to_string()),
        field("genesis", f::timestamp_utc(snap.genesis_time)),
        field(
            "age",
            Span::styled(
                format!("{} ago", f::age(state.genesis_age_secs())),
                f::muted_style(),
            ),
        ),
        field("gvr", root),
        field(
            "spec",
            format!(
                "{}s slots · {} slots/epoch",
                snap.seconds_per_slot, snap.slots_per_epoch
            ),
        ),
    ])
    .block(Block::bordered().title(" network "))
}

fn fork_chips(snap: &DevnetSnapshot) -> Paragraph<'static> {
    let mut spans: Vec<Span<'static>> = Vec::with_capacity(snap.forks.len() * 2);
    for fork in &snap.forks {
        let epoch = match fork.epoch {
            Some(e) => e.to_string(),
            None => "tbd".to_string(),
        };
        // Activated forks are filled, the way dora renders them; scheduled ones
        // are outlined so an unactivated fork never reads as live. Chips carry
        // no internal space, otherwise the paragraph wraps one in half.
        let span = if fork.active {
            Span::styled(
                format!(" {}@{epoch} ", fork.name),
                Style::default()
                    .fg(ratatui::style::Color::Black)
                    .bg(f::OK)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(
                format!("[{}@{epoch}]", fork.name),
                Style::default().fg(f::OK).add_modifier(Modifier::DIM),
            )
        };
        spans.push(span);
        spans.push(Span::raw(" "));
    }
    if spans.is_empty() {
        spans.push(Span::styled("no forks reported", f::muted_style()));
    }

    Paragraph::new(Line::from(spans))
        .wrap(Wrap { trim: false })
        .block(Block::bordered().title(" forks "))
}

fn header(cells: &[&'static str]) -> Row<'static> {
    Row::new(cells.to_vec()).style(f::label_style().add_modifier(Modifier::BOLD))
}

fn epoch_table(snap: &DevnetSnapshot) -> Table<'static> {
    let rows = snap.recent_epochs.iter().map(epoch_row);
    Table::new(
        rows,
        [
            Constraint::Length(6),
            Constraint::Length(5),
            Constraint::Length(9),
            Constraint::Length(12),
            Constraint::Min(6),
        ],
    )
    .header(header(&["epoch", "age", "state", "proposed", "particip"]))
    .column_spacing(1)
    .block(Block::bordered().title(" recent epochs "))
}

fn epoch_row(row: &EpochRow) -> Row<'static> {
    let state = if row.finalized {
        Span::styled("finalized", f::ok_style())
    } else if row.justified {
        Span::styled("justified", Style::default().fg(f::WARN))
    } else {
        Span::styled("pending", f::muted_style())
    };
    let proposed = format!(
        "{}/{} {}",
        row.proposed,
        row.slots,
        f::pct(row.proposal_pct())
    );
    let proposed_style = if row.proposed == row.slots {
        f::ok_style()
    } else {
        Style::default().fg(f::WARN)
    };

    Row::new(vec![
        Span::raw(row.epoch.to_string()),
        Span::styled(f::age_short(row.age_secs), f::muted_style()),
        state,
        Span::styled(proposed, proposed_style),
        Span::raw(f::pct(row.participation_pct())),
    ])
}

fn slot_table(snap: &DevnetSnapshot) -> Table<'static> {
    let rows = snap.recent_slots.iter().map(slot_row);
    Table::new(
        rows,
        [
            // The shield gets a column of its own, two cells wide. Emoji are
            // double width in most terminals but not all agree, and giving it
            // a fixed column means a disagreement cannot shift everything to
            // its right.
            Constraint::Length(2),
            Constraint::Length(7),
            Constraint::Length(5),
            Constraint::Length(9),
            Constraint::Length(4),
            Constraint::Min(8),
        ],
    )
    .header(header(&["", "slot", "epoch", "status", "age", "proposer"]))
    .column_spacing(1)
    .block(Block::bordered().title(" recent slots "))
}

/// The fast confirmation rule's mark, as dora draws it.
///
/// A confirmed block will not revert, which on a devnet is the earliest
/// trustworthy signal that a slot stuck: it arrives about a slot after the
/// proposal, where finality is two epochs away.
const CONFIRMED: &str = "🛡";

fn slot_row(row: &SlotRow) -> Row<'static> {
    let shield = match row.confirmation_lag() {
        // Same-slot confirmation is the rule working as intended; a laggard
        // still confirmed, so it is marked but not celebrated.
        Some(0) => Span::styled(CONFIRMED, f::ok_style()),
        Some(_) => Span::styled(CONFIRMED, Style::default().fg(f::WARN)),
        None => Span::raw(""),
    };

    Row::new(vec![
        shield,
        Span::raw(row.slot.to_string()),
        Span::styled(row.epoch.to_string(), f::muted_style()),
        Span::styled(row.status.as_str(), f::slot_style(row.status)),
        Span::styled(f::age_short(row.age_secs), f::muted_style()),
        match row.proposer.clone() {
            Some(p) => Span::raw(p),
            None => Span::styled("-", f::muted_style()),
        },
    ])
}
