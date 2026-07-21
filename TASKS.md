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

## Next

- [ ] **First working devnet.** `devnetr lighthouse:geth` reaching a finalized
      epoch greater than 0. This is the acceptance test and has never run,
      because the genesis toolchain is not installed and disk is tight.
- [ ] Run `cargo test -p dn-genesis -- --ignored` once the Go tools are in;
      the real shell-outs are currently only covered by stub binaries.
- [ ] Docker runtime, which unblocks besu, teku, nethermind and both nimbus
      clients. Rejected up front today.
- [ ] Daemon socket, so `devnetr tui` can attach to an already-running devnet
      and the CLI can exit without killing the nodes.
- [ ] `logs`, `stop`, `rm`, `restart`, and binary swap on a running node.
- [ ] Populate `recent_slots` and `recent_epochs`; the TUI renders them but the
      observer leaves them empty.

## Known gaps

- **lodestar keystore passwords.** `--importKeystoresPassword` takes one file,
  but `eth2-val-tools` randomises a password per keystore into `secrets/`.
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

## Blocked on the machine

- [ ] **Disk.** 58 GiB free on a 99%-full volume. A single `lighthouse:geth`
      pair needs roughly 10 GB of build artifacts. Free space or point
      `CARGO_TARGET_DIR` at another volume.
- [ ] **Genesis toolchain not installed.** `devnetr doctor --fix` runs three
      `go install`s; it needs an explicit go-ahead.
