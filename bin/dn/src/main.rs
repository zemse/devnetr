//! `dn` — devnetr, a devnet runner for mainnet-Ethereum clients.

use clap::{Parser, Subcommand};

use dn_core::{paths, ChainConfig, DevnetArtifacts, UpstreamDevnet};

mod plan;

#[derive(Parser)]
#[command(
    name = "dn",
    version,
    about = "Run Ethereum devnets from local client binaries"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show the nodes, ports and argv a devnet spec would produce.
    Plan {
        /// Spec tokens, e.g. `lighthouse:reth:2 prysm:geth`.
        specs: Vec<String>,
        /// Devnet name, used for paths.
        #[arg(long, default_value = "t1")]
        name: String,
        /// Reproduce a published devnet's chain config instead of a fresh one.
        #[arg(long)]
        from_devnet: Option<String>,
        /// Print each process's full argv.
        #[arg(long)]
        argv: bool,
    },
    /// List the clients devnetr knows and how it would run them.
    Clients,
    /// Check that the external genesis toolchain is installed.
    Doctor {
        /// Install anything missing.
        #[arg(long)]
        fix: bool,
    },
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Plan {
            specs,
            name,
            from_devnet,
            argv,
        } => cmd_plan(&specs, &name, from_devnet.as_deref(), argv),
        Command::Clients => cmd_clients(),
        Command::Doctor { fix } => cmd_doctor(fix),
    }
}

fn cmd_plan(
    specs: &[String],
    name: &str,
    from_devnet: Option<&str>,
    show_argv: bool,
) -> anyhow::Result<()> {
    let specs = dn_core::parse_specs(specs).map_err(|e| anyhow::anyhow!(e))?;
    let workspace = std::env::current_dir()
        .ok()
        .and_then(|d| dn_adapters::Workspace::discover(&d));
    let resolved = dn_adapters::resolve_all(&specs, workspace.as_ref(), false)?;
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
    let artifacts = DevnetArtifacts {
        el_genesis: dir.join("genesis.json"),
        el_genesis_besu: Some(dir.join("besu.json")),
        el_genesis_chainspec: Some(dir.join("chainspec.json")),
        cl_config: dir.join("config.yaml"),
        cl_genesis_ssz: dir.join("genesis.ssz"),
        jwt_secret: dir.join("jwtsecret"),
        validators_dir: dir.join("validators"),
        deposit_contract_block: 0,
        chain_id: cfg.chain_id,
        dir,
    };

    let nodes = plan::plan(name, &resolved, &cfg, artifacts)?;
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

    if missing.is_empty() {
        println!("\ngenesis toolchain ready");
        return Ok(());
    }
    if !fix {
        println!(
            "\n{} tool(s) missing; run `dn doctor --fix` to `go install` them into {}",
            missing.len(),
            paths::tools_dir().display()
        );
        return Ok(());
    }

    let installed = dn_genesis::tools::install_missing()?;
    println!("\ninstalled {} tool(s)", installed.len());
    Ok(())
}
