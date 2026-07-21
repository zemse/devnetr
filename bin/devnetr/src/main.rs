//! `devnetr` — run Ethereum devnets from local client binaries.

use clap::{Parser, Subcommand};

use dn_core::{paths, ChainConfig, UpstreamDevnet};

mod plan;
mod up;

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
    #[arg(long, short, global = true, default_value = "t1")]
    name: String,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Show the nodes, ports and argv a spec would produce, without starting.
    Plan {
        specs: Vec<String>,
        /// Reproduce a published devnet's chain config instead of a fresh one.
        #[arg(long)]
        from_devnet: Option<String>,
        /// Print each process's full argv.
        #[arg(long)]
        argv: bool,
    },
    /// Start a devnet and watch it in the dashboard.
    Up {
        specs: Vec<String>,
        /// Start without opening the dashboard.
        #[arg(long)]
        no_tui: bool,
        /// Rebuild every client even if a binary already exists.
        #[arg(long)]
        rebuild: bool,
    },
    /// Open the dashboard.
    Tui {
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
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        None if cli.specs.is_empty() => cmd_tui(false),
        None => cmd_up(&cli.specs, &cli.name, false, false),
        Some(Command::Up {
            specs,
            no_tui,
            rebuild,
        }) => cmd_up(&specs, &cli.name, no_tui, rebuild),
        Some(Command::Plan {
            specs,
            from_devnet,
            argv,
        }) => cmd_plan(&specs, &cli.name, from_devnet.as_deref(), argv),
        Some(Command::Tui { demo }) => cmd_tui(demo),
        Some(Command::Clients) => cmd_clients(),
        Some(Command::Doctor { fix }) => cmd_doctor(fix),
        Some(Command::Version) => cmd_version(),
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
    let info = dn_core::BuildInfo::current();
    println!("devnetr  {}", info.version);
    println!(
        "commit   {}{}",
        info.git_sha,
        if info.git_dirty { " (dirty)" } else { "" }
    );
    println!("protocol {}", dn_core::PROTOCOL_VERSION);
    println!("exe      {}", info.exe.display());
    println!(
        "built    {} ({}, {} bytes)",
        dn_core::build_info::format_utc(info.exe_modified),
        dn_core::build_info::format_age(info.exe_modified, dn_daemon::observe::now_secs()),
        info.exe_len
    );
    Ok(())
}

/// Resolve spec tokens against the sibling client checkouts.
fn resolve(specs: &[String], rebuild: bool) -> anyhow::Result<Vec<dn_adapters::ResolvedPair>> {
    let parsed = dn_core::parse_specs(specs).map_err(|e| anyhow::anyhow!(e))?;
    let workspace = std::env::current_dir()
        .ok()
        .and_then(|d| dn_adapters::Workspace::discover(&d));
    dn_adapters::resolve_all(&parsed, workspace.as_ref(), rebuild)
}

fn cmd_up(specs: &[String], name: &str, no_tui: bool, rebuild: bool) -> anyhow::Result<()> {
    let missing = dn_genesis::tools::missing();
    if !missing.is_empty() {
        anyhow::bail!(
            "the genesis toolchain is not installed ({} missing); run `devnetr doctor --fix`",
            missing.len()
        );
    }

    let pairs = resolve(specs, rebuild)?;
    let base = ChainConfig::default();

    let (mut devnet, binaries, planned) = up::create(name, &pairs, &base, false)?;

    eprintln!(
        "starting {} node(s), genesis at {}",
        planned.len(),
        devnet.chain.genesis_time
    );
    up::start(&mut devnet, &planned, &binaries)?;

    if no_tui {
        for node in &devnet.nodes {
            println!("{}  {}", node.ctx.node_id, node.ctx.beacon_url());
        }
        println!("\ndevnet '{name}' is up; ctrl-c to stop it");
        // The supervisor owns the child processes and dropping it kills them,
        // so a detached start still has to keep this process alive.
        std::thread::park();
        return Ok(());
    }

    dn_tui::run(|| Ok(up::snapshot(&mut devnet)))
}

fn cmd_tui(demo: bool) -> anyhow::Result<()> {
    if demo {
        return dn_tui::run(|| Ok(dn_tui::demo_snapshot()));
    }
    anyhow::bail!(
        "attaching to an already-running devnet needs the daemon, which is not built yet; \
         try `devnetr tui --demo` for the layout, or `devnetr <specs>` to start one"
    )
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

    let dir = paths::devnet_dir(name);
    let nodes = plan::plan(name, &pairs, &cfg, up::artifacts_in(&dir, cfg.chain_id), &[])?;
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
            let el = dn_adapters::el_adapter(node.el.client);
            if let Some(init) = el.init_argv(&node.el) {
                println!("  el init : {}", init.join(" "));
            }
            println!("  el      : {}", el.argv(&node.el).join(" "));

            let cl = dn_adapters::cl_adapter(node.cl.client);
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
fn describe(exe: &dn_adapters::Executable) -> String {
    match exe {
        dn_adapters::Executable::Binary(p) => format!("binary {}", p.display()),
        dn_adapters::Executable::Build { dir, .. } => format!("build   {}", dir.display()),
        dn_adapters::Executable::Image(r) => format!("image   {r}"),
    }
}

fn cmd_clients() -> anyhow::Result<()> {
    println!(
        "{:<10} {:<13} {:<8} {:<26} IMAGE",
        "LAYER", "CLIENT", "RUNTIME", "REPO"
    );
    let rows = dn_core::ElClient::ALL
        .into_iter()
        .map(dn_core::AnyClient::El)
        .chain(
            dn_core::ClClient::ALL
                .into_iter()
                .map(dn_core::AnyClient::Cl),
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
    let missing = dn_genesis::tools::missing();
    for tool in dn_genesis::Tool::ALL {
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

    let installed = dn_genesis::tools::install_missing()?;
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
