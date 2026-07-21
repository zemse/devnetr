//! Records which commit devnetr was built from.
//!
//! Best effort on purpose. An uncommitted edit touches neither `HEAD` nor the
//! index, so the recorded sha can be right while the code is not, which is
//! exactly why the sha is only ever a diagnostic here and never the thing a
//! version check turns on. See `build_info.rs`.

use std::process::Command;

fn main() {
    let git_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.git");
    println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
    println!("cargo:rerun-if-changed={}", git_dir.join("index").display());

    let sha = git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".to_string());
    let dirty = git(&["status", "--porcelain"]).is_some_and(|s| !s.trim().is_empty());

    println!("cargo:rustc-env=DEVNETR_GIT_SHA={sha}");
    println!("cargo:rustc-env=DEVNETR_GIT_DIRTY={dirty}");
}

/// Run a git command, or `None` if git is absent or this is not a checkout.
fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}
