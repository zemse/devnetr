//! Turning a parsed [`RawPair`] into concrete clients and executables.
//!
//! Parsing deliberately leaves a path-shaped side unresolved, because working
//! out which client lives in `../lighthouse-worktree` means looking at the
//! disk. This module does that half: detect the client, then decide whether to
//! run an existing binary, build the tree, or pull an image.

use std::path::{Path, PathBuf};

use crate::core::{ClClient, ElClient, RawPair, RawSide, Runtime, Source};

use crate::adapters::{cl_adapter, el_adapter};

/// How devnetr will obtain one side's executable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Executable {
    /// Run this binary as-is.
    Binary(PathBuf),
    /// Build this source tree first; the build produces `artifact`.
    Build { dir: PathBuf, artifact: PathBuf },
    /// Run this container image.
    Image(String),
}

impl Executable {
    pub fn runtime(&self) -> Runtime {
        match self {
            Executable::Image(_) => Runtime::Docker,
            _ => Runtime::Host,
        }
    }

    /// The path the process will eventually be launched from, if on the host.
    pub fn host_path(&self) -> Option<&PathBuf> {
        match self {
            Executable::Binary(p) => Some(p),
            Executable::Build { artifact, .. } => Some(artifact),
            Executable::Image(_) => None,
        }
    }
}

/// One fully resolved side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedSide<C> {
    pub client: C,
    pub executable: Executable,
    pub flags: Vec<String>,
}

/// A fully resolved pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedPair {
    pub cl: ResolvedSide<ClClient>,
    pub el: ResolvedSide<ElClient>,
    pub count: u16,
}

/// Where the sibling client checkouts live, relative to the devnetr repo.
///
/// `../consensus/<client>` and `../execution/<client>`, matching the layout the
/// clones were made into.
#[derive(Clone, Debug)]
pub struct Workspace {
    pub consensus_dir: PathBuf,
    pub execution_dir: PathBuf,
}

impl Workspace {
    /// Infer the workspace from a starting directory by walking up until a
    /// directory holding both `consensus/` and `execution/` is found.
    pub fn discover(start: &Path) -> Option<Workspace> {
        let mut dir = Some(start);
        while let Some(d) = dir {
            let consensus = d.join("consensus");
            let execution = d.join("execution");
            if consensus.is_dir() && execution.is_dir() {
                return Some(Workspace {
                    consensus_dir: consensus,
                    execution_dir: execution,
                });
            }
            dir = d.parent();
        }
        None
    }

    fn default_dir(&self, client: crate::core::AnyClient) -> PathBuf {
        match client {
            crate::core::AnyClient::El(c) => self.execution_dir.join(c.repo_dir()),
            crate::core::AnyClient::Cl(c) => self.consensus_dir.join(c.repo_dir()),
        }
    }
}

/// Expand a leading `~` using `$HOME`.
fn expand_home(path: &Path) -> PathBuf {
    let Ok(text) = path.strip_prefix("~") else {
        return path.to_path_buf();
    };
    match std::env::var("HOME") {
        Ok(home) => Path::new(&home).join(text),
        Err(_) => path.to_path_buf(),
    }
}

/// Detect which execution client a directory holds.
pub fn detect_el_project(dir: &Path) -> Option<ElClient> {
    ElClient::ALL
        .into_iter()
        .find(|c| el_adapter(*c).detect_project(dir))
}

/// Detect which consensus client a directory holds.
pub fn detect_cl_project(dir: &Path) -> Option<ClClient> {
    ClClient::ALL
        .into_iter()
        .find(|c| cl_adapter(*c).detect_project(dir))
}

/// Decide how to obtain an executable from a resolved source tree.
///
/// A tree that has already been built is used as-is; otherwise it is queued for
/// a build. Callers that want a rebuild regardless can force it.
fn executable_for_project(dir: &Path, artifact: PathBuf, force_build: bool) -> Executable {
    executable_for_project_marked(dir, artifact.clone(), artifact, force_build)
}

