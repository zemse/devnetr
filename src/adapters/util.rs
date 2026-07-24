use std::path::Path;
use std::process::Command;

/// Map devnetr's 1..=5 verbosity onto a client's own level vocabulary.
///
/// Index 0 is the quietest. Clients disagree on both the names and the
/// direction, so each adapter passes its own table.
pub fn log_level(verbosity: u8, levels: [&'static str; 5]) -> String {
    let idx = verbosity.clamp(1, 5) as usize - 1;
    levels[idx].to_string()
}

/// Short commit of a git checkout, and whether the tree is dirty.
pub fn git_commit(dir: &Path) -> (Option<String>, bool) {
    let rev = Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .current_dir(dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    let dirty = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| !o.stdout.is_empty());

    (rev, dirty)
}

/// Join bootnode entries the way most clients want them: one comma-separated
/// flag. Returns `None` when there are no bootnodes, so callers can omit the
/// flag entirely (an empty `--bootnodes=` is an error in several clients).
pub fn bootnodes_flag(flag: &str, bootnodes: &[String]) -> Option<String> {
    if bootnodes.is_empty() {
        None
    } else {
        Some(format!("{flag}={}", bootnodes.join(",")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_level_clamps_and_indexes() {
        let levels = ["error", "warn", "info", "debug", "trace"];
        assert_eq!(log_level(1, levels), "error");
        assert_eq!(log_level(3, levels), "info");
        assert_eq!(log_level(5, levels), "trace");
        // Out of range in both directions clamps rather than panicking.
        assert_eq!(log_level(0, levels), "error");
        assert_eq!(log_level(99, levels), "trace");
    }

    #[test]
    fn bootnodes_flag_is_omitted_when_empty() {
        assert_eq!(bootnodes_flag("--bootnodes", &[]), None);
        assert_eq!(
            bootnodes_flag("--bootnodes", &["a".into(), "b".into()]),
            Some("--bootnodes=a,b".to_string())
        );
    }
}
