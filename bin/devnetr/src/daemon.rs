//! Talking to the daemon from the CLI.
//!
//! The daemon is started on demand rather than by the user. Nobody wants to
//! remember to run `devnetr daemon start` before their first devnet, and the
//! failure mode if they forget is a confusing "connection refused" rather than
//! anything actionable.

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dn_daemon::ipc::{self, Connection, Request, Response};

/// How long a command waits on the daemon before giving up.
///
/// Well above anything the daemon does with the lock held, and far below the
/// point where a user assumes the terminal has hung.
const TIMEOUT: Duration = Duration::from_secs(30);

/// How long a freshly spawned daemon gets to bind its socket.
const SPAWN_TIMEOUT: Duration = Duration::from_secs(10);

/// Connect to the daemon, starting one if none is listening.
///
/// The build check happens here, once, so no individual command has to
/// remember it. A protocol mismatch is fatal; a build mismatch is printed and
/// the command proceeds, because refusing would strand a devnet that is
/// running perfectly well over a rebuild that may not touch the wire at all.
pub fn connect() -> anyhow::Result<Connection> {
    let socket = ipc::socket_path();
    let mut conn = match Connection::connect(&socket) {
        Ok(conn) => conn,
        Err(_) => {
            spawn()?;
            wait_for_socket(&socket)?
        }
    };
    conn.set_timeout(TIMEOUT)?;

    let (_, _, verdict) = ipc::client_handshake(&mut conn)?;
    if let Some(message) = verdict.message() {
        if !verdict.is_usable() {
            anyhow::bail!("{message}");
        }
        eprintln!("warning: {message}");
    }
    Ok(conn)
}

/// Connect only if a daemon is already running.
pub fn connect_existing() -> anyhow::Result<Option<Connection>> {
    if Connection::connect(&ipc::socket_path()).is_err() {
        return Ok(None);
    }
    connect().map(Some)
}

/// Send one request and return the reply, turning a daemon-side error into a
/// local one so callers can use `?` throughout.
pub fn request(conn: &mut Connection, request: Request) -> anyhow::Result<Response> {
    conn.send(&request)?;
    match conn.recv::<Response>()? {
        Response::Error { message } => anyhow::bail!("{message}"),
        other => Ok(other),
    }
}

/// One request on a fresh connection.
pub fn ask(request_: Request) -> anyhow::Result<Response> {
    request(&mut connect()?, request_)
}

/// Start a daemon, detached from this process.
///
/// `process_group(0)` is the load-bearing part. Without it the daemon stays in
/// the CLI's process group and a ctrl-c in the terminal that happened to start
/// it takes down every devnet it owns, which is exactly the coupling the
/// daemon exists to remove.
fn spawn() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let run_dir = dn_core::paths::home().join("run");
    std::fs::create_dir_all(&run_dir)?;

    let log_path = run_dir.join("daemon.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;

    Command::new(&exe)
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0)
        .spawn()
        .map_err(|e| anyhow::anyhow!("failed to start the daemon ({}): {e}", exe.display()))?;
    Ok(())
}

/// Wait for a just-spawned daemon to bind.
fn wait_for_socket(socket: &Path) -> anyhow::Result<Connection> {
    let deadline = Instant::now() + SPAWN_TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(conn) = Connection::connect(socket) {
            return Ok(conn);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    anyhow::bail!(
        "started a daemon but it never listened on {}; see {}",
        socket.display(),
        dn_core::paths::home().join("run/daemon.log").display()
    )
}

/// Ask a running daemon to exit. Quiet if there is none.
///
/// Waits for the socket to stop answering before returning. The reply to
/// `Shutdown` only means the devnets are stopped; the daemon is still unwinding
/// for a moment after, and a `restart` that spawns during that window connects
/// to a process on its way out and dies with a broken pipe.
pub fn shutdown() -> anyhow::Result<bool> {
    let Some(mut conn) = connect_existing()? else {
        return Ok(false);
    };
    // Not fire-and-forget: the reply is the confirmation the ports are free.
    request(&mut conn, Request::Shutdown)?;
    drop(conn);

    let deadline = Instant::now() + SPAWN_TIMEOUT;
    while Instant::now() < deadline {
        if Connection::connect(&ipc::socket_path()).is_err() {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    anyhow::bail!("the daemon acknowledged the shutdown but is still listening")
}

/// Print what the daemon is, or say that there is none.
pub fn status() -> anyhow::Result<()> {
    let socket = ipc::socket_path();
    let Ok(mut conn) = Connection::connect(&socket) else {
        println!("no daemon is running ({})", socket.display());
        return Ok(());
    };
    conn.set_timeout(TIMEOUT)?;

    let (build, started_at, verdict) = ipc::client_handshake(&mut conn)?;
    let now = dn_daemon::observe::now_secs();

    println!("daemon   {}", build.describe());
    println!("socket   {}", socket.display());
    println!(
        "uptime   {} (since {})",
        dn_core::build_info::format_age(started_at, now).trim_end_matches(" ago"),
        dn_core::build_info::format_utc(started_at)
    );
    println!("exe      {}", build.exe.display());

    match verdict.message() {
        Some(message) => println!("\n{message}"),
        None => println!("cli      same build"),
    }

    if verdict.is_usable() {
        if let Response::List { devnets } = request(&mut conn, Request::List)? {
            println!();
            if devnets.is_empty() {
                println!("no devnets");
            }
            for d in devnets {
                println!(
                    "{:<16} {} node(s)  {}  up {}",
                    d.name,
                    d.nodes,
                    if d.running { "running" } else { "degraded" },
                    dn_core::build_info::format_age(d.started_at, now).trim_end_matches(" ago"),
                );
            }
        }
    }
    std::io::stdout().flush()?;
    Ok(())
}
