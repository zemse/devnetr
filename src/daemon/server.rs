//! The daemon process.
//!
//! One daemon per `DN_HOME`, owning every devnet under it. It exists because
//! the CLI is the parent of every client process, so the moment the CLI exits
//! the devnet dies with it. That forced `--no-tui` to end in `thread::park()`,
//! left a terminal pinned per devnet, and meant a `SIGKILL` skipped the
//! supervisor's `Drop` and orphaned clients still holding their ports.
//!
//! # What the daemon does and does not do
//!
//! It owns processes, not builds. Resolving specs, compiling clients and
//! generating genesis all stay in the CLI, where the terminal is: a cargo build
//! is minutes of output that belongs on the screen the user is looking at, not
//! forwarded frame by frame over a socket. The CLI hands over a finished plan
//! and the daemon spawns and supervises it.

use std::collections::HashMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::core::{ChainConfig, NodeContext};

use crate::daemon::devnet::Devnet;
use crate::daemon::ipc::{self, DevnetSummary, Request, Response};

/// Everything the daemon is holding.
pub struct Daemon {
    /// When this daemon started, in seconds since the unix epoch.
    started_at: u64,
    /// Captured once, at startup.
    ///
    /// Deliberately not recomputed per handshake. The whole point is to report
    /// the binary this process is *running*, which stops being the binary at
    /// that path the moment someone rebuilds.
    build: crate::core::BuildInfo,
    devnets: Mutex<HashMap<String, Devnet>>,
    /// Names with a start in flight.
    ///
    /// Starting happens outside the devnets lock, since it takes seconds and
    /// holding the map would stall every `ls` for the duration. That leaves a
    /// window where two `up`s for the same name both see it absent and both
    /// spawn clients onto the same ports, so the name is reserved here first.
    starting: Mutex<std::collections::HashSet<String>>,
    /// Set by a `Shutdown` request; the accept loop reads it between
    /// connections.
    stopping: AtomicBool,
}

impl Daemon {
    pub fn new() -> Daemon {
        Daemon {
            started_at: crate::daemon::observe::now_secs(),
            build: crate::core::BuildInfo::current(),
            devnets: Mutex::new(HashMap::new()),
            starting: Mutex::new(std::collections::HashSet::new()),
            stopping: AtomicBool::new(false),
        }
    }

    /// Handle one request.
    ///
    /// Every error becomes a [`Response::Error`] rather than propagating, so a
    /// bad request costs the caller a message and not the daemon's other
    /// devnets.
    pub fn handle(&self, request: Request) -> Response {
        match self.try_handle(request) {
            Ok(response) => response,
            Err(e) => Response::Error {
                message: format!("{e:#}"),
            },
        }
    }

    fn try_handle(&self, request: Request) -> anyhow::Result<Response> {
        match request {
            // Already answered during the handshake. A second one is a client
            // bug, not something to act on.
            Request::Hello { .. } => Ok(ipc::server_hello(&self.build, self.started_at)),

            Request::Status => Ok(Response::List {
                devnets: self.summaries(),
            }),

            Request::List => Ok(Response::List {
                devnets: self.summaries(),
            }),

            Request::Start {
                name,
                band,
                chain,
                nodes,
            } => {
                self.start(&name, band, *chain, &nodes)?;
                Ok(Response::Ok)
            }

            Request::Snapshot { name } => {
                let mut devnets = self.devnets.lock().unwrap();
                let devnet = devnets
                    .get_mut(&name)
                    .ok_or_else(|| anyhow::anyhow!("no devnet named '{name}' is running"))?;
                Ok(Response::Snapshot {
                    snapshot: Box::new(crate::daemon::devnet::snapshot(devnet)),
                })
            }

            Request::Stop { name } => {
                self.stop(&name)?;
                Ok(Response::Ok)
            }

            Request::Remove { name } => {
                // Stopping first is not optional: deleting the directory out
                // from under a running client produces a page of IO errors and
                // leaves the process alive holding its ports anyway.
                self.stop(&name).ok();
                let dir = crate::core::paths::devnet_dir(&name);
                if dir.exists() {
                    std::fs::remove_dir_all(&dir)?;
                }
                Ok(Response::Ok)
            }

            Request::Shutdown => {
                self.stop_all();
                self.stopping.store(true, Ordering::SeqCst);
                Ok(Response::Ok)
            }
        }
    }

