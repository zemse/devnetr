//! Building a client from a source tree.
//!
//! Each adapter declares how its client is built and where the build lands.
//! This module runs that command and checks the artifact actually appeared,
//! because several of these toolchains exit zero while producing nothing useful.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::adapters::Executable;

/// Resolve an [`Executable`] to a runnable path, building first if needed.
///
/// Images resolve to `None`: they are pulled by the runtime, not built here.
pub fn ensure(exe: &Executable, quiet: bool) -> anyhow::Result<Option<PathBuf>> {
    match exe {
        Executable::Image(_) => Ok(None),
        Executable::Binary(path) => {
            if !path.is_file() {
                anyhow::bail!("binary does not exist: {}", path.display());
            }
            Ok(Some(path.clone()))
        }
        Executable::Build { dir, artifact } => {
            build(dir, artifact, quiet)?;
            Ok(Some(artifact.clone()))
        }
    }
}

/// The build command for whichever client lives in `dir`.
fn command_for(dir: &Path) -> anyhow::Result<(&'static str, Vec<String>)> {
    if let Some(client) = crate::adapters::resolve::detect_el_project(dir) {
        return Ok(crate::adapters::el_adapter(client).build_command());
    }
    if let Some(client) = crate::adapters::resolve::detect_cl_project(dir) {
        return Ok(crate::adapters::cl_adapter(client).build_command());
    }
    anyhow::bail!("no known client in {}", dir.display())
}

/// Check out any submodules the tree declares but has not fetched.
///
/// grandine keeps `eth2_libp2p` and its dedicated executor as submodules, and a
/// plain clone leaves them empty. cargo then fails on a missing workspace
/// member manifest, which says nothing about submodules at all.
fn init_submodules(dir: &Path, quiet: bool) -> anyhow::Result<()> {
    if !dir.join(".gitmodules").is_file() {
        return Ok(());
    }
    // A leading `-` means the submodule is declared but not checked out.
    let status = Command::new("git")
        .args(["submodule", "status"])
        .current_dir(dir)
        .output();
    let Ok(status) = status else { return Ok(()) };
    let listing = String::from_utf8_lossy(&status.stdout);
    if !listing.lines().any(|l| l.starts_with('-')) {
        return Ok(());
    }

    if !quiet {
        eprintln!("fetching submodules for {}", dir.display());
    }
    let mut cmd = Command::new("git");
    cmd.args(["submodule", "update", "--init", "--recursive"])
        .current_dir(dir);
    if quiet {
        cmd.stdout(Stdio::null());
    }
    let status = cmd
        .status()
        .map_err(|e| anyhow::anyhow!("failed to run git in {}: {e}", dir.display()))?;
    if !status.success() {
        anyhow::bail!(
            "`git submodule update --init --recursive` failed in {} with {status}",
            dir.display()
        );
    }
    Ok(())
}

/// Build the tree at `dir` and verify `artifact` exists afterwards.
pub fn build(dir: &Path, artifact: &Path, quiet: bool) -> anyhow::Result<()> {
    init_submodules(dir, quiet)?;
    let (program, args) = command_for(dir)?;

    // A relative program like `./gradlew` only resolves from the tree itself.
    let program_path = if program.starts_with("./") {
        dir.join(program.trim_start_matches("./"))
    } else {
        PathBuf::from(program)
    };

    let mut cmd = Command::new(&program_path);
    cmd.args(&args).current_dir(dir);
    if quiet {
        cmd.stdout(Stdio::null());
    }

    let status = cmd.status().map_err(|e| {
        anyhow::anyhow!(
            "failed to run `{} {}` in {}: {e}",
            program_path.display(),
            args.join(" "),
            dir.display()
        )
    })?;

    if !status.success() {
        anyhow::bail!(
            "`{} {}` failed in {} with {status}",
            program_path.display(),
            args.join(" "),
            dir.display()
        );
    }

    // Several of these build systems exit zero without producing a binary, so
    // a successful status is not enough to trust.
    if !artifact.is_file() {
        anyhow::bail!(
            "build of {} reported success but {} is missing",
            dir.display(),
            artifact.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let dir = std::env::temp_dir().join(format!("dn-build-{tag}-{}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }
        fn file(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, "").unwrap();
            p
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    #[test]
    fn an_existing_binary_is_used_as_is() {
        let tmp = Tmp::new("bin");
        let bin = tmp.file("some-binary");
        let got = ensure(&Executable::Binary(bin.clone()), true).unwrap();
        assert_eq!(got, Some(bin));
    }

    #[test]
    fn a_missing_binary_fails_rather_than_silently_skipping() {
        let err = ensure(&Executable::Binary("/definitely/not/here".into()), true)
            .unwrap_err()
            .to_string();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn images_are_left_to_the_runtime() {
        assert_eq!(
            ensure(&Executable::Image("some/image:tag".into()), true).unwrap(),
            None
        );
    }

    #[test]
    fn build_commands_are_looked_up_from_the_tree_contents() {
        let tmp = Tmp::new("cmd");
        tmp.file("cmd/geth/main.go");
        let (program, args) = command_for(&tmp.0).unwrap();
        assert_eq!(program, "make");
        assert_eq!(args, ["geth"]);

        let tmp = Tmp::new("cmd-lh");
        tmp.file("beacon_node/Cargo.toml");
        let (program, _) = command_for(&tmp.0).unwrap();
        assert_eq!(program, "cargo");
    }

    #[test]
    fn an_unrecognised_tree_is_reported_not_guessed() {
        let tmp = Tmp::new("unknown");
        tmp.file("README.md");
        let err = command_for(&tmp.0).unwrap_err().to_string();
        assert!(err.contains("no known client"), "{err}");
    }

    #[test]
    fn a_build_that_produces_nothing_is_an_error() {
        // `make geth` in a tree with no Makefile fails, and even if a build
        // system exited zero the missing artifact must still be caught.
        let tmp = Tmp::new("noop");
        tmp.file("cmd/geth/main.go");
        let artifact = tmp.0.join("build/bin/geth");
        let err = build(&tmp.0, &artifact, true).unwrap_err().to_string();
        assert!(
            err.contains("failed") || err.contains("missing"),
            "expected a build failure, got: {err}"
        );
    }
}
