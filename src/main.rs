//! `devnetr` — run Ethereum devnets from local client binaries.

use clap::{CommandFactory, Parser, Subcommand};

use devnetr::core::{paths, ChainConfig, UpstreamDevnet};

mod daemon_cmd;

#[derive(Parser)]
#[command(
    name = "devnetr",
    version,
    about = "Run Ethereum devnets from local client binaries",
    // Bare `devnetr <specs>` starts a devnet; bare `devnetr` opens the TUI.
    args_conflicts_with_subcommands = true
)]
struct Cli {
    /// Spec tokens, e.g. `lighthouse:reth lighthouse:geth:2`.
    specs: Vec<String>,

    /// Devnet name.
    #[arg(long, short)]
    name: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

/// The devnet a command works on when nothing says otherwise.
const DEFAULT_NAME: &str = "t1";

/// What `-n` meant, with the default filled in.
fn or_default(name: &Option<String>) -> &str {
    name.as_deref().unwrap_or(DEFAULT_NAME)
}

#[derive(Subcommand)]
enum Command {
    /// Show the nodes, ports and argv a spec would produce, without starting.
    Plan {
        /// Spec tokens, e.g. `lighthouse:reth lighthouse:geth:2`.
        specs: Vec<String>,
        /// Devnet name.
        #[arg(long, short)]
        name: Option<String>,
        /// Reproduce a published devnet's chain config instead of a fresh one.
        #[arg(long)]
        from_devnet: Option<String>,
        /// Print each process's full argv.
        #[arg(long)]
        argv: bool,
    },
    /// Start a devnet and watch it in the dashboard.
    Up {
        /// Spec tokens, e.g. `lighthouse:reth lighthouse:geth:2`.
        specs: Vec<String>,
        /// Devnet name.
        #[arg(long, short)]
        name: Option<String>,
        /// Start without opening the dashboard.
        #[arg(long)]
        no_tui: bool,
        /// Rebuild every client even if a binary already exists.
        #[arg(long)]
        rebuild: bool,
    },
    /// Open the dashboard.
    Tui {
        /// Devnet name. Without it the dashboard picks, or lists what is running.
        #[arg(long, short)]
        name: Option<String>,
        /// Render a sample devnet, for looking at the layout without running one.
        #[arg(long)]
        demo: bool,
    },
    /// List the clients devnetr knows and how it would run them.
    Clients,
    /// Check the external genesis toolchain.
    Doctor {
        /// Install anything missing.
        #[arg(long)]
        fix: bool,
    },
    /// Show which build of devnetr this is.
    Version,
    /// List the devnets the daemon is running.
    Ls,
    /// Stop a devnet, keeping its directory.
    Stop {
        /// Devnet name.
        #[arg(long, short)]
        name: Option<String>,
    },
    /// Stop a devnet and delete its directory.
    Rm {
        /// Devnet name.
        #[arg(long, short)]
        name: Option<String>,
    },
    /// Inspect or control the daemon.
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
}

#[derive(Subcommand)]
enum DaemonAction {
    /// Start one if none is running.
    Start,
    /// What the daemon is and what it is running.
    Status,
    /// Stop the daemon and every devnet it owns.
    Stop,
    /// Stop and start again, to pick up a new build.
    Restart,
    /// Run the daemon in the foreground. Spawned by devnetr, not typed.
    #[command(hide = true)]
    Run,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        None if cli.specs.is_empty() => cmd_bare(&cli.name),
        None => cmd_up(&cli.specs, or_default(&cli.name), false, false),
        Some(Command::Up {
            specs,
            name,
            no_tui,
            rebuild,
        }) => cmd_up(&specs, or_default(&name), no_tui, rebuild),
        Some(Command::Plan {
            specs,
            name,
            from_devnet,
            argv,
        }) => cmd_plan(&specs, or_default(&name), from_devnet.as_deref(), argv),
        Some(Command::Tui { name, demo }) => cmd_tui(demo, &name),
        Some(Command::Clients) => cmd_clients(),
        Some(Command::Doctor { fix }) => cmd_doctor(fix),
        Some(Command::Version) => cmd_version(),
        Some(Command::Ls) => cmd_ls(),
        Some(Command::Stop { name }) => cmd_stop(or_default(&name)),
        Some(Command::Rm { name }) => cmd_rm(or_default(&name)),
        Some(Command::Daemon { action }) => cmd_daemon(action),
    }
}

