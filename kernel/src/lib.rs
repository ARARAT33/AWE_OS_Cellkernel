#![no_std]
#![allow(dead_code)]
#![allow(unused_attributes)]
#![allow(clippy::missing_safety_doc)]
#![allow(clippy::len_without_is_empty)]
#![allow(clippy::module_inception)]

// CellKernel is intentionally hardware-driver free.
// All hardware discovery, driver lifecycle, compatibility adapters and
// VirtIO/Linux/Windows/Android driver execution live in services/driverd.
// The kernel owns only minimal process/IPC/capability primitives needed to
// isolate and communicate with those services.
pub mod ac_boot_gate;
pub mod ac_completion;
pub mod ac_runtime;
pub mod ai;
pub mod aosin;
pub mod arch;
/// Boot console / text-grid UI core: cells, cursor, scrolling, ANSI
/// parsing, status/log/banner lines, dirty-row rendering boundary.
/// No framebuffer renderer is wired yet; see module docs.
pub mod boot_console;
pub mod boot_guard;
pub mod boot_phase;
pub mod boot_state;
/// Per-program capability policy manifest (\`/etc/cap-policy\`):
/// SHA-256 integrity verified before parse/apply, fail-closed grants.
pub mod cap_policy;
/// Fixed-capacity local cell lifecycle/IPC runtime with dependency-health propagation.
/// It is not a memory-isolation boundary; user address spaces remain a separate gate.
pub mod cell;
pub mod compat;
/// Text-console frontend (line editing, echo, prompt, sink trait) for the
/// shell dispatcher. Wired at boot to COM1 serial polling.
pub mod console;
pub mod continuum;
pub mod device;
pub mod drivers;
/// ELF64 user-program loader: fail-closed parse/validate into a load
/// plan mapped by the Ring 3 cell launcher.
pub mod elf;
pub mod engineering_contracts;
pub mod entry;
pub mod execution_core;
pub mod formats;
pub mod interrupts;
pub mod ipc;
pub mod logging;
pub mod memory;
pub mod net;
pub mod platform;
pub mod process;
/// Process-slot allocator: Empty/Running/Zombie lifecycle behind the
/// \`Spawn\`/\`Wait\` syscalls, with slot reuse after the parent waits.
pub mod process_slots;
/// Bounded in-memory filesystem: embedded read-only \`/bin/*\` ELF
/// programs and \`/etc/*\` files plus a writable \`/tmp\` overlay,
/// behind the \`Open\`/\`Read\`/\`Close\`, \`Create\`/\`Write\`/\`Truncate\`/
/// \`Unlink\`, \`Stat\`/\`ReadDir\`, and \`SpawnPath\` syscalls,
/// exact-match paths, no traversal.
pub mod ramfs;
/// First real Ring 3 user cell: two-page user window, SYSCALL round-trip.
pub mod ring3_cell;
pub mod runtime;
pub mod scheduler;
pub mod security;
pub mod service;
pub mod service_registry;
/// Bounded shell command dispatcher over kernel-state snapshots
/// (\`ls\`/\`cat\`/\`stat\` browse the ramfs; \`run\` requests a spawn the
/// caller performs and waits on).
/// Wired to the boot serial console; not on the syscall entry path.
pub mod shell;
pub mod storage;
pub mod syscall;
pub mod system_contract;
/// Single-shot supervisor process-teardown hook: installed by the storage
/// gateway owner, fired by \`ProcessManager::exit\` so dead processes can
/// never keep a live storage session.
pub mod teardown;
pub mod time;
