# Run 97 engineering report — bounded, repeatable supervisor dispatch loop (2027-01-02)

## Objective

Run 96's first acceptance gate: replace the one-shot boot supervisor dispatch
probe with a bounded, repeatable ProcessManager dispatch loop that persists the
outgoing frame into the authoritative ProcessContext, consumes the re-enqueued
runnable target, and cancels the exact pending token when a backend switch
fails, preserving runnable queue state.

## Implementation (main)

- `kernel/src/boot_runtime.rs`
  - `dispatch_supervisor()` runs `SUPERVISOR_DISPATCH_LOOP_ROUNDS` (= 4)
    real x86_64 dispatch rounds. Per round: `next_dispatch()` dequeues and
    retains one exact pending token; the target frame gets a fresh
    switch-completion hook; `awe_x86_64_switch` transfers control; only the
    callback on the supervisor's own stack publishes process 1 Running and the
    kernel-core Cell Running/Healthy.
  - After each confirmed round the loop persists the backend-saved
    `SUPERVISOR_DISPATCH_FRAME` via `ProcessManager::persist_outgoing_frame`
    and re-enqueues the supervisor with `yield_process`, so the next round
    dispatches the supervisor's actual execution state (its resume point), not
    the original entry context.
  - An unconfirmed backend switch cancels the exact pending token with
    `cancel_dispatch(target)` — the still-Runnable process is re-enqueued and
    queue state is preserved — and the loop fails with `DispatchConfirm`.
  - `supervisor_entry` is a repeatable quantum loop: every dispatch charges
    exactly one CPU tick through the confirmed identity and yields back;
    re-entry resumes at the end of the loop body from the persisted context.
    `SUPERVISOR_QUANTUM_COUNT` numbers the quanta on serial.
  - New `supervisor_dispatch_confirmed_rounds()` accessor;
    `kernel/src/entry.rs` prints the completed round count on boot.
  - New host test `persisted_outgoing_frame_feeds_the_next_dispatch_round`
    proves the persist -> yield -> next_dispatch round trip uses the persisted
    execution state.
- `scripts/qemu-boot-smoke.sh`
  - Requires the round-4 markers
    (`supervisor dispatch target prepared: round 4`,
    `supervisor process 1 executed quantum 4`) and the `ps` snapshot CPU
    budget `u64::MAX - 4`, so all four rounds must really dispatch for the
    smoke to pass.

## Incident during this run, corrected without history rewrite

The first push (`44ea70a`) landed the loop dispatch function without its
supporting definitions (module doc, imports, bound constant, repeatable
`supervisor_entry`, round-counter statics) and truncated
`kernel/src/entry.rs` to ~32 KiB through an unverified file write. Main was
repaired in place: `ce72fb3` restored `entry.rs` byte-identical to the
pre-push head plus the intended round-report block (verified by full-content
comparison), and `bf0c67f` added the missing supporting definitions. The
intermediate states never passed CI: `AWEOS CI Pipeline` runs #1043
(`44ea70a`) and #1044 (`ce72fb3`) failed fast on the incomplete
`boot_runtime.rs`.

## Honest validation boundary

The execution container has no Cargo, rustc, rustfmt or QEMU and no local
checkout. At the time of writing, the exact-head (`bf0c67f`) workflow runs
were queued behind the serialized image pipelines of the two intermediate
commits; their results are not claimed here and must be recorded by the next
run against this exact head. What is established at source level: the loop
composes only already-tested ProcessManager operations (`next_dispatch`,
`confirm_dispatch`, `persist_outgoing_frame`, `yield_process`,
`cancel_dispatch`), and the boot-runtime host suite gained a test for the
persist-then-redispatch invariant.

## Not yet done (unchanged from Run 96)

Per-process CR3/TLB integration with the dispatch boundary, service-process
launch with finite budgets, authenticated cross-address-space IPC, durable VFS
on AWEFS, NIC-backed netd, hardware AYUI, safe install/update/recovery,
production UEFI trust, and physical-hardware validation remain open gates.
