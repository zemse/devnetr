//! Rendering. Every function here takes `&AppState` and a `Rect`, so a frame is
//! reproducible from state alone and can be asserted on with `TestBackend`.

mod detail;
mod nodes;
mod overview;
mod picker;

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use ratatui::Frame;

use crate::tui::app::{AppState, Screen};
use crate::tui::format as f;

/// Below this, borders and tables cost more than the data they frame, so the
/// dashboard collapses to a few plain lines instead of drawing garbage.
const MIN_WIDTH: u16 = 30;
const MIN_HEIGHT: u16 = 8;

/// Draw a snapshot into a frame.
pub fn render(frame: &mut Frame, state: &AppState) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        frame.render_widget(compact(state), area);
        return;
    }

    // The banner only takes a row when there is something wrong, so a healthy
    // dashboard loses no space to it.
    let banner_height = u16::from(state.error().is_some());
    let [tabs, banner, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(banner_height),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);

    frame.render_widget(header(state, tabs.width), tabs);
    if let Some(message) = state.error() {
        frame.render_widget(stale_banner(message, state.stale_refreshes()), banner);
    }
    body_screen(frame, body, state);
    frame.render_widget(key_hints(state.screen()), footer);
}

fn body_screen(frame: &mut Frame, area: Rect, state: &AppState) {
    if state.screen() == Screen::Picker {
        picker::render(frame, area, state);
        return;
    }
    // A devnet is entered a frame before its first snapshot lands, and a devnet
    // that has stopped answering is left with none at all. Neither is an error,
    // and neither has numbers to draw.
    let Some(snapshot) = state.snapshot() else {
        frame.render_widget(waiting(state), area);
        return;
    };
    match state.screen() {
        Screen::Nodes => nodes::render(frame, area, state, snapshot),
        Screen::NodeDetail => detail::render(frame, area, state, snapshot),
        Screen::Overview | Screen::Picker => overview::render(frame, area, state, snapshot),
    }
}

fn waiting(state: &AppState) -> Paragraph<'static> {
    let name = state.attached().unwrap_or("a devnet").to_string();
    Paragraph::new(Line::from(Span::styled(
        format!(" waiting for {name} to report"),
        f::muted_style(),
    )))
    .block(Block::bordered().title(" devnet "))
}

/// Say that what is on screen is no longer live, and why.
///
/// Without this a daemon that stopped answering leaves a frozen frame that
/// looks exactly like a devnet whose chain has stalled, which are two very
/// different problems to be debugging.
fn stale_banner(message: &str, missed: u32) -> Paragraph<'static> {
    Paragraph::new(Line::from(vec![
        Span::styled(
            " stale ",
            Style::default()
                .fg(f::BAD)
                .add_modifier(Modifier::BOLD | Modifier::REVERSED),
        ),
        Span::styled(
            format!(
                " {missed} failed refresh{} · ",
                if missed == 1 { "" } else { "es" }
            ),
            f::muted_style(),
        ),
        Span::styled(message.to_string(), Style::default().fg(f::BAD)),
    ]))
}

/// The one row that is on every screen: which devnet this is, which ports it
/// holds, and whether what is below is still live.
///
/// The band earns its place because two devnets are laid out identically apart
/// from it. Without the band on screen, a node's ports are the only way to tell
/// which devnet a window is showing, and by then you are reading a table to
/// answer a question the header should have.
fn header(state: &AppState, width: u16) -> Paragraph<'static> {
    let left = header_identity(state);
    let right = connection(state);
    let used: usize = left
        .iter()
        .chain(right.iter())
        .map(|s| s.content.chars().count())
        .sum();

    let mut spans = left;
    // Right-aligned by padding, since a Paragraph draws one continuous line.
    // Too narrow to fit both means the connection state is what gets clipped,
    // which is why it is the part that also has a banner.
    spans.push(Span::raw(
        " ".repeat((width as usize).saturating_sub(used).max(1)),
    ));
    spans.extend(right);
    Paragraph::new(Line::from(spans))
}

