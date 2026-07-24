//! Renders the demo snapshot to plain text, for eyeballing the layout.
use ratatui::{backend::TestBackend, Terminal};

fn dump(state: &devnetr::tui::AppState, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| devnetr::tui::render(f, state)).unwrap();
    let buf = t.backend().buffer();
    (0..h)
        .map(|y| {
            (0..w)
                .map(|x| {
                    buf.cell((x, y))
                        .map(|c| c.symbol())
                        .unwrap_or(" ")
                        .to_string()
                })
                .collect::<String>()
                .trim_end()
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
#[ignore = "prints the TUI for visual inspection: cargo test -p dn-tui --test dump -- --ignored --nocapture"]
fn print_screens() {
    let mut picker = devnetr::tui::AppState::picking();
    println!("===== EMPTY =====\n{}", dump(&picker, 118, 12));
    // Two of them, because one would be entered rather than offered.
    let second = devnetr::core::DevnetSummary {
        name: "t2".into(),
        band: 1,
        running: false,
        ..devnetr::tui::demo_summary()
    };
    picker.apply(
        &devnetr::tui::Poll::List,
        devnetr::tui::Polled::List {
            devnets: vec![devnetr::tui::demo_summary(), second],
            reachable: true,
        },
    );
    println!("\n===== PICKER =====\n{}", dump(&picker, 118, 12));

    let mut state = devnetr::tui::AppState::new(devnetr::tui::demo_snapshot());
    println!("\n===== OVERVIEW =====\n{}", dump(&state, 118, 44));
    state.on_key(crossterm::event::KeyCode::Char('2').into());
    println!("\n===== NODES =====\n{}", dump(&state, 118, 20));
    state.on_key(crossterm::event::KeyCode::Enter.into());
    let logs = state.requests()[1].clone();
    let devnetr::tui::Poll::Logs { node, stream, .. } = logs.clone() else {
        panic!("the detail screen tails a log");
    };
    state.apply(
        &logs,
        devnetr::tui::Polled::Logs(devnetr::tui::demo_logs(&node, stream)),
    );
    println!("\n===== DETAIL =====\n{}", dump(&state, 118, 30));
}