/// As [`executable_for_project`], but with the "already built" test separated
/// from the thing that gets run.
fn executable_for_project_marked(
    dir: &Path,
    artifact: PathBuf,
    marker: PathBuf,
    force_build: bool,
) -> Executable {
    if !force_build && marker.is_file() {
        return Executable::Binary(artifact);
    }
    Executable::Build {
        dir: dir.to_path_buf(),
        artifact,
    }
}

/// Resolve the execution side.
fn resolve_el(
    side: &RawSide,
    workspace: Option<&Workspace>,
    force_build: bool,
) -> anyhow::Result<ResolvedSide<ElClient>> {
    let (client, executable) = match &side.source {
        Source::Image(reference) => {
            let client: ElClient = side
                .token
                .parse()
                .map_err(|e| anyhow::anyhow!("{e}; name the client as <client>=docker://<ref>"))?;
            (client, Executable::Image(reference.clone()))
        }
        Source::Project(path) => {
            let dir = expand_home(path);
            if !dir.is_dir() {
                anyhow::bail!("no such directory: {}", dir.display());
            }
            let client = detect_el_project(&dir).ok_or_else(|| {
                anyhow::anyhow!(
                    "could not tell which execution client lives in {}; \
                     expected one of {}",
                    dir.display(),
                    ElClient::ALL
                        .iter()
                        .map(|c| c.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
            let artifact = el_adapter(client).artifact_path(&dir);
            (client, executable_for_project(&dir, artifact, force_build))
        }
        Source::Binary(path) => {
            let client: ElClient = side.token.parse().map_err(|e| anyhow::anyhow!("{e}"))?;
            (client, Executable::Binary(expand_home(path)))
        }
        Source::Default => {
            let client: ElClient = side.token.parse().map_err(|e| anyhow::anyhow!("{e}"))?;
            match workspace {
                Some(ws) => {
                    let dir = ws.default_dir(crate::core::AnyClient::El(client));
                    if !dir.is_dir() {
                        anyhow::bail!(
                            "{client} is not checked out at {}; clone it or pass a path",
                            dir.display()
                        );
                    }
                    let artifact = el_adapter(client).artifact_path(&dir);
                    (client, executable_for_project(&dir, artifact, force_build))
                }
                // No checkout to build from, so fall back to the published
                // image for the devnet.
                None => (
                    client,
                    Executable::Image(format!("{}:glamsterdam-devnet-7", client.image_repo())),
                ),
            }
        }
    };

    Ok(ResolvedSide {
        client,
        executable,
        flags: side.flags.clone(),
    })
}

/// Resolve the consensus side.
fn resolve_cl(
    side: &RawSide,
    workspace: Option<&Workspace>,
    force_build: bool,
) -> anyhow::Result<ResolvedSide<ClClient>> {
    let (client, executable) = match &side.source {
        Source::Image(reference) => {
            let client: ClClient = side
                .token
                .parse()
                .map_err(|e| anyhow::anyhow!("{e}; name the client as <client>=docker://<ref>"))?;
            (client, Executable::Image(reference.clone()))
        }
        Source::Project(path) => {
            let dir = expand_home(path);
            if !dir.is_dir() {
                anyhow::bail!("no such directory: {}", dir.display());
            }
            let client = detect_cl_project(&dir).ok_or_else(|| {
                anyhow::anyhow!(
                    "could not tell which consensus client lives in {}; \
                     expected one of {}",
                    dir.display(),
                    ClClient::ALL
                        .iter()
                        .map(|c| c.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
            let adapter = cl_adapter(client);
            let artifact = adapter.artifact_path(&dir);
            let marker = adapter.build_marker_path(&dir);
            (
                client,
                executable_for_project_marked(&dir, artifact, marker, force_build),
            )
        }
        Source::Binary(path) => {
            let client: ClClient = side.token.parse().map_err(|e| anyhow::anyhow!("{e}"))?;
            (client, Executable::Binary(expand_home(path)))
        }
        Source::Default => {
            let client: ClClient = side.token.parse().map_err(|e| anyhow::anyhow!("{e}"))?;
            match workspace {
                Some(ws) => {
                    let dir = ws.default_dir(crate::core::AnyClient::Cl(client));
                    if !dir.is_dir() {
                        anyhow::bail!(
                            "{client} is not checked out at {}; clone it or pass a path",
                            dir.display()
                        );
                    }
                    let adapter = cl_adapter(client);
                    let artifact = adapter.artifact_path(&dir);
                    let marker = adapter.build_marker_path(&dir);
                    (
                        client,
                        executable_for_project_marked(&dir, artifact, marker, force_build),
                    )
                }
                None => (
                    client,
                    Executable::Image(format!("{}:glamsterdam-devnet-7", client.image_repo())),
                ),
            }
        }
    };

    Ok(ResolvedSide {
        client,
        executable,
        flags: side.flags.clone(),
    })
}

/// Resolve a parsed pair against the disk.
pub fn resolve(
    pair: &RawPair,
    workspace: Option<&Workspace>,
    force_build: bool,
) -> anyhow::Result<ResolvedPair> {
    let cl = resolve_cl(&pair.cl, workspace, force_build)
        .map_err(|e| anyhow::anyhow!("consensus side '{}': {e}", pair.cl.token))?;
    let el = resolve_el(&pair.el, workspace, force_build)
        .map_err(|e| anyhow::anyhow!("execution side '{}': {e}", pair.el.token))?;
    Ok(ResolvedPair {
        cl,
        el,
        count: pair.count,
    })
}

/// Resolve every pair in a spec.
pub fn resolve_all(
    pairs: &[RawPair],
    workspace: Option<&Workspace>,
    force_build: bool,
) -> anyhow::Result<Vec<ResolvedPair>> {
    pairs
        .iter()
        .map(|p| resolve(p, workspace, force_build))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A throwaway directory tree, cleaned up on drop.
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let dir = std::env::temp_dir().join(format!(
                "dn-resolve-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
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

    fn raw(token: &str) -> RawPair {
        token.parse().unwrap()
    }

    #[test]
    fn detects_a_lighthouse_worktree_from_its_marker_file() {
        let tmp = Tmp::new("lh");
        tmp.file("beacon_node/Cargo.toml");
        assert_eq!(detect_cl_project(&tmp.0), Some(ClClient::Lighthouse));
        assert_eq!(detect_el_project(&tmp.0), None);
    }

    #[test]
    fn detects_a_geth_worktree_from_its_marker_file() {
        let tmp = Tmp::new("geth");
        tmp.file("cmd/geth/main.go");
        assert_eq!(detect_el_project(&tmp.0), Some(ElClient::Geth));
        assert_eq!(detect_cl_project(&tmp.0), None);
    }

    #[test]
    fn resolves_worktree_paths_on_both_sides() {
        let cl = Tmp::new("wt-lh");
        cl.file("beacon_node/Cargo.toml");
        let el = Tmp::new("wt-geth");
        el.file("cmd/geth/main.go");

        let spec = format!("{}:{}:2", cl.0.display(), el.0.display());
        let resolved = resolve(&raw(&spec), None, false).unwrap();

        assert_eq!(resolved.cl.client, ClClient::Lighthouse);
        assert_eq!(resolved.el.client, ElClient::Geth);
        assert_eq!(resolved.count, 2);
    }

    #[test]
    fn an_unbuilt_worktree_is_queued_for_a_build() {
        let tmp = Tmp::new("unbuilt");
        tmp.file("beacon_node/Cargo.toml");
        let spec = format!("{}:geth", tmp.0.display());
        let resolved = resolve(&raw(&spec), None, false).unwrap();

        match &resolved.cl.executable {
            Executable::Build { dir, artifact } => {
                assert_eq!(dir, &tmp.0);
                assert!(
                    artifact.ends_with("target/release/lighthouse"),
                    "{artifact:?}"
                );
            }
            other => panic!("expected a build, got {other:?}"),
        }
    }

    #[test]
    fn an_already_built_worktree_runs_its_existing_binary() {
        let tmp = Tmp::new("built");
        tmp.file("beacon_node/Cargo.toml");
        let artifact = tmp.file("target/release/lighthouse");

        let spec = format!("{}:geth", tmp.0.display());
        let resolved = resolve(&raw(&spec), None, false).unwrap();
        assert_eq!(resolved.cl.executable, Executable::Binary(artifact.clone()));

        // Unless a rebuild is explicitly asked for.
        let forced = resolve(&raw(&spec), None, true).unwrap();
        assert!(matches!(forced.cl.executable, Executable::Build { .. }));
    }

    #[test]
    fn an_undetectable_directory_names_the_clients_it_looked_for() {
        let tmp = Tmp::new("empty");
        tmp.file("README.md");
        let spec = format!("{}:geth", tmp.0.display());
        let err = resolve(&raw(&spec), None, false).unwrap_err().to_string();
        assert!(
            err.contains("could not tell which consensus client"),
            "{err}"
        );
        assert!(err.contains("lighthouse"), "{err}");
    }

    #[test]
    fn a_missing_directory_fails_loudly() {
        let err = resolve(&raw("/definitely/not/here:geth"), None, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("no such directory"), "{err}");
    }

    #[test]
    fn flags_survive_resolution() {
        let resolved = resolve(
            &raw("lighthouse[--target-peers 3]:reth[--full]"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(resolved.cl.flags, ["--target-peers", "3"]);
        assert_eq!(resolved.el.flags, ["--full"]);
    }

    #[test]
    fn images_resolve_without_touching_the_disk() {
        let resolved = resolve(
            &raw("teku=docker://ethpandaops/teku:glamsterdam-devnet-7:geth"),
            None,
            false,
        )
        .unwrap();
        assert_eq!(resolved.cl.client, ClClient::Teku);
        assert_eq!(
            resolved.cl.executable,
            Executable::Image("ethpandaops/teku:glamsterdam-devnet-7".into())
        );
        assert_eq!(resolved.cl.executable.runtime(), Runtime::Docker);
    }

    #[test]
    fn a_swapped_pair_is_rejected_rather_than_silently_accepted() {
        // `reth:lighthouse` puts the execution client first. Nothing about the
        // token shape catches that, so resolution has to.
        let err = resolve(&raw("reth:lighthouse"), None, false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("consensus side"), "{err}");
        assert!(err.contains("reth"), "{err}");
    }

    #[test]
    fn workspace_discovery_walks_up_to_the_checkout_root() {
        let tmp = Tmp::new("ws");
        tmp.file("consensus/lighthouse/beacon_node/Cargo.toml");
        tmp.file("execution/geth/cmd/geth/main.go");
        let nested = tmp.0.join("devnetr/crates/dn-adapters");
        fs::create_dir_all(&nested).unwrap();

        let ws = Workspace::discover(&nested).expect("should find the checkout root");
        assert_eq!(ws.consensus_dir, tmp.0.join("consensus"));

        let resolved = resolve(&raw("lighthouse:geth"), Some(&ws), false).unwrap();
        assert_eq!(resolved.cl.client, ClClient::Lighthouse);
        assert_eq!(resolved.el.client, ElClient::Geth);
        // Named clients resolve to the sibling checkouts, not to images.
        assert!(matches!(
            resolved.cl.executable,
            Executable::Build { .. } | Executable::Binary(_)
        ));
    }

    #[test]
    fn a_named_client_missing_from_the_workspace_says_so() {
        let tmp = Tmp::new("partial");
        tmp.file("consensus/lighthouse/beacon_node/Cargo.toml");
        tmp.file("execution/geth/cmd/geth/main.go");
        let ws = Workspace::discover(&tmp.0).unwrap();

        let err = resolve(&raw("lighthouse:reth"), Some(&ws), false)
            .unwrap_err()
            .to_string();
        assert!(err.contains("not checked out"), "{err}");
    }
}
