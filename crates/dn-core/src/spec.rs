//! Devnet spec tokens.
//!
//! A token names an EL+CL pair and how many of them to run:
//!
//! ```text
//! geth+lighthouse:2
//! reth+prysm
//! nethermind=docker://ethpandaops/nethermind:glamsterdam-devnet-7+teku
//! ./execution/reth+lighthouse:3
//! ```
//!
//! `+` joins the layers rather than `-`, because client names themselves
//! contain hyphens (`nimbus-eth1`, `nimbus-eth2`) and a hyphen separator would
//! be ambiguous.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::types::{ClClient, ElClient, Runtime};

/// Where a single client's executable comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    /// Use whatever binary is registered for this client, or the default
    /// checkout under `execution/`/`consensus/`.
    Registered,
    /// A prebuilt binary at this path.
    Binary(PathBuf),
    /// A source tree to build before running.
    Project(PathBuf),
    /// A published container image reference.
    Image(String),
}

impl Source {
    pub fn runtime(&self) -> Option<Runtime> {
        match self {
            Source::Image(_) => Some(Runtime::Docker),
            Source::Binary(_) | Source::Project(_) => Some(Runtime::Host),
            Source::Registered => None,
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Registered => f.write_str("registered"),
            Source::Binary(p) | Source::Project(p) => write!(f, "{}", p.display()),
            Source::Image(r) => write!(f, "docker://{r}"),
        }
    }
}

/// One side of a pair: which client, and where its executable comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SideSpec<C> {
    pub client: C,
    pub source: Source,
}

/// A parsed spec token: an EL+CL pair repeated `count` times.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairSpec {
    pub el: SideSpec<ElClient>,
    pub cl: SideSpec<ClClient>,
    pub count: u16,
}

impl PairSpec {
    /// Base name for nodes produced by this token, e.g. `geth_lighthouse`.
    pub fn base_name(&self) -> String {
        format!("{}_{}", self.el.client, self.cl.client)
    }
}

impl fmt::Display for PairSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}+{}", self.el.client, self.cl.client)?;
        if self.count != 1 {
            write!(f, ":{}", self.count)?;
        }
        Ok(())
    }
}

/// Split a token's trailing `:<count>`.
///
/// Only a final segment that is entirely digits counts, so image tags survive:
/// `docker://img:glamsterdam-devnet-7` keeps its tag, `geth+lighthouse:2` does
/// not. A purely numeric image tag would be misread; use `--count` in that case.
fn split_count(token: &str) -> Result<(&str, u16), String> {
    let Some((head, tail)) = token.rsplit_once(':') else {
        return Ok((token, 1));
    };
    if tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()) {
        return Ok((token, 1));
    }
    let count: u16 = tail
        .parse()
        .map_err(|_| format!("invalid count '{tail}' in spec '{token}'"))?;
    if count == 0 {
        return Err(format!("count must be at least 1 in spec '{token}'"));
    }
    Ok((head, count))
}

/// Parse one side, which is either a bare client name, `<client>=docker://<ref>`,
/// or a filesystem path whose client is inferred by the caller.
fn parse_side<C>(text: &str, layer: &str) -> Result<SideSpec<C>, String>
where
    C: FromStr<Err = String>,
{
    if let Some((name, rest)) = text.split_once('=') {
        let client = C::from_str(name)?;
        let source = if let Some(image) = rest.strip_prefix("docker://") {
            if image.is_empty() {
                return Err(format!("empty image reference in {layer} spec '{text}'"));
            }
            Source::Image(image.to_string())
        } else if let Some(path) = rest.strip_prefix("path://") {
            if path.is_empty() {
                return Err(format!("empty path in {layer} spec '{text}'"));
            }
            Source::Project(PathBuf::from(path))
        } else {
            return Err(format!(
                "expected docker:// or path:// after '=' in {layer} spec '{text}'"
            ));
        };
        return Ok(SideSpec { client, source });
    }

    // A bare path cannot be resolved to a layer on its own: `./reth` could be
    // an EL and `./lighthouse` a CL, and devnetr would have to build the tree
    // before it could tell. Requiring the name keeps parsing pure.
    if text.starts_with('.') || text.starts_with('/') || text.starts_with('~') {
        return Err(format!(
            "path-based {layer} specs need an explicit client name, e.g. \
             `reth=path://{text}` (got '{text}')"
        ));
    }

    Ok(SideSpec {
        client: C::from_str(text)?,
        source: Source::Registered,
    })
}

impl FromStr for PairSpec {
    type Err = String;

