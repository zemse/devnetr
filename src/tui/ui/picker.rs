//! The devnets that are running, and what to say when there are none.
//!
//! This is where the dashboard opens when it was not pointed at one devnet, so
//! it doubles as the empty state. Both keep refreshing, so a devnet started in
//! another terminal turns up here without a keypress.

use crate::core::DevnetSummary;
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Row, Table, TableState};
use ratatui::Frame;

use crate::tui::app::AppState;
use crate::tui::format as f;

pub fn render(frame: &mut Frame, area: Rect, state: &AppState) {
    if state.devnets().is_empty() {
        frame.render_widget(empty(), area);
        return;
    }

    let rows = state.devnets().iter().map(row);
    let table = Table::new(
        rows,
        [
            Constraint::Min(12),
            Constraint::Length(6),
            Constraint::Length(7),
            Constraint::Length(9),
            Constraint::Length(11),
            Constraint::Min(24),
        ],
    )
    .header(
        Row::new(vec!["devnet", "band", "nodes", "state", "ports", "started"])
            .style(f::label_style().add_modifier(Modifier::BOLD)),
    )
    .column_spacing(1)
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED))
    .highlight_symbol("")
    .block(Block::bordered().title(format!(" devnets · {} running ", state.devnets().len())));

    let mut table_state = TableState::default().with_selected(Some(state.picked_index()));
    frame.render_stateful_widget(table, area, &mut table_state);
}

/// What to show when the daemon is answering and has nothing to report.
///
/// Says so rather than exiting, because the dashboard keeps polling: the usual
/// reason to be looking at this screen is that a devnet is about to be started
/// in another terminal.
fn empty() -> Paragraph<'static> {
    Paragraph::new(vec![
        Line::from(""),
        Line::from(Span::styled(
            "  no devnets are running",
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "  start one with `devnetr lighthouse:reth`, in this terminal or another",
            f::muted_style(),
        )),
        Line::from(Span::styled(
            "  this screen is live, so the first one to appear opens by itself",
            f::muted_style(),
        )),
    ])
    .block(Block::bordered().title(" devnets "))
}

fn row(devnet: &DevnetSummary) -> Row<'static> {
    let ports = crate::core::NodePorts::for_band(devnet.band, 0).el_p2p;
    let last = crate::core::NodePorts::for_band(devnet.band, crate::core::NodePorts::max_index())
        .vc_metrics;

    Row::new(vec![
        Span::raw(devnet.name.clone()),
        Span::raw(devnet.band.to_string()),
        Span::raw(devnet.nodes.to_string()),
        if devnet.running {
            Span::styled("running", f::ok_style())
        } else {
            Span::styled(
                "degraded",
                Style::default().fg(f::BAD).add_modifier(Modifier::BOLD),
            )
        },
        Span::styled(format!("{ports}-{last}"), f::muted_style()),
        Span::styled(f::timestamp_utc(devnet.started_at), f::muted_style()),
    ])
}
