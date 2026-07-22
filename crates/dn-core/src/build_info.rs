//! Which build of devnetr this is, and which builds may talk to each other.
//!
//! Two different questions get confused whenever a CLI grows a daemon, and
//! keeping them apart is the entire point of this module.
//!
//! **Can these two talk to each other** is answered by [`PROTOCOL_VERSION`], a
//! number bumped by hand when the wire format changes. It is exact, it is the
//! only thing a connection may refuse on, and it does not move when unrelated
//! code does.
//!
//! **Are these the same build** is answered by [`BuildInfo`], and it is a
//! diagnostic. It deliberately does not gate anything. A strict same-build rule
//! sounds appealing until the consequence lands: rebuilding devnetr would lock
//! you out of a devnet that is running perfectly well, and killing an hour-old
//! chain to pick up an unrelated change is worse than a stale version string.
//! So a build mismatch warns, a protocol mismatch refuses.
//!
//! # Why not a content hash
//!
//! Hashing the executable is exact, but it answers the wrong question. What
//! actually goes wrong is starting a daemon, rebuilding, and then wondering why
//! a fix has not taken effect. The length and mtime the daemon captured at
//! startup catch that directly, since `cargo install` replaces the file, and
//! they cost a `stat` rather than reading twenty megabytes on every command.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The wire format version, bumped by hand whenever a message changes shape.
///
/// This is the only value a connection is allowed to refuse on, so it must
/// change when and only when compatibility actually breaks.
pub const PROTOCOL_VERSION: u32 = 3;

/// Identity of one devnetr build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildInfo {
    /// Crate version.
    pub version: String,
    /// Short commit, or `unknown` outside a checkout.
    pub git_sha: String,
    /// Whether the tree had uncommitted changes at build time.
    pub git_dirty: bool,
    /// The executable this process was started from.
    pub exe: PathBuf,
    /// Its length, as seen when this was captured.
    pub exe_len: u64,
    /// Its mtime in seconds since the unix epoch, as seen when this was
    /// captured. A daemon captures this once at startup, so it keeps reporting
    /// the binary it is actually running even after that file is replaced.
    pub exe_modified: u64,
}

impl BuildInfo {
    /// Describe the running process.
    ///
    /// The executable may be unreadable, or already deleted on some platforms,
    /// so the file-derived fields fall back to zero rather than failing. A
    /// diagnostic that refuses to be collected is worse than an incomplete one.
    pub fn current() -> BuildInfo {
        let exe = std::env::current_exe().unwrap_or_default();
        let (exe_len, exe_modified) = match std::fs::metadata(&exe) {
            Ok(meta) => {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                (meta.len(), modified)
            }
            Err(_) => (0, 0),
        };

        BuildInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            git_sha: env!("DEVNETR_GIT_SHA").to_string(),
            git_dirty: env!("DEVNETR_GIT_DIRTY") == "true",
            exe,
            exe_len,
            exe_modified,
        }
    }

    /// Whether these are the same build.
    ///
    /// Length and mtime together, rather than either alone: an edit that leaves
    /// the binary exactly the same size is ordinary, and a rebuild producing an
    /// identical binary at a new mtime is not worth reporting on its own.
    pub fn same_build_as(&self, other: &BuildInfo) -> bool {
        self.exe_len == other.exe_len && self.exe_modified == other.exe_modified
    }

    /// A one-line human summary, `0.1.0 821d975-dirty`.
    pub fn describe(&self) -> String {
        let dirty = if self.git_dirty { "-dirty" } else { "" };
        format!("{} {}{}", self.version, self.git_sha, dirty)
    }
}

/// Render a unix timestamp as `YYYY-MM-DD HH:MM:SS UTC`.
///
/// Hand-rolled rather than pulled in with a date crate, which would cost a
/// dozen transitive crates to print one line. UTC only, so there is no timezone
/// database to consult and nothing to get subtly wrong.
pub fn format_utc(secs: u64) -> String {
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    let (y, m, d) = civil_from_days(days);
    let (hh, mm, ss) = (rest / 3600, (rest % 3600) / 60, rest % 60);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02} UTC")
}

/// Days since the unix epoch to a calendar date, by Howard Hinnant's
/// `civil_from_days`. Exact for every date this will ever see.
fn civil_from_days(days: i64) -> (i64, u64, u64) {
    // Shift the epoch to 0000-03-01 so leap days land at the end of the cycle.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe as i64 + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// How long ago a timestamp was, as `2h 14m ago`.
///
/// The absolute time answers "which build is this", but the age is what
/// actually catches the stale-binary trap at a glance.
pub fn format_age(then: u64, now: u64) -> String {
    if then == 0 {
        return "unknown".to_string();
    }
    if then > now {
        return "in the future".to_string();
    }
    let secs = now - then;
    match secs {
        0..=59 => format!("{secs}s ago"),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h {}m ago", secs / 3600, (secs % 3600) / 60),
        _ => format!("{}d {}h ago", secs / 86_400, (secs % 86_400) / 3600),
    }
}

/// Why two peers cannot or should not talk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Compatibility {
    /// Same wire format, same build.
    Ok,
    /// Same wire format, different build. Usable, worth saying out loud.
    DifferentBuild { theirs: String, ours: String },
    /// Different wire format. Not usable.
    ProtocolMismatch { theirs: u32, ours: u32 },
}

impl Compatibility {
    /// Whether the connection may proceed.
    pub fn is_usable(&self) -> bool {
        !matches!(self, Compatibility::ProtocolMismatch { .. })
    }

