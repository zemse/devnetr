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
- **Spec parsing**, port allocation, chain config, and node planning.
- **Genesis scaffolding**: EL genesis rendering, JWT secrets, and the external
  toolchain bootstrap.

Not yet built: the daemon, the supervisor, the runtimes, and the TUI. `dn plan`
prints what would run; nothing launches a process yet.

## Usage

```sh
dn clients                       # what devnetr knows and how it runs it
dn doctor --fix                  # go install the genesis toolchain
dn plan geth+lighthouse:2 reth+prysm --argv
```

Spec tokens are `<el>+<cl>[:<count>]`. `+` joins the layers rather than `-`,
because client names themselves contain hyphens (`nimbus-eth1`).

```sh
dn plan reth+lighthouse:3
dn plan nethermind=docker://ethpandaops/nethermind:glamsterdam-devnet-7+teku
dn plan reth=path://../execution/reth+prysm
```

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
