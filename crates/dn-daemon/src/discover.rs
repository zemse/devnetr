//! Learning a running node's peer address.
//!
//! Bootnodes cannot be known before the devnet starts: an enode embeds the
//! node's public key and an ENR is signed by it, and devnetr does not generate
//! either key itself. So the first node is started with no bootnodes, its
//! address is read back over its own APIs, and the rest are started pointing at
//! it.

use std::time::{Duration, Instant};

use serde_json::json;

/// How a node advertises itself on each layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeAddresses {
    /// `enode://...`, for execution-layer bootnodes.
    pub enode: String,
    /// `enr:-...`, for consensus-layer bootnodes.
    pub enr: String,
}

fn client(timeout: Duration) -> anyhow::Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .timeout(timeout)
        .build()?)
}

/// Read an execution client's enode via `admin_nodeInfo`.
///
/// This is why every EL adapter enables the `admin` RPC namespace.
pub fn el_enode(rpc_url: &str, timeout: Duration) -> anyhow::Result<String> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "admin_nodeInfo",
        "params": [],
    });
    let resp: serde_json::Value = client(timeout)?.post(rpc_url).json(&body).send()?.json()?;

    if let Some(err) = resp.get("error") {
        anyhow::bail!("admin_nodeInfo failed at {rpc_url}: {err}");
    }
    resp.pointer("/result/enode")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("no enode in admin_nodeInfo response from {rpc_url}"))
}

/// Read a beacon node's ENR from the standard identity endpoint.
pub fn cl_enr(beacon_url: &str, timeout: Duration) -> anyhow::Result<String> {
    let url = format!("{}/eth/v1/node/identity", beacon_url.trim_end_matches('/'));
    let resp: serde_json::Value = client(timeout)?.get(&url).send()?.json()?;
    resp.pointer("/data/enr")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("no enr in identity response from {url}"))
}

/// Poll both layers until each answers, or give up.
///
/// Clients take a while to open their APIs, and a devnet where the first node
/// never becomes addressable is stuck rather than slow, so the timeout has to
/// produce a clear error rather than hanging.
pub fn wait_for_addresses(
    rpc_url: &str,
    beacon_url: &str,
    overall_timeout: Duration,
) -> anyhow::Result<NodeAddresses> {
    let deadline = Instant::now() + overall_timeout;
    let poll = Duration::from_millis(500);
    let per_request = Duration::from_secs(2);

    let mut enode: Option<String> = None;
    let mut enr: Option<String> = None;
    let mut last_error = String::new();

    while Instant::now() < deadline {
        if enode.is_none() {
            match el_enode(rpc_url, per_request) {
                Ok(v) => enode = Some(v),
                Err(e) => last_error = e.to_string(),
            }
        }
        if enr.is_none() {
            match cl_enr(beacon_url, per_request) {
                Ok(v) => enr = Some(v),
                Err(e) => last_error = e.to_string(),
            }
        }
        if let (Some(enode), Some(enr)) = (&enode, &enr) {
            return Ok(NodeAddresses {
                enode: enode.clone(),
                enr: enr.clone(),
            });
        }
        std::thread::sleep(poll);
    }

    anyhow::bail!(
        "gave up waiting for the bootstrap node to become addressable after {:?} \
         (enode: {}, enr: {}); last error: {last_error}",
        overall_timeout,
        if enode.is_some() { "ok" } else { "missing" },
        if enr.is_some() { "ok" } else { "missing" },
    )
}

/// Rewrite an enode's host, since a client bound to `0.0.0.0` reports an
/// unusable address that peers cannot dial.
pub fn rewrite_enode_host(enode: &str, host: &str) -> String {
    let Some((id, hostport)) = enode.rsplit_once('@') else {
        return enode.to_string();
    };
    // Keep the port and any `?discport=` query intact.
    let rest = match hostport.split_once(':') {
        Some((_, tail)) => format!(":{tail}"),
        None => String::new(),
    };
    format!("{id}@{host}{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_only_the_host_portion_of_an_enode() {
        let enode = "enode://abc123@0.0.0.0:30000?discport=30000";
        assert_eq!(
            rewrite_enode_host(enode, "127.0.0.1"),
            "enode://abc123@127.0.0.1:30000?discport=30000"
        );
    }

    #[test]
    fn rewriting_preserves_the_node_id() {
        let enode = "enode://deadbeef@10.0.0.1:1234";
        let out = rewrite_enode_host(enode, "192.168.1.5");
        assert!(out.starts_with("enode://deadbeef@"), "{out}");
        assert!(out.ends_with(":1234"), "{out}");
    }

    #[test]
    fn a_malformed_enode_is_returned_unchanged_rather_than_mangled() {
        assert_eq!(
            rewrite_enode_host("not-an-enode", "1.2.3.4"),
            "not-an-enode"
        );
    }

    #[test]
    fn an_unreachable_node_fails_fast_instead_of_hanging() {
        // Port 1 is not listening, so this exercises the error path without a
        // real client. The overall timeout keeps the test quick.
        let err = wait_for_addresses(
            "http://127.0.0.1:1",
            "http://127.0.0.1:1",
            Duration::from_millis(600),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("gave up waiting"), "{err}");
        assert!(err.contains("missing"), "{err}");
    }
}
