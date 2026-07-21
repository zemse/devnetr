//! Renders the demo snapshot to plain text, for eyeballing the layout.
use ratatui::{backend::TestBackend, Terminal};

fn dump(state: &dn_tui::AppState, w: u16, h: u16) -> String {
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| dn_tui::render(f, state)).unwrap();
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
    let mut state = dn_tui::AppState::new(dn_tui::demo_snapshot());
    println!("===== OVERVIEW =====\n{}", dump(&state, 118, 44));
    state.on_key(crossterm::event::KeyCode::Char('2').into());
    println!("\n===== NODES =====\n{}", dump(&state, 118, 20));
    state.on_key(crossterm::event::KeyCode::Enter.into());
    println!("\n===== DETAIL =====\n{}", dump(&state, 118, 30));
}