/// Print this build's identity.
///
/// The point of showing the executable and its mtime is the stale-binary trap:
/// `cargo install` writes to `~/.cargo/bin` while `cargo build` writes to
/// `target/`, so it is easy to fix something, rerun, and hit the old code with
/// nothing on screen to suggest why. This is also exactly what a daemon reports
/// over the wire, so the two can be compared by eye.
fn cmd_version() -> anyhow::Result<()> {
    let info = devnetr::core::BuildInfo::current();
    println!("devnetr  {}", info.version);
    println!(
        "commit   {}{}",
        info.git_sha,
        if info.git_dirty { " (dirty)" } else { "" }
    );
    println!("protocol {}", devnetr::core::PROTOCOL_VERSION);
    println!("exe      {}", info.exe.display());
    println!(
        "built    {} ({}, {} bytes)",
        devnetr::core::build_info::format_utc(info.exe_modified),
        devnetr::core::build_info::format_age(
            info.exe_modified,
            devnetr::daemon::observe::now_secs()
        ),
        info.exe_len
    );
    Ok(())
}

/// Resolve spec tokens against the sibling client checkouts.
fn resolve(
    specs: &[String],
    rebuild: bool,
) -> anyhow::Result<Vec<devnetr::adapters::ResolvedPair>> {
    let parsed = devnetr::core::parse_specs(specs).map_err(|e| anyhow::anyhow!(e))?;
    let workspace = std::env::current_dir()
        .ok()
        .and_then(|d| devnetr::adapters::Workspace::discover(&d));
    devnetr::adapters::resolve_all(&parsed, workspace.as_ref(), rebuild)
}

/// The devnets the daemon is running.
///
/// No daemon means no devnets rather than an error: nothing can be running
/// without one, and both callers here would only have to spell that out again.
fn running_devnets() -> anyhow::Result<Vec<devnetr::core::DevnetSummary>> {
    let Some(mut conn) = daemon_cmd::connect_existing()? else {
        return Ok(Vec::new());
    };
    let devnetr::daemon::Response::List { devnets } =
        daemon_cmd::request(&mut conn, devnetr::daemon::Request::List)?
    else {
        anyhow::bail!("expected a devnet list from the daemon");
    };
    Ok(devnets)
}

/// The lowest port band no running devnet is using.
///
/// Asked of the daemon rather than tracked locally, because the daemon is the
/// only thing that knows what is actually up. With no daemon running there is
/// nothing to collide with, so band 0 keeps the common single-devnet case on
/// the ports it has always used.
///
/// This is advisory. Minutes of client builds happen between here and `Start`,
/// so the daemon checks again under its own lock before it commits.
fn free_band() -> anyhow::Result<u16> {
    let taken: std::collections::HashSet<u16> = running_devnets()?.iter().map(|d| d.band).collect();
    (0..devnetr::core::NodePorts::bands())
        .find(|b| !taken.contains(b))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "all {} port bands are in use; stop a devnet first",
                devnetr::core::NodePorts::bands()
            )
        })
}