    /// What to tell the user, if anything.
    pub fn message(&self) -> Option<String> {
        match self {
            Compatibility::Ok => None,
            Compatibility::DifferentBuild { theirs, ours } => Some(format!(
                "the daemon is running a different build of devnetr\n  \
                 daemon: {theirs}\n  cli:    {ours}\n\
                 the wire format matches so this still works; \
                 `devnetr daemon restart` picks up the new build, \
                 and stops every devnet it is running"
            )),
            Compatibility::ProtocolMismatch { theirs, ours } => Some(format!(
                "the daemon speaks protocol {theirs} and this devnetr speaks {ours}\n\
                 run `devnetr daemon restart`, which stops every devnet it is running"
            )),
        }
    }
}

/// Compare a peer's identity against this process.
pub fn check(their_protocol: u32, theirs: &BuildInfo) -> Compatibility {
    if their_protocol != PROTOCOL_VERSION {
        return Compatibility::ProtocolMismatch {
            theirs: their_protocol,
            ours: PROTOCOL_VERSION,
        };
    }
    let ours = BuildInfo::current();
    if !ours.same_build_as(theirs) {
        return Compatibility::DifferentBuild {
            theirs: theirs.describe(),
            ours: ours.describe(),
        };
    }
    Compatibility::Ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(len: u64, modified: u64) -> BuildInfo {
        BuildInfo {
            version: "0.1.0".into(),
            git_sha: "821d975".into(),
            git_dirty: false,
            exe: PathBuf::from("/usr/local/bin/devnetr"),
            exe_len: len,
            exe_modified: modified,
        }
    }

    #[test]
    fn the_running_build_identifies_itself() {
        let me = BuildInfo::current();
        assert_eq!(me.version, env!("CARGO_PKG_VERSION"));
        assert!(!me.git_sha.is_empty());
        // Running under cargo test, the executable is the test binary, but it
        // still has to be a real file that was measured.
        assert!(me.exe_len > 0, "{me:?}");
        assert!(me.same_build_as(&me));
    }

    #[test]
    fn a_rebuilt_binary_is_a_different_build() {
        assert!(!info(100, 5).same_build_as(&info(100, 6)));
        assert!(!info(100, 5).same_build_as(&info(101, 5)));
        assert!(info(100, 5).same_build_as(&info(100, 5)));
    }

    /// A protocol mismatch is the only thing that may close a connection.
    #[test]
    fn a_protocol_mismatch_is_refused() {
        let c = check(PROTOCOL_VERSION + 1, &BuildInfo::current());
        assert!(!c.is_usable());
        assert!(c.message().unwrap().contains("protocol"));
    }

    /// Refusing here would mean a rebuild locks you out of a running devnet,
    /// which costs more than it saves.
    #[test]
    fn a_different_build_still_connects_but_says_so() {
        let c = check(PROTOCOL_VERSION, &info(1, 1));
        assert!(c.is_usable(), "a rebuild must not orphan a running devnet");
        let msg = c.message().unwrap();
        assert!(msg.contains("different build"), "{msg}");
        assert!(msg.contains("821d975"), "{msg}");
    }

    #[test]
    fn a_matching_peer_says_nothing() {
        let c = check(PROTOCOL_VERSION, &BuildInfo::current());
        assert_eq!(c, Compatibility::Ok);
        assert!(c.message().is_none());
    }

    #[test]
    fn timestamps_render_as_utc_calendar_dates() {
        assert_eq!(format_utc(0), "1970-01-01 00:00:00 UTC");
        // A leap day, which is where a hand-rolled calendar goes wrong first.
        assert_eq!(format_utc(1_709_164_800), "2024-02-29 00:00:00 UTC");
        // The day after, so an off-by-one in the leap handling cannot hide.
        assert_eq!(format_utc(1_709_251_199), "2024-02-29 23:59:59 UTC");
        assert_eq!(format_utc(1_709_251_200), "2024-03-01 00:00:00 UTC");
        // A century that is not a leap year, the other classic mistake.
        assert_eq!(format_utc(4_107_542_400), "2100-03-01 00:00:00 UTC");
        assert_eq!(format_utc(1_784_662_564), "2026-07-21 19:36:04 UTC");
    }

    #[test]
    fn age_reads_the_way_a_human_would_say_it() {
        assert_eq!(format_age(100, 130), "30s ago");
        assert_eq!(format_age(0, 5_000), "unknown");
        assert_eq!(format_age(1_000, 1_000), "0s ago");
        assert_eq!(format_age(0o0, 1), "unknown");
        assert_eq!(format_age(1_000, 1_000 + 8_100), "2h 15m ago");
        assert_eq!(format_age(1_000, 1_000 + 200_000), "2d 7h ago");
        // A binary newer than the clock means a skewed clock, not a negative
        // age that underflows.
        assert_eq!(format_age(500, 100), "in the future");
    }

    #[test]
    fn a_dirty_build_is_visible_in_the_description() {
        let mut d = info(1, 1);
        d.git_dirty = true;
        assert_eq!(d.describe(), "0.1.0 821d975-dirty");
        assert_eq!(info(1, 1).describe(), "0.1.0 821d975");
    }

    #[test]
    fn identity_survives_a_round_trip_over_the_wire() {
        let me = BuildInfo::current();
        let text = serde_json::to_string(&me).unwrap();
        assert_eq!(serde_json::from_str::<BuildInfo>(&text).unwrap(), me);
    }
}
