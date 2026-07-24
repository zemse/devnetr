//! How the CLI and the daemon talk.
//!
//! A unix socket at `$DN_HOME/run/daemon.sock` rather than a TCP port. Three
//! reasons, in order of how much they matter here: there is no port to collide
//! with the 30000 block the clients already occupy, access is controlled by
//! ordinary file permissions instead of by whoever can reach a loopback port,
//! and the path is scoped by `DN_HOME`, so two `DN_HOME`s get two independent
//! daemons without either knowing the other exists.
//!
//! The framing is one JSON object per line. Not the most compact choice, but a
//! stuck daemon can be interrogated with `nc -U`, which has already been worth
//! more than the bytes it costs.
//!
//! # The handshake
//!
//! Every connection opens with [`Request::Hello`] and is answered with
//! [`Response::Hello`] before anything else is sent. Both sides check, so a
//! stale CLI cannot drive a fresh daemon any more than the reverse. What each
//! side does about a mismatch is decided in [`crate::core::build_info`]: the
//! protocol version can close the connection, the build identity only warns.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::core::{BuildInfo, DevnetSnapshot, PROTOCOL_VERSION};

/// Re-exported because it lives in `dn-core` now: it is plain serde data, and
/// the TUI reads it as well as the daemon and the CLI. Callers that already say
/// `crate::daemon::ipc::DevnetSummary` keep working.
pub use crate::core::DevnetSummary;

/// The socket the daemon listens on, under the active `DN_HOME`.
pub fn socket_path() -> PathBuf {
    crate::core::paths::home().join("run/daemon.sock")
}

/// Where the daemon records its pid, beside the socket.
///
/// A socket file outlives the process that made it, so its presence proves
/// nothing. The pid is what distinguishes a live daemon from the leftovers of
/// one that was killed.
pub fn pid_path() -> PathBuf {
    crate::core::paths::home().join("run/daemon.pid")
}

/// What the CLI asks of the daemon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    /// Always first on a connection.
    Hello {
        protocol: u32,
        build: Box<BuildInfo>,
    },
    /// What the daemon is and how long it has been up.
    Status,
    /// Every devnet the daemon knows about.
    List,
    /// Take ownership of a planned devnet and start it.
    ///
    /// The plan arrives finished. The CLI has already resolved the specs,
    /// built the clients and written genesis, because all three want a
    /// terminal and none of them want to be streamed over a socket.
    Start {
        name: String,
        /// Port band the plan was built against, so the daemon can refuse a
        /// second devnet aiming at the same ports.
        band: u16,
        chain: Box<crate::core::ChainConfig>,
        /// Every node's full context, including the resolved host binary each
        /// side runs. The binaries ride on the contexts rather than a separate
        /// name-keyed map, so two nodes running the same client from different
        /// source trees launch their own binaries.
        nodes: Vec<crate::core::NodeContext>,
    },
    /// One devnet's current state.
    Snapshot { name: String },
    /// Stop a devnet's processes, keeping its directory.
    Stop { name: String },
    /// Stop a devnet and delete its directory.
    Remove { name: String },
    /// Exit, stopping every devnet first.
    Shutdown,
}

/// What the daemon answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Response {
    Hello {
        protocol: u32,
        build: Box<BuildInfo>,
        /// When the daemon started, in seconds since the unix epoch.
        started_at: u64,
    },
    Ok,
    Error {
        message: String,
    },
    List {
        devnets: Vec<DevnetSummary>,
    },
    /// Boxed because a snapshot dwarfs every other variant, and an enum is as
    /// large as its largest member.
    Snapshot {
        snapshot: Box<DevnetSnapshot>,
    },
}

/// A framed connection to the other side.
pub struct Connection {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Connection {
    /// Wrap an accepted or dialled stream.
    pub fn new(stream: UnixStream) -> std::io::Result<Connection> {
        Ok(Connection {
            reader: BufReader::new(stream.try_clone()?),
            writer: stream,
        })
    }