fn cmd_up(specs: &[String], name: &str, no_tui: bool, rebuild: bool) -> anyhow::Result<()> {
    let missing = devnetr::genesis::tools::missing();
    if !missing.is_empty() {
        anyhow::bail!(
            "the genesis toolchain is not installed ({} missing); run `devnetr doctor --fix`",
            missing.len()
        );
    }

    let pairs = resolve(specs, rebuild)?;
    let base = ChainConfig::default();
    let band = free_band()?;

    // Building and genesis stay here rather than crossing to the daemon. A
    // cold client build is minutes of compiler output that belongs on the
    // screen the user is watching, not forwarded frame by frame over a socket.
    let (devnet, planned) = devnetr::daemon::devnet::create(name, band, &pairs, &base, false)?;

    eprintln!(
        "starting {} node(s), genesis at {}",
        planned.len(),
        devnet.chain.genesis_time
    );

    // From here the daemon owns the processes, so they outlive this command.
    let nodes: Vec<devnetr::core::NodeContext> = planned.iter().map(|p| p.ctx.clone()).collect();
    let mut conn = daemon_cmd::connect()?;
    daemon_cmd::request(
        &mut conn,
        devnetr::daemon::Request::Start {
            name: name.to_string(),
            band,
            chain: Box::new(devnet.chain.clone()),
            nodes: nodes.clone(),
        },
    )?;

    for ctx in &nodes {
        println!("{}  {}", ctx.node_id, ctx.beacon_url());
    }

    if no_tui {
        println!("\ndevnet '{name}' is up; `devnetr stop -n {name}` to stop it");
        return Ok(());
    }
    watch(devnetr::tui::Start::Devnet(name.to_string()))
}

/// Bare `devnetr`, with no specs and no subcommand.
///
/// With nothing running there is nothing to render and nothing was asked for,
/// so the only useful thing to put on screen is how to start something. Anything
/// else opens the dashboard: one devnet is watched directly whatever it is
/// called, several are offered as a choice.
fn cmd_bare(name: &Option<String>) -> anyhow::Result<()> {
    if let Some(name) = name {
        return watch(devnetr::tui::Start::Devnet(name.clone()));
    }
    let devnets = running_devnets()?;
    if devnets.is_empty() {
        Cli::command().print_help()?;
        println!();
        return Ok(());
    }
    watch(start_on(&devnets))
}

fn cmd_tui(demo: bool, name: &Option<String>) -> anyhow::Result<()> {
    if demo {
        return devnetr::tui::run(
            devnetr::tui::Start::Devnet(devnetr::tui::demo_snapshot().name),
            demo_source,
        );
    }
    // Unlike the bare invocation this always opens the dashboard: it was asked
    // for explicitly, and with nothing running the empty state says so and
    // keeps watching for the first devnet to appear.
    match name {
        Some(name) => watch(devnetr::tui::Start::Devnet(name.clone())),
        None => watch(start_on(&running_devnets()?)),
    }
}

/// Where the dashboard should open, given what is running.
///
/// One devnet is not a choice, so it is entered rather than offered, whatever
/// it is named. Two or more is.
fn start_on(devnets: &[devnetr::core::DevnetSummary]) -> devnetr::tui::Start {
    match devnets {
        [only] => devnetr::tui::Start::Devnet(only.name.clone()),
        _ => devnetr::tui::Start::Pick,
    }
}

/// Render the devnets the daemon is running.
///
/// Every frame is a request, so closing the dashboard leaves them running. This
/// is the whole reason the daemon exists.
fn watch(start: devnetr::tui::Start) -> anyhow::Result<()> {
    let mut source = DaemonSource::default();
    devnetr::tui::run(start, move |request| source.answer(request))
}

/// `--demo` answers out of the synthetic devnet, so the dashboard can be looked
/// at with no daemon, no chain and no clients built.
fn demo_source(request: devnetr::tui::Poll) -> anyhow::Result<devnetr::tui::Polled> {
    Ok(match request {
        devnetr::tui::Poll::List => devnetr::tui::Polled::List {
            devnets: vec![devnetr::tui::demo_summary()],
            reachable: true,
        },
        devnetr::tui::Poll::Snapshot(_) => {
            devnetr::tui::Polled::Snapshot(Box::new(devnetr::tui::demo_snapshot()))
        }
        devnetr::tui::Poll::Logs { node, stream, .. } => {
            devnetr::tui::Polled::Logs(devnetr::tui::demo_logs(&node, stream))
        }
    })
}

