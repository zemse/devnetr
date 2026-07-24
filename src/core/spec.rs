//! Devnet spec tokens.
//!
//! A token names a consensus client, an execution client, and how many such
//! pairs to run:
//!
//! ```text
//! lighthouse:reth
//! lighthouse:geth:2
//! ../lighthouse-worktree:../geth-worktree:2
//! lighthouse[--target-peers 3]:reth[--full]
//! nimbus-eth2:nethermind=docker://ethpandaops/nethermind:glamsterdam-devnet-7
//! ```
//!
//! Consensus comes first, matching how the devnets themselves name nodes
//! (`lighthouse-nethermind-1`, `prysm-ethrex-1`).
//!
//! Parsing is pure: a side that is a filesystem path keeps its client
//! unresolved, because working out which client a worktree holds means touching
//! the disk. [`RawPair::resolve`] does that half separately.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::core::types::Runtime;

/// Where a single client's executable comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// The default checkout for this client under `execution/`/`consensus/`.
    Default,
    /// A source tree to detect, build, and run from.
    Project(PathBuf),
    /// An already-built binary.
    Binary(PathBuf),
    /// A published container image.
    Image(String),
}

impl Source {
    /// The runtime this source implies, if it forces one.
    pub fn runtime(&self) -> Option<Runtime> {
        match self {
            Source::Image(_) => Some(Runtime::Docker),
            Source::Project(_) | Source::Binary(_) => Some(Runtime::Host),
            Source::Default => None,
        }
    }

    /// The directory to detect a client from, if this source has one.
    pub fn project_dir(&self) -> Option<&PathBuf> {
        match self {
            Source::Project(p) => Some(p),
            _ => None,
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Default => f.write_str("default"),
            Source::Project(p) | Source::Binary(p) => write!(f, "{}", p.display()),
            Source::Image(r) => write!(f, "docker://{r}"),
        }
    }
}

/// One side of a pair, before its client is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawSide {
    /// The client name or path exactly as written, minus any flags.
    pub token: String,
    /// Where the executable comes from.
    pub source: Source,
    /// Flags from `[...]`, appended verbatim to the generated argv.
    pub flags: Vec<String>,
}

impl RawSide {
    /// True if this side names a client outright rather than pointing at a path.
    pub fn is_named(&self) -> bool {
        matches!(self.source, Source::Default | Source::Image(_))
    }
}

/// A parsed spec token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawPair {
    pub cl: RawSide,
    pub el: RawSide,
    pub count: u16,
}

/// Split a token on `:`, ignoring separators inside `[...]` and rejoining the
/// `scheme://host:tag` form so image tags survive.
fn split_parts(token: &str) -> Result<Vec<String>, String> {
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut depth = 0usize;
    let mut chars = token.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '[' => {
                depth += 1;
                current.push(c);
            }
            ']' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| format!("unbalanced ']' in spec '{token}'"))?;
                current.push(c);
            }
            ':' if depth == 0 => {
                // Keep `docker://` attached rather than splitting the token at
                // its own scheme separator. This must match `://` and not a
                // bare `:/`, or an absolute path like `/opt/lh:/opt/geth`
                // would be swallowed as one part.
                let mut lookahead = chars.clone();
                if lookahead.next() == Some('/') && lookahead.next() == Some('/') {
                    current.push(c);
                    continue;
                }
                parts.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    if depth != 0 {
        return Err(format!("unbalanced '[' in spec '{token}'"));
    }
    parts.push(current);

    // A part holding a `scheme://` reference swallows the next part, which is
    // its tag: `docker://repo:tag` split into `docker://repo` and `tag`.
    let mut merged: Vec<String> = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let part = parts[i].clone();
        if part.contains("://") && !part.contains(']') && i + 1 < parts.len() {
            let next = &parts[i + 1];
            // Only absorb something that looks like a tag, never a count or a
            // following client name.
            let is_tag = !next.is_empty()
                && !next.bytes().all(|b| b.is_ascii_digit())
                && !next.contains('/');
            if is_tag {
                merged.push(format!("{part}:{next}"));
                i += 2;
                continue;
            }
        }
        merged.push(part);
        i += 1;
    }
    Ok(merged)
}

/// Peel a trailing `[...]` flag group off a part.
fn split_flags(part: &str) -> Result<(&str, Vec<String>), String> {
    let Some(open) = part.find('[') else {
        return Ok((part, Vec::new()));
    };
    let close = part
        .rfind(']')
        .ok_or_else(|| format!("missing ']' in spec part '{part}'"))?;
    if close < open {
        return Err(format!("mismatched brackets in spec part '{part}'"));
    }
    if close != part.len() - 1 {
        return Err(format!(
            "flags must be the last thing in a spec part, got '{part}'"
        ));
    }
    let flags: Vec<String> = part[open + 1..close]
        .split_whitespace()
        .map(str::to_string)
        .collect();
    Ok((&part[..open], flags))
}

