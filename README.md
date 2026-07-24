# devnetr

Run Ethereum devnets straight from local client binaries, so a patched client
you just compiled can join a network without building a container image first.
Sibling of [`lean-manager`][lm], for the beacon chain rather than lean Ethereum.

![devnetr dashboard](https://raw.githubusercontent.com/zemse/devnetr/main/assets/dashboard.png)

[lm]: https://github.com/zemse/lean-manager

## Why

Nothing else does this. Lighthouse's own `scripts/local_testnet/` shells out to
Kurtosis and builds a Docker image first, roughly 12 minutes before a single
slot. `ethereum/local-testnet` is deprecated, Hive is container only. Every
existing path turns "test my patched reth against five other clients" into an
image rebuild loop.

## Install

```sh
cargo install devnetr
devnetr doctor --fix        # installs the genesis toolchain into $DN_HOME/tools
```

Nothing starts until `doctor` is happy. Client builds are large, so check free
disk first and point `CARGO_TARGET_DIR` elsewhere if the volume is tight.

## Usage

```sh
devnetr lighthouse:reth          # build, generate genesis, start, watch
devnetr                          # open the dashboard on whatever is running
devnetr ls                       # devnets the daemon is running
devnetr stop / devnetr rm        # stop, or stop and delete the directory
devnetr clients                  # what devnetr knows and how it runs it
devnetr plan lighthouse:reth:2 prysm:geth --argv
```

Spec tokens are `<consensus>:<execution>[:<count>]`. Consensus comes first,
matching how the devnets name their own nodes (`lighthouse-nethermind-1`).

```sh
devnetr lighthouse:reth                                # one node
devnetr lighthouse:geth:2                              # two of them
devnetr ../lighthouse-worktree:../geth-worktree:2      # worktrees, client detected
devnetr "lighthouse[--target-peers 3]:reth[--full]"    # per-side flags
```

A path on either side is identified by inspecting the tree, so a worktree does
not have to say which client it holds. An already built tree runs its binary, an
unbuilt one gets built first. Flags in `[...]` are appended verbatim to that
process's argv, and go to the beacon node rather than the validator client since
those are separate CLIs. A trailing `:<n>` counts as a node count only when it is
all digits, so image tags survive intact.

## The daemon

A devnet outlives the command that started it. `up` builds, writes genesis,
hands the plan to a daemon and exits, and the daemon owns the client processes.
Closing the dashboard or the terminal leaves the chain running.

One daemon per `DN_HOME`, on a unix socket, started on demand:

```sh
devnetr daemon start | status | stop | restart
```

Every connection begins with a handshake. A protocol version mismatch refuses
the connection, a build mismatch only warns, because refusing would mean a
rebuild of devnetr locks you out of a devnet that is running fine. `devnetr
version` and `devnetr daemon status` print both identities, which is the fastest
way to spot a stale `~/.cargo/bin/devnetr` shadowing a fresh build.

Since the daemon keeps its state in memory, `daemon restart` stops every devnet
it owns.

## Dashboard

`devnetr tui` attaches to a running devnet, `--demo` renders the layout without
one. Screens: a dora-style overview (chain, forks, recent epochs and slots), a
node table, and a node detail view that tails that node's cl, el or vc log.

## Genesis

Two modes:

- **local** (default), a fresh chain with its own validators, isolated.
- **`--from-devnet glamsterdam-devnet-7`** on `plan`, which pulls the published
  ethpandaops bundle and reproduces a real devnet's chain config exactly.

`lcli new-testnet` was removed from lighthouse, so devnetr cannot lean on the
lighthouse tree it already builds. It uses the same three Go programs that
`ethpandaops/ethereum-genesis-generator` wraps. That image's Dockerfile is a `go
install` of these plus a shell entrypoint, so devnetr installs them directly and
skips the container:

| tool | role |
| --- | --- |
| `ethpandaops/eth-beacon-genesis` | builds `genesis.ssz` |
| `protolambda/eth2-val-tools` | validator keystores from a mnemonic |
| `go-ethereum-hdwallet/geth-hdwallet` | prefunded EL accounts |

Gloas and Amsterdam activate at epoch 1 rather than genesis. A genesis with
Amsterdam already active is one geth and erigon derive different hashes for, so
the chain never starts.

Bootnodes cannot be known ahead of time, since an enode embeds the node's public
key. Startup is therefore two phase: one node comes up with no bootnodes, its
enode and ENR are read back over `admin_nodeInfo` and `/eth/v1/node/identity`,
then the rest start pointing at it.

## Clients

13 adapters, with the flag dialects taken from `ethpandaops/ethereum-package`'s
per-client launchers.

| runtime | clients |
| --- | --- |
| host binary | geth, reth, erigon, ethrex, lighthouse, prysm, grandine, lodestar |
| container | besu, nethermind, teku, nimbus-eth1, nimbus-eth2 |

The container runtime is **not implemented yet**, so the five clients in that row
are rejected up front, before any build, even when their source tree is checked
out. Once it lands, any node with a containerised process will bind `0.0.0.0`
and advertise a routable address instead of loopback, because a container cannot
reach the host's `127.0.0.1`.

## Layout

State lives under `~/.devnetr`, override with `DN_HOME`:

```
tools/            genesis binaries, plus a pinned pnpm under node/
run/              daemon.sock, daemon.log
devnets/<name>/   genesis, config, keys, logs, per-node data dirs
```

One devnet is one deletable tree. Ports are laid out per node index from 30000
in strides of 20, so two devnets cannot run at once.

The source is one crate, one module per stage:

```
src/core       types, spec grammar, port layout, chain config, contexts
src/adapters   per-client detection, build commands, argv
src/genesis    EL genesis rendering, JWT, toolchain bootstrap
src/daemon     supervision, bootnode discovery, chain observation
src/tui        dashboard
src/main.rs    CLI
```

## Tests

```sh
cargo test
```

The adapter suite is the load-bearing part. It asserts that every client wires
its data dir, JWT secret, engine endpoint and p2p port, never emits an empty
flag, never binds two listeners to one port, and drops validator keys on
follower nodes.

## Known gaps

- No container runtime, so five clients cannot start.
- The daemon holds devnets in memory, so `daemon restart` stops all of them and
  leaves the directories behind.
- `kill -9` on the daemon orphans clients still holding their ports. A normal
  `daemon stop` does not.

`TASKS.md` holds the backlog.