/// The daemon, as the dashboard sees it.
///
/// The connection is held across polls rather than dialled per frame, and
/// dropped whenever a request fails so the next poll redials. The dashboard is
/// expected to be open across a daemon being started, restarted or killed, and
/// a source that kept a dead connection would report nothing but errors from
/// the first failure onwards.
#[derive(Default)]
struct DaemonSource {
    conn: Option<devnetr::daemon::Connection>,
}

impl DaemonSource {
    fn answer(&mut self, request: devnetr::tui::Poll) -> anyhow::Result<devnetr::tui::Polled> {
        let answer = self.ask(request);
        if answer.is_err() {
            self.conn = None;
        }
        answer
    }

    fn ask(&mut self, request: devnetr::tui::Poll) -> anyhow::Result<devnetr::tui::Polled> {
        // Logs are files this process can open: the daemon writes them under
        // the same DN_HOME, so putting a megabyte of client output through the
        // socket every second would buy nothing.
        if let devnetr::tui::Poll::Logs {
            devnet,
            node,
            stream,
            lines,
        } = &request
        {
            let path = paths::devnet_dir(devnet)
                .join("logs")
                .join(format!("{node}-{}.log", stream.as_str()));
            return Ok(devnetr::tui::Polled::Logs(devnetr::daemon::proc::tail(
                &path, *lines,
            )));
        }

        if self.conn.is_none() {
            self.conn = daemon_cmd::connect_existing()?;
        }
        match request {
            // No daemon is a fact rather than a failure here: there are no
            // devnets because nothing can be running. The dashboard sits on its
            // empty state and keeps asking, so a devnet started afterwards
            // still turns up.
            devnetr::tui::Poll::List => {
                let Some(conn) = self.conn.as_mut() else {
                    return Ok(devnetr::tui::Polled::List {
                        devnets: Vec::new(),
                        reachable: false,
                    });
                };
                match daemon_cmd::request(conn, devnetr::daemon::Request::List)? {
                    devnetr::daemon::Response::List { devnets } => Ok(devnetr::tui::Polled::List {
                        devnets,
                        reachable: true,
                    }),
                    other => anyhow::bail!("expected a devnet list, got {other:?}"),
                }
            }
            devnetr::tui::Poll::Snapshot(name) => {
                let Some(conn) = self.conn.as_mut() else {
                    anyhow::bail!("no daemon is running, so no devnet named '{name}' is either");
                };
                match daemon_cmd::request(conn, devnetr::daemon::Request::Snapshot { name })? {
                    devnetr::daemon::Response::Snapshot { snapshot } => {
                        Ok(devnetr::tui::Polled::Snapshot(snapshot))
                    }
                    other => anyhow::bail!("expected a snapshot, got {other:?}"),
                }
            }
            devnetr::tui::Poll::Logs { .. } => unreachable!("answered above, without a daemon"),
        }
    }
}

fn cmd_ls() -> anyhow::Result<()> {
    let Some(mut conn) = daemon_cmd::connect_existing()? else {
        println!("no daemon is running");
        return Ok(());
    };
    let devnetr::daemon::Response::List { devnets } =
        daemon_cmd::request(&mut conn, devnetr::daemon::Request::List)?
    else {
        anyhow::bail!("the daemon did not answer with a list");
    };

    if devnets.is_empty() {
        println!("no devnets are running");
        return Ok(());
    }
    let now = devnetr::daemon::observe::now_secs();
    for d in devnets {
        println!(
            "{:<16} {} node(s)  {}  up {}",
            d.name,
            d.nodes,
            if d.running { "running" } else { "degraded" },
            devnetr::core::build_info::format_age(d.started_at, now).trim_end_matches(" ago"),
        );
    }
    Ok(())
}

