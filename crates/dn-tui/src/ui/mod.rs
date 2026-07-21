//! Rendering. Every function here takes `&AppState` and a `Rect`, so a frame is
//! reproducible from state alone and can be asserted on with `TestBackend`.

mod detail;
mod nodes;
mod overview;

use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::app::{AppState, Screen};
use crate::format as f;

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

    frame.render_widget(tab_bar(state), tabs);
    if let Some(message) = state.error() {
        frame.render_widget(stale_banner(message, state.stale_refreshes()), banner);
    }
    match state.screen() {
        Screen::Overview => overview::render(frame, body, state),
        Screen::Nodes => nodes::render(frame, body, state),
        Screen::NodeDetail => detail::render(frame, body, state),
    }
    frame.render_widget(key_hints(state.screen()), footer);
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

fn tab_bar(state: &AppState) -> Paragraph<'static> {
    let snap = state.snapshot();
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

    Paragraph::new(Line::from(vec![
        Span::styled(
            " devnetr ",
            Style::default().fg(f::OK).add_modifier(Modifier::BOLD),
        ),
        tab(Screen::Overview, "1 overview"),
        Span::raw(" "),
        tab(Screen::Nodes, "2 nodes"),
        Span::raw("  "),
        Span::styled(snap.name.clone(), Style::default().fg(f::LABEL)),
        Span::styled(format!(" · chain {}", snap.chain_id), f::muted_style()),
    ]))
}

fn key_hints(screen: Screen) -> Paragraph<'static> {
    let keys: &[(&str, &str)] = match screen {
        Screen::Overview => &[("1/2/tab", "screens"), ("q/ctrl-c", "quit")],
        Screen::Nodes => &[
            ("1/2/tab", "screens"),
            ("j/k", "move"),
            ("enter", "detail"),
            ("esc", "back"),
            ("q/ctrl-c", "quit"),
        ],
        Screen::NodeDetail => &[
            ("j/k", "node"),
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
    let snap = state.snapshot();
    let (into, per) = state.epoch_progress();
    Paragraph::new(vec![
        Line::from(Span::styled(
            snap.name.clone(),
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
