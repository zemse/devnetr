//! Everything known about one node, including the URLs a user needs to poke it
//! with curl.

use crate::core::{DevnetSnapshot, NodeSnapshot, ProcessSnapshot};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use super::field;
use crate::tui::app::AppState;
use crate::tui::format as f;

pub fn render(frame: &mut Frame, area: Rect, state: &AppState, snap: &DevnetSnapshot) {
    let Some(node) = state.selected_node() else {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "no node selected",
                f::muted_style(),
            )))
            .block(Block::bordered().title(" node ")),
            area,
        );
        return;
    };
    let chain_head = snap.head_slot;

    // The two fixed heights are what the panels above need exactly, so every
    // row left over goes to the log. It is the only pane here that gets more
    // useful the more of it there is.
    let [top, endpoints, logs] = Layout::vertical([
        Constraint::Length(IDENTITY_HEIGHT),
        Constraint::Length(5),
        Constraint::Min(0),
    ])
    .areas(area);
    let [identity, processes] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(top);

    frame.render_widget(identity_panel(node, chain_head), identity);
    frame.render_widget(process_panel(node), processes);
    frame.render_widget(endpoint_panel(node), endpoints);
    frame.render_widget(
        log_panel(&node.node_id, state, logs.height.saturating_sub(2) as usize),
        logs,
    );
}

/// The identity panel's eleven fields plus its border.
const IDENTITY_HEIGHT: u16 = 13;

/// The tail of one of the node's three logs.
///
/// One pane rather than three, because a screen with room for three tails has
/// room for none of them, and the interesting one changes with what you are
/// debugging: a chain that will not progress is a beacon node question, a chain
/// that will not start is usually an execution one.
fn log_panel(node_id: &str, state: &AppState, rows: usize) -> Paragraph<'static> {
    let stream = state.log_stream();
    let title = format!(" logs · {node_id}-{} · l switches ", stream.as_str());

    let lines: Vec<Line<'static>> = if state.logs().is_empty() {
        vec![Line::from(Span::styled("no output yet", f::muted_style()))]
    } else {
        // Newest at the bottom, the way a terminal writes them, so the pane
        // shows its end rather than its beginning.
        state
            .logs()
            .iter()
            .skip(state.logs().len().saturating_sub(rows))
            .map(|line| Line::from(Span::raw(line.clone())))
            .collect()
    };

    Paragraph::new(lines).block(Block::bordered().title(title))
}

fn identity_panel(node: &NodeSnapshot, chain_head: u64) -> Paragraph<'static> {
    let lag = node.head_lag(chain_head);
    let health = if node.is_healthy() {
        Span::styled("healthy", f::ok_style())
    } else {
        Span::styled(
            "unhealthy",
            Style::default().fg(f::BAD).add_modifier(Modifier::BOLD),
        )
    };

    Paragraph::new(vec![
        field(
            "node",
            Span::styled(
                node.node_id.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ),
        field("health", health),
        field(
            "clients",
            format!("{} + {}", node.cl_client.as_str(), node.el_client.as_str()),
        ),
        field(
            "network",
            if node.network_cut {
                Span::styled(
                    "cut off from the devnet",
                    Style::default().fg(f::BAD).add_modifier(Modifier::BOLD),
                )
            } else {
                Span::styled("connected", f::ok_style())
            },
        ),
        field("head slot", node.head_slot.to_string()),
        field(
            "lag",
            Span::styled(
                format!("{lag} behind chain head {chain_head}"),
                f::lag_style(lag),
            ),
        ),
        field("justified", node.justified_epoch.to_string()),
        field("finalized", node.finalized_epoch.to_string()),
        field("el block", node.el_block.to_string()),
        field(
            "peers",
            format!("cl {} · el {}", node.cl_peers, node.el_peers),
        ),
        field("validators", node.validators.to_string()),
    ])
    .block(Block::bordered().title(" node "))
}

fn process_panel(node: &NodeSnapshot) -> Paragraph<'static> {
    let mut lines = Vec::with_capacity(9);
    lines.extend(process_lines("cl", node.cl_client.as_str(), Some(&node.cl)));
    lines.extend(process_lines("el", node.el_client.as_str(), Some(&node.el)));
    lines.extend(process_lines(
        "vc",
        node.cl_client.as_str(),
        node.vc.as_ref(),
    ));
    Paragraph::new(lines).block(Block::bordered().title(" processes "))
}

fn process_lines(
    layer: &'static str,
    client: &str,
    process: Option<&ProcessSnapshot>,
) -> Vec<Line<'static>> {
    let head = Span::styled(
        format!("{layer:<4}"),
        f::label_style().add_modifier(Modifier::BOLD),
    );
    let Some(p) = process else {
        return vec![Line::from(vec![
            head,
            Span::styled("not run (validators are in-process)", f::muted_style()),
        ])];
    };

    vec![
        Line::from(vec![
            head,
            Span::raw(format!("{client:<12}")),
            Span::styled(
                format!("{:<9}", p.state.as_str()),
                f::process_style(p.state),
            ),
            Span::styled(format!("{:<7}", p.runtime.as_str()), f::muted_style()),
            Span::styled(
                match p.pid {
                    Some(pid) => format!("pid {pid}"),
                    None => "pid -".to_string(),
                },
                f::muted_style(),
            ),
            Span::styled(
                format!("  restarts {}", p.restarts),
                if p.restarts > 0 {
                    Style::default().fg(f::WARN)
                } else {
                    f::muted_style()
                },
            ),
        ]),
        Line::from(vec![
            Span::raw("    "),
            Span::styled(
                p.version
                    .clone()
                    .unwrap_or_else(|| "version unknown".into()),
                f::muted_style(),
            ),
        ]),
    ]
}

fn endpoint_panel(node: &NodeSnapshot) -> Paragraph<'static> {
    Paragraph::new(vec![
        field("beacon", node.beacon_url.clone()),
        field("el rpc", node.el_rpc_url.clone()),
        field("engine", node.engine_url.clone()),
    ])
    .block(Block::bordered().title(" endpoints "))
}