fn cmd_stop(name: &str) -> anyhow::Result<()> {
    daemon_cmd::ask(devnetr::daemon::Request::Stop {
        name: name.to_string(),
    })?;
    println!("stopped '{name}'");
    Ok(())
}

fn cmd_rm(name: &str) -> anyhow::Result<()> {
    daemon_cmd::ask(devnetr::daemon::Request::Remove {
        name: name.to_string(),
    })?;
    println!("removed '{name}' and {}", paths::devnet_dir(name).display());
    Ok(())
}

fn cmd_daemon(action: DaemonAction) -> anyhow::Result<()> {
    match action {
        // The daemon process itself. Not meant to be typed: `devnetr up`
        // spawns it on demand.
        DaemonAction::Run => {
            let listener = devnetr::daemon::server::bind(&devnetr::daemon::ipc::socket_path())?;
            let daemon = std::sync::Arc::new(devnetr::daemon::Daemon::new());
            eprintln!(
                "devnetr daemon {} listening on {}",
                devnetr::core::BuildInfo::current().describe(),
                devnetr::daemon::ipc::socket_path().display()
            );
            devnetr::daemon::server::run(daemon, listener)
        }
        DaemonAction::Start => {
            daemon_cmd::connect()?;
            daemon_cmd::status()
        }
        DaemonAction::Status => daemon_cmd::status(),
        DaemonAction::Stop => {
            if daemon_cmd::shutdown()? {
                println!("daemon stopped");
            } else {
                println!("no daemon was running");
            }
            Ok(())
        }
        DaemonAction::Restart => {
            if daemon_cmd::shutdown()? {
                println!("stopped the old daemon and every devnet it was running");
            }
            daemon_cmd::connect()?;
            daemon_cmd::status()
        }
    }
}

fn cmd_plan(
    specs: &[String],
    name: &str,
    from_devnet: Option<&str>,
    show_argv: bool,
) -> anyhow::Result<()> {
    let pairs = resolve(specs, false)?;
    let cfg = ChainConfig::default();

    if let Some(spec) = from_devnet {
        let upstream = UpstreamDevnet::parse(spec).map_err(|e| anyhow::anyhow!(e))?;
        println!(
            "upstream  {}#{} ({})",
            upstream.repo,
            upstream.name,
            upstream.metadata_url("config.yaml")
        );
    }

    // The same band `up` would choose, so a plan shows the ports you would
    // actually get rather than band 0's every time.
    let band = free_band()?;
    let dir = paths::devnet_dir(name);
    let nodes = devnetr::daemon::plan::plan(
        name,
        band,
        &pairs,
        &cfg,
        devnetr::daemon::devnet::artifacts_in(&dir, cfg.chain_id),
        &[],
    )?;
    println!(
        "devnet    {name}  chain {}  {} node(s)  gloas@epoch {}",
        cfg.chain_id,
        nodes.len(),
        cfg.gloas_fork_epoch
    );

    for planned in &nodes {
        let node = &planned.ctx;
        println!();
        println!("{}", node.node_id);
        println!(
            "  cl  {:<12} {}",
            node.cl.client.as_str(),
            describe(&planned.cl_exe)
        );
        println!(
            "  el  {:<12} {}",
            node.el.client.as_str(),
            describe(&planned.el_exe)
        );
        println!(
            "  rpc {}  engine {}  beacon {}",
            node.el_rpc_url(),
            node.el.ports.el_engine,
            node.beacon_url()
        );

        if show_argv {
            let el = devnetr::adapters::el_adapter(node.el.client);
            if let Some(init) = el.init_argv(&node.el) {
                println!("  el init : {}", init.join(" "));
            }
            println!("  el      : {}", el.argv(&node.el).join(" "));

            let cl = devnetr::adapters::cl_adapter(node.cl.client);
            println!("  cl      : {}", cl.beacon_argv(&node.cl).join(" "));

            if let Some(vc) = &node.vc {
                if let Some(args) = cl.validator_argv(vc) {
                    println!("  vc      : {}", args.join(" "));
                }
            }
        }
    }
    Ok(())
}

