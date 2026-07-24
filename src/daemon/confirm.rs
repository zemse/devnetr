//! Watching the fast confirmation rule.
//!
//! The confirmation rule can declare a block canonical roughly a slot after it
//! is proposed, long before finality, by checking that enough of the slot's
//! committee has voted for it that no competing chain can win under an assumed
//! adversarial fraction. On a devnet it is the earliest available answer to
//! "did that block stick", which is exactly the question being asked while
//! watching a chain that may be broken.
//!
//! Beacon nodes publish it as a server-sent event rather than something
//! pollable, so this is the one thing devnetr subscribes to instead of asking
//! for. lighthouse and lodestar both emit the `fast_confirmation` topic;
//! grandine, prysm and teku do not, and a node that does not know the topic
//! simply never sends anything, which reads as "no confirmations" and is
//! exactly the right degradation.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Slot of a confirmed block, to the slot the confirmation arrived in.
pub type Confirmations = Arc<Mutex<HashMap<u64, u64>>>;

/// A background subscription to one node's confirmation stream.
pub struct ConfirmationWatcher {
    confirmations: Confirmations,
    stop: Arc<AtomicBool>,
}

impl ConfirmationWatcher {
    /// Subscribe to `beacon_url`, reconnecting until stopped.
    pub fn spawn(beacon_url: String) -> ConfirmationWatcher {
        let confirmations: Confirmations = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let (sink, flag) = (Arc::clone(&confirmations), Arc::clone(&stop));
        std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                // Any exit from the stream is a reconnect, not a failure: a
                // restarted node, a client that never had the topic, and a
                // dropped connection are indistinguishable from here and all
                // three want the same patient retry.
                if let Err(e) = stream(&beacon_url, &sink, &flag) {
                    tracing::debug!("confirmation stream for {beacon_url} ended: {e:#}");
                }
                for _ in 0..RECONNECT_DELAY.as_secs() {
                    if flag.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });

        ConfirmationWatcher {
            confirmations,
            stop,
        }
    }

    /// The slot a block was confirmed at, if it has been.
    pub fn confirmed_at(&self, slot: u64) -> Option<u64> {
        self.confirmations.lock().unwrap().get(&slot).copied()
    }

    /// How many confirmations have been seen, for reporting that the stream is
    /// working at all.
    pub fn len(&self) -> usize {
        self.confirmations.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Drop for ConfirmationWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// How long to wait before re-subscribing after the stream ends.
const RECONNECT_DELAY: Duration = Duration::from_secs(5);

/// Long enough that an idle stream is not mistaken for a dead one. A devnet
/// slot is twelve seconds, so nothing legitimate is quiet for an hour, and the
/// reconnect loop makes an expiry harmless anyway.
const STREAM_TIMEOUT: Duration = Duration::from_secs(3_600);

/// Read one subscription to completion.
fn stream(beacon_url: &str, sink: &Confirmations, stop: &AtomicBool) -> anyhow::Result<()> {
    let url = format!(
        "{}/eth/v1/events?topics=fast_confirmation",
        beacon_url.trim_end_matches('/')
    );
    let response = reqwest::blocking::Client::builder()
        .timeout(STREAM_TIMEOUT)
        .build()?
        .get(&url)
        .header("accept", "text/event-stream")
        .send()?;

    if !response.status().is_success() {
        anyhow::bail!("{url} returned {}", response.status());
    }

    for line in BufReader::new(response).lines() {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let line = line?;
        // Server-sent events are `field: value` lines with blank separators.
        // Only the data carries anything; the event name is already known from
        // having subscribed to exactly one topic.
        let Some(payload) = line.strip_prefix("data:") else {
            continue;
        };
        if let Some((slot, at)) = parse(payload.trim()) {
            sink.lock().unwrap().insert(slot, at);
        }
    }
    Ok(())
}

/// Pull the confirmed slot and the slot it was confirmed in out of one event.
///
/// Numbers arrive as quoted strings per the beacon API's convention, and the
/// current slot is spelled two ways across clients, so both are accepted rather
/// than silently dropping every event from one of them.
fn parse(payload: &str) -> Option<(u64, u64)> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let number = |key: &str| -> Option<u64> {
        let field = value.get(key)?;
        field
            .as_u64()
            .or_else(|| field.as_str().and_then(|s| s.parse().ok()))
    };

    let slot = number("slot")?;
    // A confirmation without a current slot still says the block confirmed;
    // treating it as same-slot is better than discarding it.
    let at = number("current_slot")
        .or_else(|| number("currentSlot"))
        .unwrap_or(slot);
    Some((slot, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lighthouse_event_parses() {
        let event = r#"{"block":"0xabc","slot":"42","current_slot":"43"}"#;
        assert_eq!(parse(event), Some((42, 43)));
    }

    /// lodestar spells the field in camel case, and dropping its events would
    /// leave half a two-client devnet looking unconfirmed forever.
    #[test]
    fn a_lodestar_event_parses_too() {
        let event = r#"{"block":"0xabc","slot":"42","currentSlot":"42"}"#;
        assert_eq!(parse(event), Some((42, 42)));
    }

    #[test]
    fn unquoted_numbers_parse() {
        assert_eq!(parse(r#"{"slot":7,"current_slot":8}"#), Some((7, 8)));
    }

    #[test]
    fn a_confirmation_without_a_current_slot_counts_as_same_slot() {
        assert_eq!(parse(r#"{"block":"0x1","slot":"9"}"#), Some((9, 9)));
    }

    #[test]
    fn garbage_is_ignored_rather_than_panicking() {
        // The stream is remote input, so every shape of nonsense has to be
        // survivable: this runs on a background thread whose panic would take
        // the confirmation history down silently.
        assert_eq!(parse("not json"), None);
        assert_eq!(parse("{}"), None);
        assert_eq!(parse(r#"{"slot":"abc"}"#), None);
        assert_eq!(parse(r#"{"current_slot":"3"}"#), None);
        assert_eq!(parse("[]"), None);
    }

    #[test]
    fn a_watcher_with_no_node_to_talk_to_stays_empty_and_stops() {
        // Port 1 refuses instantly, so this exercises the reconnect path.
        let watcher = ConfirmationWatcher::spawn("http://127.0.0.1:1".to_string());
        assert!(watcher.is_empty());
        assert_eq!(watcher.confirmed_at(1), None);
        // Dropping sets the stop flag; the thread is detached and exits on its
        // next look at it.
        drop(watcher);
    }

    #[test]
    fn confirmations_are_readable_by_slot() {
        let watcher = ConfirmationWatcher::spawn("http://127.0.0.1:1".to_string());
        watcher.confirmations.lock().unwrap().insert(5, 6);
        assert_eq!(watcher.confirmed_at(5), Some(6));
        assert_eq!(watcher.confirmed_at(4), None);
        assert_eq!(watcher.len(), 1);
    }
}