    /// Dial a daemon.
    pub fn connect(path: &Path) -> std::io::Result<Connection> {
        Connection::new(UnixStream::connect(path)?)
    }

    /// Apply a read and write timeout, so a wedged peer cannot hang a command
    /// forever. The daemon deliberately does not set one on its side: a client
    /// that connects and says nothing costs a thread, not a devnet.
    pub fn set_timeout(&mut self, timeout: std::time::Duration) -> std::io::Result<()> {
        self.writer.set_read_timeout(Some(timeout))?;
        self.writer.set_write_timeout(Some(timeout))?;
        self.reader.get_ref().set_read_timeout(Some(timeout))
    }

    /// Write one message, newline terminated.
    pub fn send<T: Serialize>(&mut self, message: &T) -> anyhow::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        // A message containing a raw newline would desynchronise the stream for
        // every message after it, so this is worth asserting rather than
        // trusting serde_json to keep never emitting one.
        debug_assert!(!line.contains(&b'\n'), "framing requires newline-free JSON");
        line.push(b'\n');
        self.writer.write_all(&line)?;
        self.writer.flush()?;
        Ok(())
    }

    /// Read one message.
    pub fn recv<T: DeserializeOwned>(&mut self) -> anyhow::Result<T> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            anyhow::bail!("the connection closed before a reply arrived");
        }
        Ok(serde_json::from_str(&line)?)
    }
}

/// The client half of the handshake.
///
/// Returns what the daemon said about itself and how compatible it is. The
/// caller decides what to do about it, because a warning and a refusal read
/// very differently at a terminal and only the caller knows which command is
/// being run.
pub fn client_handshake(
    conn: &mut Connection,
) -> anyhow::Result<(BuildInfo, u64, crate::core::Compatibility)> {
    conn.send(&Request::Hello {
        protocol: PROTOCOL_VERSION,
        build: Box::new(BuildInfo::current()),
    })?;

    match conn.recv::<Response>()? {
        Response::Hello {
            protocol,
            build,
            started_at,
        } => {
            let verdict = crate::core::build_info::check(protocol, &build);
            Ok((*build, started_at, verdict))
        }
        Response::Error { message } => {
            anyhow::bail!("the daemon refused the connection: {message}")
        }
        other => anyhow::bail!("expected a hello from the daemon, got {other:?}"),
    }
}

