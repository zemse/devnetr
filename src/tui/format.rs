//! Display helpers shared by the screens.
//!
//! Everything here is a pure function of the snapshot. The TUI deliberately
//! never reads the system clock: ages come from the snapshot's own counters, so
//! a rendered frame is reproducible in tests and identical on every machine.

use crate::core::{ProcessState, SlotStatus};
use ratatui::style::{Color, Modifier, Style};

/// Both layers up, or a slot that produced a block.
pub const OK: Color = Color::Green;
/// Something is degraded but not dead: starting, justified, lagging.
pub const WARN: Color = Color::Yellow;
/// Crashed, missed, or cut off.
pub const BAD: Color = Color::Red;
/// Scheduled, stopped, or simply unknown.
pub const MUTED: Color = Color::DarkGray;
/// Labels and table headers.
pub const LABEL: Color = Color::Cyan;

pub fn ok_style() -> Style {
    Style::default().fg(OK)
}

pub fn muted_style() -> Style {
    Style::default().fg(MUTED)
}

pub fn label_style() -> Style {
    Style::default().fg(LABEL)
}

/// A duration for prose, e.g. the genesis line.
pub fn age(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3_600 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else if secs < 86_400 {
        format!("{}h {}m", secs / 3_600, (secs % 3_600) / 60)
    } else {
        format!("{}d {}h", secs / 86_400, (secs % 86_400) / 3_600)
    }
}

/// A duration for a narrow table column: one unit only, at most four columns.
pub fn age_short(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3_600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3_600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

/// A unix timestamp as a UTC wall clock.
pub fn timestamp_utc(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let rem = unix % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        rem / 3_600,
        (rem % 3_600) / 60,
        rem % 60
    )
}

/// Howard Hinnant's `civil_from_days`, so printing one timestamp does not cost
/// the workspace a date dependency.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

pub fn pct(v: f64) -> String {
    format!("{v:.1}%")
}

/// Middle-elide a long hex string so a root still fits a side panel.
pub fn short_hash(s: &str) -> String {
    let body = s.strip_prefix("0x").unwrap_or(s);
    let chars: Vec<char> = body.chars().collect();
    if chars.len() <= 16 {
        return s.to_string();
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 6..].iter().collect();
    format!("0x{head}…{tail}")
}

pub fn process_color(state: ProcessState) -> Color {
    match state {
        ProcessState::Running => OK,
        ProcessState::Starting => WARN,
        ProcessState::Crashed => BAD,
        ProcessState::Stopped => MUTED,
    }
}

pub fn process_style(state: ProcessState) -> Style {
    let style = Style::default().fg(process_color(state));
    // A crash is the one state worth stealing attention from the rest of the
    // table, so it is the only bold one.
    if state == ProcessState::Crashed {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    }
}

pub fn slot_style(status: SlotStatus) -> Style {
    match status {
        SlotStatus::Proposed => Style::default().fg(OK),
        SlotStatus::Missed => Style::default().fg(BAD).add_modifier(Modifier::BOLD),
        SlotStatus::Orphaned => Style::default().fg(WARN),
        SlotStatus::Scheduled => Style::default().fg(MUTED),
    }
}

/// How alarming a head lag is, in slots. One slot behind is normal jitter.
pub fn lag_style(lag: u64) -> Style {
    match lag {
        0..=1 => Style::default().fg(MUTED),
        2..=4 => Style::default().fg(WARN),
        _ => Style::default().fg(BAD).add_modifier(Modifier::BOLD),
    }
}

/// A fixed-width progress bar, drawn with block characters.
pub fn bar(done: u64, total: u64, width: usize) -> String {
    if total == 0 || width == 0 {
        return String::new();
    }
    let filled = ((done.min(total) as f64 / total as f64) * width as f64).round() as usize;
    let filled = filled.min(width);
    format!("{}{}", "█".repeat(filled), "░".repeat(width - filled))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_render_as_utc_wall_clock() {
        assert_eq!(timestamp_utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(timestamp_utc(1_700_000_000), "2023-11-14 22:13:20 UTC");
        // A leap day, the case a hand-rolled calendar gets wrong.
        assert_eq!(timestamp_utc(1_709_208_000), "2024-02-29 12:00:00 UTC");
    }

    #[test]
    fn ages_stay_within_their_column() {
        assert_eq!(age(45), "45s");
        assert_eq!(age(200), "3m 20s");
        assert_eq!(age(7_300), "2h 1m");
        assert_eq!(age(200_000), "2d 7h");
        for secs in [0, 59, 60, 3_599, 3_600, 86_399, 86_400, 999_999] {
            assert!(age_short(secs).len() <= 4, "{secs} overflows the column");
        }
    }

    #[test]
    fn short_hash_keeps_short_input_intact() {
        assert_eq!(short_hash("0xdeadbeef"), "0xdeadbeef");
        assert_eq!(
            short_hash("0x0123456789abcdef0123456789abcdef"),
            "0x01234567…abcdef"
        );
    }

    #[test]
    fn bar_never_exceeds_its_width() {
        assert_eq!(bar(0, 32, 4).chars().count(), 4);
        assert_eq!(bar(32, 32, 4), "████");
        // Over-full input is clamped rather than allowed to overflow.
        assert_eq!(bar(99, 32, 4), "████");
        assert_eq!(bar(1, 0, 4), "");
        assert_eq!(bar(1, 4, 0), "");
    }
}