/// A part is a path if it looks like one. Bare words are client names.
fn looks_like_path(text: &str) -> bool {
    text.starts_with('.') || text.starts_with('/') || text.starts_with('~') || text.contains('/')
}

fn parse_side(part: &str) -> Result<RawSide, String> {
    let (body, flags) = split_flags(part)?;
    let body = body.trim();
    if body.is_empty() {
        return Err("empty side in spec".to_string());
    }

    // `<client>=docker://<ref>` pins a named client to an image.
    if let Some((name, rest)) = body.split_once('=') {
        let image = rest
            .strip_prefix("docker://")
            .ok_or_else(|| format!("expected docker:// after '=' in '{body}'"))?;
        if image.is_empty() {
            return Err(format!("empty image reference in '{body}'"));
        }
        return Ok(RawSide {
            token: name.to_string(),
            source: Source::Image(image.to_string()),
            flags,
        });
    }

    if let Some(image) = body.strip_prefix("docker://") {
        return Ok(RawSide {
            token: image.to_string(),
            source: Source::Image(image.to_string()),
            flags,
        });
    }

    if looks_like_path(body) {
        return Ok(RawSide {
            token: body.to_string(),
            source: Source::Project(PathBuf::from(body)),
            flags,
        });
    }

    Ok(RawSide {
        token: body.to_string(),
        source: Source::Default,
        flags,
    })
}

impl FromStr for RawPair {
    type Err = String;

    fn from_str(token: &str) -> Result<Self, Self::Err> {
        let token = token.trim();
        if token.is_empty() {
            return Err("empty spec token".to_string());
        }

        let mut parts = split_parts(token)?;

        // A trailing all-digits part is the count.
        let mut count: u16 = 1;
        if parts.len() > 2 {
            let last = parts.last().expect("checked len");
            if !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
                count = last
                    .parse()
                    .map_err(|_| format!("count '{last}' is out of range in '{token}'"))?;
                if count == 0 {
                    return Err(format!("count must be at least 1 in '{token}'"));
                }
                parts.pop();
            }
        }

        if parts.len() != 2 {
            return Err(format!(
                "spec '{token}' must be <consensus>:<execution>[:<count>], \
                 e.g. lighthouse:reth:2"
            ));
        }

        Ok(RawPair {
            cl: parse_side(&parts[0])?,
            el: parse_side(&parts[1])?,
            count,
        })
    }
}

/// Parse a whole devnet spec.
pub fn parse_specs<I, S>(tokens: I) -> Result<Vec<RawPair>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let specs: Vec<RawPair> = tokens
        .into_iter()
        .map(|t| RawPair::from_str(t.as_ref()))
        .collect::<Result<_, _>>()?;
    if specs.is_empty() {
        return Err("a devnet needs at least one <consensus>:<execution> spec".to_string());
    }
    Ok(specs)
}