/// The daemon's side of the handshake.
///
/// The daemon answers with its own identity whatever the verdict, so the client
/// can always render a useful message, and only then decides whether to keep
/// serving the connection.
///
/// `build` is the identity the daemon captured when it started, and must not be
/// recomputed here. Calling [`BuildInfo::current`] at handshake time would stat
/// whatever is at that path *now*, so a daemon would silently start claiming to
/// be whatever binary last replaced it and every mismatch would go unreported.
/// That is not hypothetical: it is what this function did until a rebuild
/// against a live daemon produced no warning at all.
pub fn server_hello(build: &BuildInfo, started_at: u64) -> Response {
    Response::Hello {
        protocol: PROTOCOL_VERSION,
        build: Box::new(build.clone()),
        started_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Connection, Connection) {
        let (a, b) = UnixStream::pair().unwrap();
        (Connection::new(a).unwrap(), Connection::new(b).unwrap())
    }

    #[test]
    fn a_message_survives_the_round_trip() {
        let (mut client, mut server) = pair();
        client
            .send(&Request::Snapshot { name: "t1".into() })
            .unwrap();
        assert_eq!(
            server.recv::<Request>().unwrap(),
            Request::Snapshot { name: "t1".into() }
        );
    }

    #[test]
    fn messages_stay_in_order_and_do_not_run_together() {
        // The whole framing rests on one object per line, so two messages
        // written back to back must come back as two, not one or three.
        let (mut client, mut server) = pair();
        client.send(&Request::Status).unwrap();
        client.send(&Request::List).unwrap();
        client.send(&Request::Shutdown).unwrap();

        assert_eq!(server.recv::<Request>().unwrap(), Request::Status);
        assert_eq!(server.recv::<Request>().unwrap(), Request::List);
        assert_eq!(server.recv::<Request>().unwrap(), Request::Shutdown);
    }

    #[test]
    fn a_closed_peer_is_an_error_not_a_hang() {
        let (client, mut server) = pair();
        drop(client);
        let err = server.recv::<Request>().unwrap_err().to_string();
        assert!(err.contains("closed"), "{err}");
    }

    #[test]
    fn a_matching_daemon_handshakes_cleanly() {
        let (mut client, mut server) = pair();
        let daemon = std::thread::spawn(move || {
            let hello: Request = server.recv().unwrap();
            assert!(matches!(hello, Request::Hello { .. }));
            server
                .send(&server_hello(&BuildInfo::current(), 1_784_000_000))
                .unwrap();
        });

        let (build, started_at, verdict) = client_handshake(&mut client).unwrap();
        daemon.join().unwrap();

        assert_eq!(started_at, 1_784_000_000);
        assert_eq!(build, BuildInfo::current());
        assert_eq!(verdict, crate::core::Compatibility::Ok);
        assert!(verdict.is_usable());
    }

    #[test]
    fn a_daemon_speaking_another_protocol_is_reported_as_unusable() {
        let (mut client, mut server) = pair();
        let daemon = std::thread::spawn(move || {
            let _: Request = server.recv().unwrap();
            server
                .send(&Response::Hello {
                    protocol: PROTOCOL_VERSION + 7,
                    build: Box::new(BuildInfo::current()),
                    started_at: 0,
                })
                .unwrap();
        });

        let (_, _, verdict) = client_handshake(&mut client).unwrap();
        daemon.join().unwrap();
        assert!(!verdict.is_usable(), "{verdict:?}");
    }

    /// A rebuilt daemon still serves, because refusing would strand a running
    /// devnet over a change that may not touch the wire at all.
    #[test]
    fn a_daemon_from_another_build_still_connects() {
        let (mut client, mut server) = pair();
        let daemon = std::thread::spawn(move || {
            let _: Request = server.recv().unwrap();
            let mut build = BuildInfo::current();
            build.exe_len += 1;
            build.exe_modified += 60;
            server
                .send(&Response::Hello {
                    protocol: PROTOCOL_VERSION,
                    build: Box::new(build),
                    started_at: 0,
                })
                .unwrap();
        });

        let (_, _, verdict) = client_handshake(&mut client).unwrap();
        daemon.join().unwrap();
        assert!(verdict.is_usable());
        assert!(verdict.message().unwrap().contains("different build"));
    }

    #[test]
    fn the_daemon_can_refuse_before_saying_hello() {
        let (mut client, mut server) = pair();
        let daemon = std::thread::spawn(move || {
            let _: Request = server.recv().unwrap();
            server
                .send(&Response::Error {
                    message: "shutting down".into(),
                })
                .unwrap();
        });

        let err = client_handshake(&mut client).unwrap_err().to_string();
        daemon.join().unwrap();
        assert!(err.contains("shutting down"), "{err}");
    }

    #[test]
    fn a_snapshot_reply_frames_on_one_line() {
        // Snapshots are the largest thing on the wire and the likeliest to
        // break line framing if anything ever pretty-prints them.
        let (mut client, mut server) = pair();
        let snapshot = crate::core::DevnetSnapshot {
            name: "t1".into(),
            ..crate::daemon::observe::chain_wide(
                &crate::core::ChainConfig::default(),
                "t1",
                0,
                0,
                vec![],
            )
        };
        server
            .send(&Response::Snapshot {
                snapshot: Box::new(snapshot.clone()),
            })
            .unwrap();

        match client.recv::<Response>().unwrap() {
            Response::Snapshot { snapshot: got } => assert_eq!(got.name, snapshot.name),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_socket_lives_under_dn_home() {
        let socket = socket_path();
        assert!(socket.starts_with(crate::core::paths::home()), "{socket:?}");
        assert_eq!(socket.parent(), pid_path().parent());
    }
}