/// One-line description of where a side's executable comes from.
fn describe(exe: &devnetr::adapters::Executable) -> String {
    match exe {
        devnetr::adapters::Executable::Binary(p) => format!("binary {}", p.display()),
        devnetr::adapters::Executable::Build { dir, .. } => format!("build   {}", dir.display()),
        devnetr::adapters::Executable::Image(r) => format!("image   {r}"),
    }
}

fn cmd_clients() -> anyhow::Result<()> {
    println!(
        "{:<10} {:<13} {:<8} {:<26} IMAGE",
        "LAYER", "CLIENT", "RUNTIME", "REPO"
    );
    let rows = devnetr::core::ElClient::ALL
        .into_iter()
        .map(devnetr::core::AnyClient::El)
        .chain(
            devnetr::core::ClClient::ALL
                .into_iter()
                .map(devnetr::core::AnyClient::Cl),
        );
    for c in rows {
        println!(
            "{:<10} {:<13} {:<8} {:<26} {}",
            c.layer(),
            c,
            c.default_runtime(),
            c.upstream_repo(),
            c.image_repo()
        );
    }
    Ok(())
}

fn cmd_doctor(fix: bool) -> anyhow::Result<()> {
    let missing = devnetr::genesis::tools::missing();
    for tool in devnetr::genesis::Tool::ALL {
        let mark = if tool.is_installed() {
            "ok "
        } else {
            "MISSING"
        };
        println!("{mark:<8} {:<32} {}", tool.binary(), tool.module());
    }
    let pnpm_ok = pnpm_installed();
    println!(
        "{:<8} {:<32} {}",
        if pnpm_ok { "ok " } else { "MISSING" },
        "pnpm",
        PNPM_SPEC
    );

    if missing.is_empty() && pnpm_ok {
        println!("\ntoolchain ready");
        return Ok(());
    }
    if !fix {
        println!(
            "\n{} tool(s) missing; run `devnetr doctor --fix` to install them into {}",
            missing.len() + usize::from(!pnpm_ok),
            paths::tools_dir().display()
        );
        return Ok(());
    }

    let installed = devnetr::genesis::tools::install_missing()?;
    if !pnpm_ok {
        install_pnpm()?;
    }
    println!(
        "\ninstalled {} tool(s)",
        installed.len() + usize::from(!pnpm_ok)
    );
    Ok(())
}

/// The pnpm major lodestar's lockfile requires.
const PNPM_SPEC: &str = "pnpm@11";

fn pnpm_installed() -> bool {
    let path = paths::pnpm();
    path.is_file() || path.is_symlink()
}

/// Install pnpm under `$DN_HOME/tools`, not globally.
///
/// lodestar pins a pnpm major, and an older pnpm rejects its lockfile rather
/// than falling back, so devnetr needs a specific one. Upgrading the machine's
/// pnpm to get it would change every other project on that machine.
fn install_pnpm() -> anyhow::Result<()> {
    let prefix = paths::tools_dir().join("node");
    std::fs::create_dir_all(&prefix)?;
    let status = std::process::Command::new("npm")
        .args(["install", "--global", "--prefix"])
        .arg(&prefix)
        .arg(PNPM_SPEC)
        .status()
        .map_err(|e| anyhow::anyhow!("failed to run npm, which is needed for lodestar: {e}"))?;
    if !status.success() {
        anyhow::bail!("`npm install {PNPM_SPEC}` failed with {status}");
    }
    if !pnpm_installed() {
        anyhow::bail!(
            "npm reported success but {} is missing",
            paths::pnpm().display()
        );
    }
    Ok(())
}
