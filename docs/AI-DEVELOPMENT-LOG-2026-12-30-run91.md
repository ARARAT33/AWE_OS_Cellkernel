## Run 91 — supervisor teardown hook: dead processes lose storage sessions (2026-12-30)

Run start: main at 574d3283277e6ed9f6b067a0b65687ead45cf701 (Run 90 docs checkpoint; its validated source head was bd1b7077...). Only main was updated; no branch, no PR, no force-push, no history rewrite. The repository tree, Run 90's exact-source CI results (six of seven workflow families PASS on bd1b707), and the next acceptance gate list were reviewed before implementing.

### Implemented: process teardown hook (gate item 1, part 1)

Run 90 left the storage gateway's process-exit revocation "available to the supervisor but not wired into a full service lifecycle". This run wires the lifecycle side:

- **New \`kernel/src/teardown.rs\`** — a single-shot, kernel-owned supervisor teardown hook registry. One atomic slot holds a \`fn(ProcessId) -> bool\`. \`install_process_teardown_hook\` is first-installer-wins (a second install while one is held fails and changes nothing); \`take_process_teardown_hook\` clears the slot; \`notify_process_teardown\` is a cheap no-op returning \`false\` when no hook is installed. The hook receives the kernel-allocated \`ProcessId\`, never user-supplied identity.
- **\`kernel/src/lib.rs\`** — registers \`pub mod teardown\`.
- **\`kernel/src/process/mod.rs\`** — \`ProcessManager::exit\` now fires \`crate::teardown::notify_process_teardown(id)\` on the first successful transition to \`Exited\`. Because the state machine has no \`Exited -> Exited\` transition, a repeated exit cannot re-fire the hook. Graceful cell stops (\`CellManager::begin_stop\` -> \`processes.exit\`) and fault reaping (\`record_failure\` -> \`processes.exit\`) both pass through this single point.
- **Six new tests** in \`kernel/src/teardown.rs\`: no-hook no-op, single-shot install/take semantics, kernel pid delivery, verbatim hook-result propagation, and an end-to-end \`ProcessManager::exit\` test asserting the hook fires exactly once for the exited process (a spinlock serializes the hook-slot tests, since the slot is process-global and host tests run in parallel threads).

The intended consumer is the owner of \`storage::caller::StorageGateway\`: at boot it installs \`|pid| gateway.revoke_process(ProcessId(pid))\` (the hook type is \`fn\`, so the gateway owner mediates through its own static slot), and every process exit thereafter revokes that process's bound storage session before the process can be reaped or restarted.

### Honest limits

- No local Rust toolchain, QEMU, or GitHub network access in the run container; nothing was compiled or run locally. CI on the new head is the only authority, and **no pass is claimed** at run end.
- The gateway itself is still a kernel-internal adapter, not a separately scheduled userspace storaged process, and session keys are not yet provisioned by a security service. This run moves the lifecycle wiring, not those items.
- No QEMU/boot evidence was produced or changed by this run.

### Next acceptance gate (unchanged priorities)

1. Instantiate the gateway owner at boot and install the teardown hook, with serial evidence that an exited process's session is revoked.
2. Move storaged into a supervised userspace process behind a versioned, bounded, authenticated kernel IPC endpoint; keep the exclusive partition handle inside the service.
3. Persist VFS inode/directory/permission/file records on AWEFS with journal-crash recovery, then replace File Manager demo entries with service-backed operations and add the QEMU create-file -> reboot -> read-back test.
4. Measure boot-stack high-water without reducing the 4 KiB guard.
