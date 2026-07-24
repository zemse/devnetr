//! The node list: one row per EL+CL pair, with the process states that decide
//! whether the devnet is actually working.

use crate::core::{DevnetSnapshot, NodeSnapshot, ProcessSnapshot};
use ratatui::layout::{Constraint, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Row, Table, TableState};
use ratatui::Frame;

use crate::tui::app::AppState;
use crate::tui::format as f;

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, snap: &DevnetSnapshot) {
    if snap.nodes.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "no nodes in this devnet",
                f::muted_style(),
            )))
            .block(Block::bordered().title(" nodes ")),
            area,
        );
        return;
    }

    let chain_head = snap.head_slot;
    let rows = snap.nodes.iter().map(|n| node_row(n, chain_head));
    let table = Table::new(
        rows,
        [
            Constraint::Min(12),
            Constraint::Length(11),
            Constraint::Length(11),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(8),
            Constraint::Length(7),
            Constraint::Length(4),
            Constraint::Length(9),
            Constraint::Length(7),
            Constraint::Length(5),
            Constraint::Length(3),
        ],
    )
    .header(
        Row::new(vec![
            "node", "cl", "el", "cl", "el", "vc", "head", "lag", "el block", "peers", "vals", "net",
        ])
        .style(f::label_style().add_modifier(Modifier::BOLD)),
    )
    .column_spacing(1)
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED))
    .highlight_symbol("")
    .block(Block::bordered().title(format!(
        " nodes · {}/{} healthy ",
        snap.healthy_nodes(),
        snap.nodes.len()
    )));

    // A local TableState: the widget only needs the selection to compute its
    // scroll offset, and keeping it here leaves AppState free of view details.
    let mut table_state = TableState::default().with_selected(Some(state.selected_index()));
    frame.render_stateful_widget(table, area, &mut table_state);
}

fn process_cell(process: Option<&ProcessSnapshot>) -> Span<'static> {
    match process {
        Some(p) => Span::styled(p.state.as_str(), f::process_style(p.state)),
        // Some clients run validators in-process, so "no vc" is normal.
        None => Span::styled("n/a", f::muted_style()),
    }
}

fn node_row(node: &NodeSnapshot, chain_head: u64) -> Row<'static> {
    let lag = node.head_lag(chain_head);
    Row::new(vec![
        Span::styled(
            node.node_id.clone(),
            if node.is_healthy() {
                Style::default()
            } else {
                Style::default().fg(f::BAD)
            },
        ),
        Span::raw(node.cl_client.as_str()),
        Span::raw(node.el_client.as_str()),
        process_cell(Some(&node.cl)),
        process_cell(Some(&node.el)),
        process_cell(node.vc.as_ref()),
        Span::raw(node.head_slot.to_string()),
        Span::styled(lag.to_string(), f::lag_style(lag)),
        Span::raw(node.el_block.to_string()),
        Span::styled(
            format!("{}/{}", node.cl_peers, node.el_peers),
            if node.cl_peers == 0 || node.el_peers == 0 {
                Style::default().fg(f::WARN)
            } else {
                f::muted_style()
            },
        ),
        Span::raw(node.validators.to_string()),
        if node.network_cut {
            Span::styled(
                "cut",
                Style::default().fg(f::BAD).add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled("ok", f::muted_style())
        },
    ])
}
