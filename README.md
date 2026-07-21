# devnetr (`dn`)

Run mainnet-Ethereum devnets directly from client binaries, so a locally
compiled patched client can be dropped into a running network without building
a container image first. The sibling of [`lean-manager`][lm] for the beacon
chain rather than lean Ethereum.

[lm]: https://github.com/zemse/lean-manager

## Why

Nothing else does this. Lighthouse's own `scripts/local_testnet/` shells out to
Kurtosis and builds a Docker image first (~12 minutes before a single slot).
`ethereum/local-testnet` is deprecated. Hive is container-only. Every existing
path makes "test my patched reth against five other clients" an image-rebuild
loop.

## Status

Early. The parts that exist are the ones a devnet is planned from:

- **13 client adapters** (7 EL, 6 CL) producing real argv, with the flag
  dialects taken from `ethpandaops/ethereum-package`'s per-client launchers.
- **Spec parsing and resolution**, including worktree client detection, per-side
  flags, port allocation, chain config, and node planning.
- **Supervision**: building clients from source, spawning and reaping
  processes with per-process logs, peer discovery, and chain observation.

Startup is two-phase by necessity. Bootnodes cannot be known in advance, since
an enode embeds the node's public key, so devnetr brings up one node with no
bootnodes, reads its enode and ENR back over `admin_nodeInfo` and
`/eth/v1/node/identity`, then starts the rest pointing at it.

## Usage

```sh
dn clients                       # what devnetr knows and how it runs it
dn doctor --fix                  # go install the genesis toolchain
dn plan lighthouse:reth:2 prysm:geth --argv
```

Spec tokens are `<consensus>:<execution>[:<count>]`. Consensus comes first,
matching how the devnets name their own nodes (`lighthouse-nethermind-1`).

```sh
dn plan lighthouse:reth                          # one node
dn plan lighthouse:geth:2                        # two of them
dn plan ../lighthouse-worktree:../geth-worktree:2  # worktrees, client detected
dn plan "lighthouse[--target-peers 3]:reth[--full]"  # per-side flags
dn plan nimbus-eth2:nethermind=docker://ethpandaops/nethermind:glamsterdam-devnet-7
```

A path on either side is detected by inspecting the tree, so a worktree does
not need to say which client it holds. An already-built tree runs its binary; an
unbuilt one is built first.

Flags in `[...]` are appended verbatim to that process's argv. They go to the
beacon node rather than the validator client, since those are different CLIs.

A trailing `:<n>` is only read as a count when it is all digits, so image tags
survive intact.

## Runtimes

Per-client defaults follow the toolchain, and mix freely in one devnet:

| runtime | clients |
| --- | --- |
| host binary | geth, reth, erigon, ethrex, lighthouse, prysm, grandine, lodestar |
| docker image | besu, teku (JVM), nethermind (.NET), nimbus-eth1, nimbus-eth2 (Nim) |

The moment any process in a node is containerised, that node binds `0.0.0.0`
and advertises a routable address instead of loopback, because a container
cannot reach the host's `127.0.0.1`.

## Genesis

Two modes:

- **local** (default) — fresh chain, own validators, isolated.
- **`--from-devnet glamsterdam-devnet-7`** — pull the published ethpandaops
  bundle and reproduce a real devnet's exact chain config.

`lcli new-testnet` was removed from lighthouse, so devnetr cannot lean on the
lighthouse tree it already builds. Instead it uses the same three Go programs
`ethpandaops/ethereum-genesis-generator` wraps — its Dockerfile is a `go
install` of these plus a shell entrypoint, so devnetr installs them directly and
skips the container:

| tool | role |
| --- | --- |
| `ethpandaops/eth-beacon-genesis` | builds `genesis.ssz` |
| `protolambda/eth2-val-tools` | validator keystores from a mnemonic |
| `go-ethereum-hdwallet/geth-hdwallet` | prefunded EL accounts |

`dn doctor --fix` installs them into `$DN_HOME/tools`.

## Layout

State lives under `~/.devnetr` (override with `DN_HOME`), mirroring lean-manager's
`LM_HOME`.

```
crates/dn-core       types, spec grammar, port layout, chain config, contexts
crates/dn-adapters   per-client detection, build commands, argv
crates/dn-genesis    EL genesis rendering, JWT, toolchain bootstrap
bin/dn               CLI
```

## Tests

```sh
cargo test
```

The adapter suite is the load-bearing part: it asserts every client wires its
data dir, JWT secret, engine endpoint and p2p port, never emits an empty flag,
never binds two listeners to one port, and drops validator keys on follower
nodes.
