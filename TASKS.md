# devnetr backlog

## Done

- [x] Verify all 13 client repos against the GitHub API, catching the
      `hyperledger/besu` -> `besu-eth/besu` and `prysmaticlabs/prysm` ->
      `OffchainLabs/prysm` renames.
- [x] Clone every client at its `glamsterdam-devnet-7` branch.
- [x] `dn-core`: client types, `<cl>:<el>[:n]` spec grammar with worktree paths
      and per-side flags, port layout, chain config reconciling the CL Gloas
      epoch with the EL Amsterdam timestamp, node contexts, snapshot types.
- [x] `dn-adapters`: 7 EL + 6 CL adapters producing argv, grounded in
      `ethpandaops/ethereum-package` launchers, plus worktree client detection.
- [x] `dn-genesis`: EL genesis with the six system-contract predeploys, CL
      `config.yaml`, besu and nethermind dialects, JWT, validator keystores,
      `genesis.ssz`, and `--from-devnet` fetch.
- [x] `dn-daemon`: building from source, supervised processes with per-process
      logs, bootnode discovery, chain observation.
- [x] `dn-tui`: dora-style overview, node table and node detail.
- [x] `devnetr` CLI: bare invocation builds, generates genesis, starts, watches.

- [x] **First working devnet.** `devnetr lighthouse:geth` finalized epoch 4 at
      slot 212, with the execution chain at block 212, so both layers advanced
      in lockstep from genesis. This was the acceptance test.
- [x] `cargo test -p dn-genesis -- --ignored` against the real Go tools.
- [x] **Two nodes, two client pairs.** `devnetr lighthouse:reth lodestar:geth`
      peered via bootnode discovery, both beacon nodes on the same head root,
      reth and geth both following it. Finalized epoch 2.
- [x] **Every host client started at least once**: lighthouse, lodestar, prysm
      and grandine on the consensus side; geth, reth, erigon and ethrex on the
      execution side.
- [x] **The Gloas/Amsterdam fork transition**, which nothing reached before,
      since the fork used to be scheduled at genesis where the chain could not
      start. Crossing it exposed the missing EIP-8282 builder predeploys.
- [x] **All three spec forms in one devnet.** `lighthouse:geth:2`,
      `../consensus/grandine:../execution/ethrex` and
      `prysm[--min-sync-peers 0]:erigon` together: four nodes, six clients, all
      four beacon nodes on the same head root, all four execution clients at
      the same height.

- [x] **The daemon.** One per `DN_HOME` on a unix socket, owning every devnet
      under it, so `up` returns in about four seconds and the chain keeps
      running. Brought `ls`, `stop`, `rm` and `daemon start|status|stop|restart`
      with it, and `tui` can finally attach to a running devnet.
- [x] **A build handshake on every connection.** Protocol version refuses,
      build identity warns. Caught a real stale daemon where both sides
      reported the same git sha.
- [x] **The TUI against a live devnet**, which had only ever run in `--demo`.
      Doing so found three things demo mode could never show: every node
      reported zero validators, both history tables were always empty, and an
      attached dashboard locked out every other command.
- [x] **Slots and epochs tables**, with proposers attributed to nodes.
- [x] **A dashboard that survives having no devnet.** Bare `devnetr` prints help
      when nothing is running, watches the one devnet that is whatever it is
      called, and offers a picker for several. `devnetr tui` always opens, and
      its empty state keeps polling, so a devnet started elsewhere appears on
      its own. A header on every screen carries the devnet, its port band and
      whether the daemon is answering, and the node detail screen tails that
      node's cl, el or vc log.

## Next

- [ ] Docker runtime, which unblocks besu, teku, nethermind and both nimbus
      clients. Rejected up front today.
- [ ] **Ports are fixed by node index, not by devnet**, so two devnets cannot
      run at once: the second silently loses the race to bind. The daemon is
      now the single place that knows what is running, so it should own the
      allocation.
- [ ] **Reap orphans on daemon startup.** The daemon owning the processes
      fixes this going forward, but a `kill -9` of the daemon itself still
      leaves clients holding ports. Record pids per devnet and sweep at start.
- [ ] A `logs` command, `restart`, and binary swap on a running node. The
      dashboard tails a log now, but only the selected node's, and only while
      its detail screen is open.
- [ ] **The daemon forgets devnets when it exits.** State is in memory only, so
      a restart stops everything and the directories are left behind. Persist
      enough to re-adopt them.

## Known gaps

- **Neither history table scrolls.** The epochs table holds 32 epochs and the
  slots table 64 slots, but both are drawn in whatever space the window leaves,
  so an 80x24 terminal sees seven rows of each and no way to reach the rest.
- **Container advertise address is `host.docker.internal`**, a hostname, and
  devp2p enode URLs want an IP. Mixed host/container devnets will not peer.
- **`ProcessSnapshot` carries no exit code**, so a crashed process shows as
  `crashed` with a restart count and no status. The log tail beside it usually
  says why, but the snapshot itself does not.
- **`SlotRow::proposer` names the node, not the validator**, so the slots table
  says which node missed but not which of its validators.
- **`chainspec.json` EIP lists are a snapshot** of devnet-7's published file. A
  newly scheduled EIP has to be added by hand.
- **Numeric image tags are ambiguous** with the `:<count>` suffix.
- Nim clients have no local build path; both nimbus repos were cloned without
  submodules since they are container-only for now.
- **reth is built without its `jit` feature.** The default set needs a system
  LLVM matching revmc, which is not a reasonable thing to require. Anyone
  benchmarking the JIT has to build reth by hand.
- **Two reth nodes in one devnet collide on discv5.** reth ignores the discv5
  UDP port devnetr assigns and defaults to 30303, so the second reth dies at
  startup with an `AddrInUse` on the discovery socket. `crates/dn-adapters/src/el/reth.rs`
  needs to pass the assigned discovery port. Workaround for now: use geth, or a
  single reth.
- **lodestar needs node and a pinned pnpm**, which `doctor --fix` installs
  under `$DN_HOME/tools/node` rather than touching the machine's pnpm.
- **geth and erigon derive different genesis hashes** from the same
  `genesis.json` when Amsterdam is active at genesis: erigon puts the EIP-7928
  block access list hash in the genesis header and geth does not. Worked around
  by defaulting the fork to epoch 1, but one of them is wrong and it is worth
  reporting upstream.
- **teku's keystore layout is untested.** The planner hands it `keys/` and
  `secrets/`, the nested lighthouse layout. grandine turned out to want the flat
  `teku-keys` form, so teku probably does too, but teku cannot start yet.
- **devnetr does not dedupe flags against its own.** Passing a flag in `[...]`
  that an adapter already sets appends a second copy.
- **Slot history starts when the daemon first snapshots it**, so a devnet left
  running with nothing attached has a gap until something asks.
- **Participation is the proposal rate**, not attestation participation, which
  needs aggregates devnetr does not fetch.
- **A build mismatch warns on every command** until the daemon is restarted,
  and there is no way to silence it short of restarting.
