# devnetr backlog

## Done

- [x] Verify all 13 client repos against the GitHub API, catching the
      `hyperledger/besu` -> `besu-eth/besu` and `prysmaticlabs/prysm` ->
      `OffchainLabs/prysm` renames.
- [x] Clone every client at its `glamsterdam-devnet-7` branch into
      `../execution` and `../consensus`.
- [x] `dn-core`: client types, `<el>+<cl>[:n]` spec grammar, port layout, chain
      config with CL/EL fork-time reconciliation, node contexts.
- [x] `dn-adapters`: 7 EL + 6 CL adapters producing argv, grounded in
      `ethpandaops/ethereum-package` launchers.
- [x] `dn-genesis`: EL genesis rendering, JWT generation, Go toolchain bootstrap.
- [x] `dn plan` / `dn clients` / `dn doctor`.

## Next

- [ ] **Genesis generation end to end.** Drive `eth-genesis-state-generator` and
      `eth2-val-tools` to produce `genesis.ssz`, `config.yaml`, and per-node
      keystores. Needs the CL `config.yaml` renderer, which does not exist yet.
- [ ] **`--from-devnet` fetch.** Download an ethpandaops metadata bundle into
      `$DN_HOME/cache` and plan against it.
- [ ] **Supervisor + host runtime.** Spawn, reap, restart. Bootnode discovery is
      the ordering problem: node 0 must be up and have published its enode/ENR
      before the rest can be given bootnodes.
- [ ] **First working devnet:** `geth+lighthouse:2` reaching a finalized slot
      greater than 0. This is the acceptance test, mirroring lean-manager's.
- [ ] Docker runtime for besu/teku/nethermind/nimbus, with 1:1 port publishing.
- [ ] Metrics scraping and `dn status`.
- [ ] TUI.

## Known gaps

- **Container advertise address is `host.docker.internal`.** That is a hostname,
  and devp2p enode URLs want an IP. Mixed host/container devnets will not peer
  correctly until this resolves a real LAN IP.
- **Build commands are declared but never run.** `ElAdapter::build_command` is
  wired into the trait and unused; nothing builds a client yet.
- **Nim clients have no local build path.** Both nimbus repos were cloned
  without submodules, since they are docker-only for now.
- **Numeric image tags are ambiguous** with the `:<count>` suffix. Documented,
  not fixed; would need a `--count` flag.

## Blocked on the machine

- [ ] **Disk.** 58 GiB free on a 99%-full volume. Full release builds of the
      eight host clients plus Docker images and per-node chain data will not
      fit. Free space or redirect `CARGO_TARGET_DIR` and the Go/npm caches to an
      external volume before building any client.
- [ ] **Docker is not running.** Five of the thirteen clients need it.