    fn from_str(token: &str) -> Result<Self, Self::Err> {
        let token = token.trim();
        if token.is_empty() {
            return Err("empty spec token".to_string());
        }
        let (body, count) = split_count(token)?;

        // Split on the LAST `+`, so an image ref containing `+` (rare but legal
        // in a tag) on the EL side does not break the join.
        let Some((el_text, cl_text)) = body.rsplit_once('+') else {
            return Err(format!(
                "spec '{token}' must name both layers as <el>+<cl>, e.g. geth+lighthouse"
            ));
        };
        if el_text.is_empty() || cl_text.is_empty() {
            return Err(format!("spec '{token}' has an empty side"));
        }

        Ok(PairSpec {
            el: parse_side::<ElClient>(el_text, "execution")?,
            cl: parse_side::<ClClient>(cl_text, "consensus")?,
            count,
        })
    }
}

/// Parse a whole devnet spec (several tokens).
pub fn parse_specs<I, S>(tokens: I) -> Result<Vec<PairSpec>, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let specs: Vec<PairSpec> = tokens
        .into_iter()
        .map(|t| PairSpec::from_str(t.as_ref()))
        .collect::<Result<_, _>>()?;
    if specs.is_empty() {
        return Err("a devnet needs at least one <el>+<cl> spec token".to_string());
    }
    Ok(specs)
}

/// Total node count across all tokens.
pub fn total_nodes(specs: &[PairSpec]) -> u32 {
    specs.iter().map(|s| u32::from(s.count)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bare_pair() {
        let s: PairSpec = "geth+lighthouse".parse().unwrap();
        assert_eq!(s.el.client, ElClient::Geth);
        assert_eq!(s.cl.client, ClClient::Lighthouse);
        assert_eq!(s.count, 1);
        assert_eq!(s.el.source, Source::Registered);
    }

    #[test]
    fn parses_count() {
        let s: PairSpec = "reth+prysm:4".parse().unwrap();
        assert_eq!(s.count, 4);
        assert_eq!(s.base_name(), "reth_prysm");
    }

    #[test]
    fn hyphenated_client_names_survive() {
        let s: PairSpec = "nimbus-eth1+nimbus-eth2:2".parse().unwrap();
        assert_eq!(s.el.client, ElClient::NimbusEth1);
        assert_eq!(s.cl.client, ClClient::NimbusEth2);
        assert_eq!(s.count, 2);
    }

    #[test]
    fn image_tag_is_not_mistaken_for_a_count() {
        let s: PairSpec = "nethermind=docker://ethpandaops/nethermind:glamsterdam-devnet-7+teku"
            .parse()
            .unwrap();
        assert_eq!(s.count, 1);
        assert_eq!(
            s.el.source,
            Source::Image("ethpandaops/nethermind:glamsterdam-devnet-7".into())
        );
        assert_eq!(s.el.source.runtime(), Some(Runtime::Docker));
    }

    #[test]
    fn image_on_cl_side_with_count() {
        let s: PairSpec = "geth+teku=docker://ethpandaops/teku:glamsterdam-devnet-7:3"
            .parse()
            .unwrap();
        assert_eq!(s.count, 3);
        assert_eq!(
            s.cl.source,
            Source::Image("ethpandaops/teku:glamsterdam-devnet-7".into())
        );
    }

    #[test]
    fn project_paths_need_a_client_name() {
        let s: PairSpec = "reth=path://../execution/reth+lighthouse".parse().unwrap();
        assert_eq!(s.el.source, Source::Project("../execution/reth".into()));

        let err = "./execution/reth+lighthouse"
            .parse::<PairSpec>()
            .unwrap_err();
        assert!(err.contains("explicit client name"), "{err}");
    }

    #[test]
    fn rejects_single_layer_and_junk() {
        assert!("geth".parse::<PairSpec>().is_err());
        assert!("geth+".parse::<PairSpec>().is_err());
        assert!("+lighthouse".parse::<PairSpec>().is_err());
        assert!("geth+notaclient".parse::<PairSpec>().is_err());
        assert!("lighthouse+geth".parse::<PairSpec>().is_err());
        assert!("geth+lighthouse:0".parse::<PairSpec>().is_err());
    }

    #[test]
    fn counts_total_nodes() {
        let specs = parse_specs(["geth+lighthouse:2", "reth+prysm:3", "besu+teku"]).unwrap();
        assert_eq!(total_nodes(&specs), 6);
        assert!(parse_specs(Vec::<String>::new()).is_err());
    }

    #[test]
    fn display_roundtrips() {
        for token in ["geth+lighthouse", "reth+prysm:4"] {
            let s: PairSpec = token.parse().unwrap();
            assert_eq!(s.to_string(), token);
        }
    }
}