/// Total node count across all tokens.
pub fn total_nodes(specs: &[RawPair]) -> u32 {
    specs.iter().map(|s| u32::from(s.count)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(token: &str) -> RawPair {
        token.parse().unwrap_or_else(|e| panic!("{token}: {e}"))
    }

    #[test]
    fn consensus_comes_first() {
        let p = pair("lighthouse:reth");
        assert_eq!(p.cl.token, "lighthouse");
        assert_eq!(p.el.token, "reth");
        assert_eq!(p.count, 1);
    }

    #[test]
    fn trailing_digits_are_the_count() {
        let p = pair("lighthouse:geth:2");
        assert_eq!(p.cl.token, "lighthouse");
        assert_eq!(p.el.token, "geth");
        assert_eq!(p.count, 2);
    }

    #[test]
    fn worktree_paths_stay_unresolved() {
        let p = pair("../lighthouse-worktree:../geth-worktree:2");
        assert_eq!(
            p.cl.source,
            Source::Project(PathBuf::from("../lighthouse-worktree"))
        );
        assert_eq!(
            p.el.source,
            Source::Project(PathBuf::from("../geth-worktree"))
        );
        assert_eq!(p.count, 2);
        // Which client a worktree holds is a disk question, not a parse one.
        assert!(!p.cl.is_named());
        assert!(!p.el.is_named());
    }

    #[test]
    fn flags_attach_to_the_side_that_declared_them() {
        let p = pair("lighthouse[--flag1 --flag2]:reth[--flag1]");
        assert_eq!(p.cl.token, "lighthouse");
        assert_eq!(p.cl.flags, ["--flag1", "--flag2"]);
        assert_eq!(p.el.token, "reth");
        assert_eq!(p.el.flags, ["--flag1"]);
    }

    #[test]
    fn flags_may_contain_values_and_colons() {
        let p = pair("lighthouse[--target-peers 3 --boot-nodes enr:-abc]:geth");
        assert_eq!(
            p.cl.flags,
            ["--target-peers", "3", "--boot-nodes", "enr:-abc"]
        );
        assert!(p.el.flags.is_empty());
    }

    #[test]
    fn flags_combine_with_a_count() {
        let p = pair("lighthouse[--subscribe-all-subnets]:reth:3");
        assert_eq!(p.count, 3);
        assert_eq!(p.cl.flags, ["--subscribe-all-subnets"]);
    }

    #[test]
    fn flags_combine_with_paths() {
        let p = pair("../lh[--debug-level debug]:../geth[--syncmode full]:2");
        assert_eq!(p.cl.source, Source::Project(PathBuf::from("../lh")));
        assert_eq!(p.cl.flags, ["--debug-level", "debug"]);
        assert_eq!(p.el.flags, ["--syncmode", "full"]);
        assert_eq!(p.count, 2);
    }

    #[test]
    fn image_tags_survive_the_colon_separator() {
        let p = pair("nimbus-eth2:nethermind=docker://ethpandaops/nethermind:glamsterdam-devnet-7");
        assert_eq!(p.cl.token, "nimbus-eth2");
        assert_eq!(p.el.token, "nethermind");
        assert_eq!(
            p.el.source,
            Source::Image("ethpandaops/nethermind:glamsterdam-devnet-7".into())
        );
        assert_eq!(p.count, 1);
        assert_eq!(p.el.source.runtime(), Some(Runtime::Docker));
    }

    #[test]
    fn an_image_tag_does_not_eat_a_following_count() {
        let p = pair("teku=docker://ethpandaops/teku:glamsterdam-devnet-7:geth:4");
        assert_eq!(p.count, 4);
        assert_eq!(
            p.cl.source,
            Source::Image("ethpandaops/teku:glamsterdam-devnet-7".into())
        );
        assert_eq!(p.el.token, "geth");
    }

    #[test]
    fn absolute_paths_on_both_sides_stay_separate() {
        // `:/` must not be mistaken for a `://` scheme, or the whole token
        // collapses into a single unparseable part.
        let p = pair("/opt/lighthouse:/opt/geth:2");
        assert_eq!(
            p.cl.source,
            Source::Project(PathBuf::from("/opt/lighthouse"))
        );
        assert_eq!(p.el.source, Source::Project(PathBuf::from("/opt/geth")));
        assert_eq!(p.count, 2);
    }

    #[test]
    fn absolute_and_tilde_paths_are_paths() {
        assert_eq!(
            pair("/opt/lighthouse:/opt/geth").cl.source,
            Source::Project(PathBuf::from("/opt/lighthouse"))
        );
        assert_eq!(
            pair("~/src/lighthouse:~/src/geth").el.source,
            Source::Project(PathBuf::from("~/src/geth"))
        );
    }

    #[test]
    fn hyphenated_client_names_are_not_split() {
        let p = pair("nimbus-eth2:nimbus-eth1:2");
        assert_eq!(p.cl.token, "nimbus-eth2");
        assert_eq!(p.el.token, "nimbus-eth1");
        assert_eq!(p.count, 2);
    }

    #[test]
    fn rejects_malformed_tokens() {
        for bad in [
            "lighthouse",            // only one layer
            "",                      // empty
            "lighthouse:",           // empty execution side
            ":reth",                 // empty consensus side
            "lighthouse:reth:0",     // zero count
            "lighthouse[--a:reth",   // unbalanced bracket
            "lighthouse]--a[:reth",  // unbalanced bracket
            "lighthouse[--a]x:reth", // flags not at the end
            "lighthouse:reth:2:3",   // too many parts
        ] {
            assert!(
                bad.parse::<RawPair>().is_err(),
                "expected '{bad}' to be rejected"
            );
        }
    }

    #[test]
    fn counts_total_nodes() {
        let specs = parse_specs(["lighthouse:reth:2", "prysm:geth:3", "teku:besu"]).unwrap();
        assert_eq!(total_nodes(&specs), 6);
        assert!(parse_specs(Vec::<String>::new()).is_err());
    }

    #[test]
    fn count_only_applies_with_three_parts() {
        // A two-part token whose execution side is literally digits is a
        // malformed client name, not an implicit count.
        let p = pair("lighthouse:reth");
        assert_eq!(p.count, 1);
        assert_eq!(p.el.token, "reth");
    }
}
