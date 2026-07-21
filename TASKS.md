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

## Next

- [ ] **Orphaned clients.** SIGKILL on devnetr skips the supervisor's `Drop`,
      leaving clients holding their ports so the next run cannot bind. Write
      the pids into the devnet dir and reap them on the next `up`.
- [ ] Docker runtime, which unblocks besu, teku, nethermind and both nimbus
      clients. Rejected up front today.
- [ ] **Ports are fixed by node index, not by devnet**, so two devnets cannot
      run at once: the second silently loses the race to bind. `check_alive`
      now catches it, but the port layout should be per devnet.
- [ ] Daemon socket, so `devnetr tui` can attach to an already-running devnet
      and the CLI can exit without killing the nodes.
- [ ] `logs`, `stop`, `rm`, `restart`, and binary swap on a running node.
- [ ] Populate `recent_slots` and `recent_epochs`; the TUI renders them but the
      observer leaves them empty.

## Known gaps

- **Container advertise address is `host.docker.internal`**, a hostname, and
  devp2p enode URLs want an IP. Mixed host/container devnets will not peer.
- **`ProcessSnapshot` carries no exit code or log tail**, so a crashed process
  shows as `crashed` with a restart count and no reason.
- **`SlotRow::proposer` is a node id, not a validator index**, so the slots
  table cannot say which validator missed.
- **`chainspec.json` EIP lists are a snapshot** of devnet-7's published file. A
  newly scheduled EIP has to be added by hand.
- **Numeric image tags are ambiguous** with the `:<count>` suffix.
- Nim clients have no local build path; both nimbus repos were cloned without
  submodules since they are container-only for now.
- **reth is built without its `jit` feature.** The default set needs a system
  LLVM matching revmc, which is not a reasonable thing to require. Anyone
  benchmarking the JIT has to build reth by hand.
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