    fn summaries(&self) -> Vec<DevnetSummary> {
        let mut devnets = self.devnets.lock().unwrap();
        let mut out: Vec<DevnetSummary> = devnets
            .values_mut()
            .map(|d| {
                for node in d.nodes.iter_mut() {
                    node.poll();
                }
                DevnetSummary {
                    name: d.name.clone(),
                    band: d.band,
                    nodes: d.nodes.len(),
                    running: crate::daemon::supervisor::all_running(&d.nodes),
                    started_at: d.started_at,
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Take ownership of a planned devnet and start it.
    fn start(
        &self,
        name: &str,
        band: u16,
        chain: ChainConfig,
        nodes: &[NodeContext],
    ) -> anyhow::Result<()> {
        // Reserve the name before releasing either lock, so a second `up` for
        // the same name loses here rather than halfway through binding ports.
        {
            let devnets = self.devnets.lock().unwrap();
            let mut starting = self.starting.lock().unwrap();
            if devnets.contains_key(name) {
                anyhow::bail!("devnet '{name}' is already running");
            }
            // The CLI picks the band from a `List` and then spends minutes
            // building before it gets here, so another devnet can take the band
            // in between. Checked under the same lock as the name: the ports
            // are already baked into every context by now, and the alternative
            // is a client failing to bind with no clue which devnet took it.
            if let Some(other) = devnets.values().find(|d| d.band == band) {
                anyhow::bail!(
                    "devnet '{name}' was planned for port band {band}, which devnet '{}' \
                     is using; `devnetr up` again to replan against a free one",
                    other.name
                );
            }
            if !starting.insert(name.to_string()) {
                anyhow::bail!("devnet '{name}' is already starting");
            }
        }
        // Released on every path out of this function, including the error one,
        // or a failed start would block the name until the daemon restarted.
        let _reservation = Reservation {
            daemon: self,
            name: name.to_string(),
        };

        let mut devnet = Devnet {
            name: name.to_string(),
            band,
            chain: chain.clone(),
            artifacts: crate::daemon::devnet::artifacts_in(
                &crate::core::paths::devnet_dir(name),
                chain.chain_id,
            ),
            nodes: Vec::new(),
            started_at: crate::daemon::observe::now_secs(),
            confirmations: None,
            epochs: std::collections::BTreeMap::new(),
            slots: Vec::new(),
        };

        // Started outside the lock: this takes seconds, and holding the map
        // would stall every `ls` and every TUI refresh for the duration.
        crate::daemon::devnet::start(&mut devnet, nodes)?;

        self.devnets
            .lock()
            .unwrap()
            .insert(name.to_string(), devnet);
        Ok(())
    }

    fn stop(&self, name: &str) -> anyhow::Result<()> {
        let mut devnet = self
            .devnets
            .lock()
            .unwrap()
            .remove(name)
            .ok_or_else(|| anyhow::anyhow!("no devnet named '{name}' is running"))?;
        for node in devnet.nodes.iter_mut() {
            node.stop();
        }
        Ok(())
    }

    /// Stop every devnet, for shutdown.
    pub fn stop_all(&self) {
        let mut devnets = self.devnets.lock().unwrap();
        for devnet in devnets.values_mut() {
            for node in devnet.nodes.iter_mut() {
                node.stop();
            }
        }
        devnets.clear();
    }

    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    pub fn started_at(&self) -> u64 {
        self.started_at
    }
}

impl Default for Daemon {
    fn default() -> Daemon {
        Daemon::new()
    }
}

/// Holds a devnet name reserved for the length of a start.
struct Reservation<'a> {
    daemon: &'a Daemon,
    name: String,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.daemon.starting.lock().unwrap().remove(&self.name);
    }
}

/// Serve one connection to completion.
///
/// The handshake comes first and is answered whatever the verdict, so a client
/// on the wrong protocol gets told what the daemon speaks instead of watching
/// the socket close on it. Only after that does a mismatch end the connection.
pub fn serve_connection(daemon: &Daemon, stream: UnixStream) -> anyhow::Result<()> {
    let mut conn = ipc::Connection::new(stream)?;

    let hello: Request = conn.recv()?;
    let Request::Hello { protocol, build } = hello else {
        conn.send(&Response::Error {
            message: "the first message on a connection must be a hello".to_string(),
        })?;
        return Ok(());
    };

    conn.send(&ipc::server_hello(&daemon.build, daemon.started_at))?;
    if !crate::core::build_info::check(protocol, &build).is_usable() {
        return Ok(());
    }

    loop {
        let request: Request = match conn.recv() {
            Ok(r) => r,
            // A client that hangs up mid-conversation is ordinary: the CLI
            // exits as soon as it has its answer.
            Err(_) => return Ok(()),
        };
        let response = daemon.handle(request);
        conn.send(&response)?;

        // The accept loop is parked in `accept()` and cannot see the flag on
        // its own. Waking it after the reply is flushed, rather than inside the
        // handler, keeps the daemon alive long enough for the client to read
        // the acknowledgement it is waiting on.
        if daemon.is_stopping() {
            UnixStream::connect(ipc::socket_path()).ok();
            return Ok(());
        }
    }
}

/// Bind the socket, replacing any leftover from a daemon that was killed.
///
/// A unix socket file outlives the process that made it, so a stale one would
/// make every future bind fail with `Address already in use`. Only remove it
/// once nothing answers on it, or a second daemon would silently steal a
/// working one's socket.
pub fn bind(path: &Path) -> anyhow::Result<UnixListener> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            anyhow::bail!(
                "a daemon is already listening on {}; `devnetr daemon stop` first",
                path.display()
            );
        }
        std::fs::remove_file(path)?;
    }
    Ok(UnixListener::bind(path)?)
}