fn header_identity(state: &AppState) -> Vec<Span<'static>> {
    let selected = Style::default()
        .fg(f::LABEL)
        .add_modifier(Modifier::BOLD | Modifier::REVERSED);
    let idle = f::muted_style();
    let tab = |screen: Screen, label: &str| {
        let on = state.screen() == screen
            // The detail screen is a child of the node list, so the list tab
            // stays lit while it is open.
            || (screen == Screen::Nodes && state.screen() == Screen::NodeDetail);
        Span::styled(format!(" {label} "), if on { selected } else { idle })
    };

    let mut spans = vec![Span::styled(
        " devnetr ",
        Style::default().fg(f::OK).add_modifier(Modifier::BOLD),
    )];
    let Some(name) = state.attached() else {
        spans.push(Span::styled(" devnets ", selected));
        spans.push(Span::styled(
            match state.devnets().len() {
                0 => "  none running".to_string(),
                n => format!("  {n} running"),
            },
            f::muted_style(),
        ));
        return spans;
    };

    spans.push(tab(Screen::Overview, "1 overview"));
    spans.push(Span::raw(" "));
    spans.push(tab(Screen::Nodes, "2 nodes"));
    spans.push(Span::raw("  "));
    spans.push(Span::styled(
        name.to_string(),
        Style::default().fg(f::LABEL),
    ));
    if let Some(snap) = state.snapshot() {
        spans.push(Span::styled(
            format!(
                " · band {} · ports {} · chain {}",
                snap.band,
                crate::core::NodePorts::for_band(snap.band, 0).el_p2p,
                snap.chain_id
            ),
            f::muted_style(),
        ));
    }
    spans
}

/// Whether the source answered the last poll.
///
/// A frozen dashboard has two very different causes, and this is the one that
/// is devnetr's fault rather than the chain's. Worded as "not answering" rather
/// than "down", because a daemon that is up and refusing the request reads
/// identically from here; the banner underneath carries what it actually said.
fn connection(state: &AppState) -> Vec<Span<'static>> {
    let bad = Style::default().fg(f::BAD).add_modifier(Modifier::BOLD);
    let (mark, style) = match (state.error(), state.source_reachable()) {
        (Some(_), _) => ("not answering", bad),
        // Distinct from "not answering": there is nothing there to answer. A
        // source with no daemon behind it still returns an empty list rather
        // than an error, so without this the header would report a healthy
        // connection to a daemon that does not exist.
        (None, false) => ("not running", f::muted_style()),
        (None, true) => ("connected", f::ok_style()),
    };
    vec![
        Span::styled("daemon ", f::muted_style()),
        Span::styled(mark, style),
        Span::raw(" "),
    ]
}

fn key_hints(screen: Screen) -> Paragraph<'static> {
    let keys: &[(&str, &str)] = match screen {
        Screen::Picker => &[("j/k", "move"), ("enter", "watch"), ("q/ctrl-c", "quit")],
        Screen::Overview => &[
            ("1/2/tab", "screens"),
            ("esc", "devnets"),
            ("q/ctrl-c", "quit"),
        ],
        Screen::Nodes => &[
            ("1/2/tab", "screens"),
            ("j/k", "move"),
            ("enter", "detail"),
            ("esc", "back"),
            ("q/ctrl-c", "quit"),
        ],
        Screen::NodeDetail => &[
            ("j/k", "node"),
            ("l", "cl/el/vc log"),
            ("esc", "back"),
            ("tab", "overview"),
            ("q/ctrl-c", "quit"),
        ],
    };
    let mut spans = Vec::with_capacity(keys.len() * 3);
    for (key, what) in keys {
        if !spans.is_empty() {
            spans.push(Span::styled(" · ", f::muted_style()));
        } else {
            spans.push(Span::raw(" "));
        }
        spans.push(Span::styled(
            (*key).to_string(),
            Style::default().fg(f::LABEL),
        ));
        spans.push(Span::styled(format!(" {what}"), f::muted_style()));
    }
    Paragraph::new(Line::from(spans))
}

/// The whole dashboard as three unadorned lines, for a terminal too small to
/// hold anything else.
fn compact(state: &AppState) -> Paragraph<'static> {
    let Some(snap) = state.snapshot() else {
        return Paragraph::new(vec![
            Line::from(Span::styled(
                state.attached().unwrap_or("devnetr").to_string(),
                Style::default().fg(f::LABEL).add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                match state.devnets().len() {
                    0 => "no devnets".to_string(),
                    n => format!("{n} devnets"),
                },
                f::muted_style(),
            )),
        ]);
    };
    let (into, per) = state.epoch_progress();
    Paragraph::new(vec![
        Line::from(Span::styled(
            format!("{} b{}", snap.name, snap.band),
            Style::default().fg(f::LABEL).add_modifier(Modifier::BOLD),
        )),
        Line::from(format!("ep {} {}/{}", snap.current_epoch(), into, per)),
        Line::from(format!("slot {}/{}", snap.wall_slot, snap.head_slot)),
        Line::from(vec![
            Span::styled(
                format!("{}", snap.healthy_nodes()),
                if snap.healthy_nodes() == snap.nodes.len() {
                    f::ok_style()
                } else {
                    Style::default().fg(f::BAD)
                },
            ),
            Span::raw(format!("/{} up", snap.nodes.len())),
        ]),
    ])
}

/// A `label: value` line for the side panels, aligned on a fixed gutter.
fn field<'a>(label: &'a str, value: impl Into<Span<'a>>) -> Line<'a> {
    Line::from(vec![
        Span::styled(format!("{label:<11}"), f::label_style()),
        value.into(),
    ])
}