/// Accept connections until a `Shutdown` request arrives.
///
/// The socket file is removed on the way out. A unix socket outlives its
/// listener, so leaving it behind means the next `connect` succeeds at the
/// filesystem layer and then fails mid-handshake, which reads as a broken pipe
/// rather than as "there is no daemon".
pub fn run(daemon: Arc<Daemon>, listener: UnixListener) -> anyhow::Result<()> {
    // Written here rather than at spawn time so it records the pid of the
    // process that actually owns the socket. It is what lets `daemon stop`
    // reach a daemon it cannot hold a conversation with: a protocol the CLI
    // does not speak ends the connection during the handshake, and until this
    // existed the advice printed on that failure was `devnetr daemon restart`,
    // which failed the same way. The one command whose whole purpose is
    // replacing an incompatible daemon could not.
    std::fs::write(ipc::pid_path(), std::process::id().to_string()).ok();

    for stream in listener.incoming() {
        if daemon.is_stopping() {
            break;
        }
        let Ok(stream) = stream else { continue };
        let handler = Arc::clone(&daemon);
        // Detached, emphatically. Joining here looks harmless because most
        // connections are one command long, but the dashboard holds a single
        // connection open for its entire life and issues a request per frame.
        // Joining meant an attached TUI locked out every other command until
        // it was closed: `devnetr ls` just sat there and eventually timed out.
        // Shared state is behind a mutex, so concurrent handlers are fine.
        std::thread::spawn(move || {
            if let Err(e) = serve_connection(&handler, stream) {
                tracing::warn!("connection failed: {e:#}");
            }
        });
    }
    daemon.stop_all();
    // Dropped first, so nothing can connect between unlinking and closing.
    drop(listener);
    std::fs::remove_file(ipc::socket_path()).ok();
    std::fs::remove_file(ipc::pid_path()).ok();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_devnet_is_an_error_not_a_panic() {
        let daemon = Daemon::new();
        for request in [
            Request::Snapshot {
                name: "nope".into(),
            },
            Request::Stop {
                name: "nope".into(),
            },
        ] {
            match daemon.handle(request) {
                Response::Error { message } => assert!(message.contains("nope"), "{message}"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_fresh_daemon_is_running_nothing() {
        let daemon = Daemon::new();
        match daemon.handle(Request::List) {
            Response::List { devnets } => assert!(devnets.is_empty()),
            other => panic!("{other:?}"),
        }
        assert!(!daemon.is_stopping());
    }

    #[test]
    fn shutdown_sets_the_flag_the_accept_loop_reads() {
        let daemon = Daemon::new();
        assert_eq!(daemon.handle(Request::Shutdown), Response::Ok);
        assert!(daemon.is_stopping());
    }

    /// Removing a devnet the daemon is not running still has to delete the
    /// directory, since that is the whole point of `devnetr rm` after a crash.
    #[test]
    fn removing_a_devnet_that_is_not_running_still_deletes_it() {
        let dir = crate::core::paths::devnet_dir("dn-server-test-rm");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("genesis.json"), "{}").unwrap();

        let daemon = Daemon::new();
        assert_eq!(
            daemon.handle(Request::Remove {
                name: "dn-server-test-rm".into()
            }),
            Response::Ok
        );
        assert!(!dir.exists(), "{dir:?} survived");
    }

    /// The daemon must report the binary it is running, not whatever is at
    /// that path when the handshake happens.
    ///
    /// This regressed once and was invisible in every test: `server_hello`
    /// called `BuildInfo::current()`, which re-stats the executable, so a
    /// daemon started before a rebuild happily claimed to be the new binary
    /// and no mismatch was ever reported. Rebuilding against a live daemon is
    /// the single most likely way to hit a stale daemon, so this is the one
    /// case that has to work.
    #[test]
    fn the_daemon_reports_the_build_it_started_with() {
        let mut daemon = Daemon::new();
        let at_startup = daemon.build.clone();

        // Stand in for the executable being replaced underneath it.
        daemon.build.exe_len += 4096;
        daemon.build.exe_modified += 300;

        match daemon.handle(Request::Hello {
            protocol: crate::core::PROTOCOL_VERSION,
            build: Box::new(crate::core::BuildInfo::current()),
        }) {
            Response::Hello { build, .. } => {
                assert_ne!(*build, at_startup, "the handshake re-read the binary");
                assert_eq!(*build, daemon.build);
                assert!(!build.same_build_as(&at_startup));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_connection_must_say_hello_before_anything_else() {
        let (client, server) = UnixStream::pair().unwrap();
        let daemon = Daemon::new();
        let handler = std::thread::spawn(move || {
            serve_connection(&daemon, server).unwrap();
        });

        let mut conn = ipc::Connection::new(client).unwrap();
        conn.send(&Request::List).unwrap();
        match conn.recv::<Response>().unwrap() {
            Response::Error { message } => assert!(message.contains("hello"), "{message}"),
            other => panic!("{other:?}"),
        }
        handler.join().unwrap();
    }

    #[test]
    fn a_handshake_is_answered_and_the_connection_stays_open() {
        let (client, server) = UnixStream::pair().unwrap();
        let daemon = Daemon::new();
        let started = daemon.started_at();
        let handler = std::thread::spawn(move || {
            serve_connection(&daemon, server).unwrap();
        });

        let mut conn = ipc::Connection::new(client).unwrap();
        let (_, their_start, verdict) = ipc::client_handshake(&mut conn).unwrap();
        assert_eq!(their_start, started);
        assert_eq!(verdict, crate::core::Compatibility::Ok);

        // The point of the handshake is that the conversation continues.
        conn.send(&Request::List).unwrap();
        assert!(matches!(
            conn.recv::<Response>().unwrap(),
            Response::List { .. }
        ));

        drop(conn);
        handler.join().unwrap();
    }

    /// The daemon still identifies itself to a client it will not serve, or the
    /// client has nothing to print but "connection closed".
    #[test]
    fn a_wrong_protocol_client_is_told_what_the_daemon_speaks() {
        let (client, server) = UnixStream::pair().unwrap();
        let daemon = Daemon::new();
        let handler = std::thread::spawn(move || {
            serve_connection(&daemon, server).unwrap();
        });

        let mut conn = ipc::Connection::new(client).unwrap();
        conn.send(&Request::Hello {
            protocol: crate::core::PROTOCOL_VERSION + 5,
            build: Box::new(crate::core::BuildInfo::current()),
        })
        .unwrap();

        match conn.recv::<Response>().unwrap() {
            Response::Hello { protocol, .. } => {
                assert_eq!(protocol, crate::core::PROTOCOL_VERSION)
            }
            other => panic!("{other:?}"),
        }
        // ...and then it is dropped.
        assert!(conn.recv::<Response>().is_err());
        handler.join().unwrap();
    }

    #[test]
    fn binding_twice_is_refused_rather_than_stealing_the_socket() {
        let dir = std::env::temp_dir().join(format!("dn-bind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("daemon.sock");

        let first = bind(&path).unwrap();
        let err = bind(&path).unwrap_err().to_string();
        assert!(err.contains("already listening"), "{err}");

        // Once the listener is gone the socket file is stale, and the next
        // daemon must be able to take it over.
        //
        // Retried rather than asserted on the first attempt: a closed unix
        // listener keeps accepting connections for a few milliseconds on macOS,
        // so `bind` still sees someone answering and refuses. That is the same
        // race `daemon::shutdown` polls through before it returns, and asserting
        // once here failed about half the runs.
        drop(first);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut result = bind(&path);
        while result.is_err() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            result = bind(&path);
        }
        assert!(
            result.is_ok(),
            "a stale socket must not block a restart: {:?}",
            result.err()
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
