# Changelog

All notable changes to AWE_OS_Cellkernel are recorded here, per the
33ID release standard (`STANDARDS/RELEASES.md` in the 33ID-
repository). AWE_OS_Cellkernel has never published a release: the
manifest (`33id.json`) declares `version 0.2.1` (matching the kernel
crate version), channel `dev`, with no release date. Nothing below
is a released version until a dated `## [x.y.z]` section appears.
Dev builds carry no support promise. This is an independent kernel,
distinct from the Linux-based AWEOS.

## [Unreleased]

### Added
- Independent Rust kernel: x86_64 GDT/TSS/IDT, interrupt
  primitives, PIT timer, and a single-core ring-0 kernel-thread
  preemptive scheduler, with QEMU boot evidence (kernel-direct,
  BIOS/Multiboot2 and ISO paths).
- UEFI boot path: signed `KERNEL.EWI` verification and boot to the
  kernel under OVMF/QEMU using an ephemeral test trust root. The
  production trust root is still empty and fails closed.
- Ring 3 execution: first CPL3 user cell with SYSCALL/SYSRET
  round-trip, per-process CR3 page tables with a public write/exit
  syscall ABI and isolation-fault reap, an ELF64 user program
  loader (hello-elf runs at CPL3), Spawn with argv, a slot
  allocator with zombie reuse, and Wait.
- Read-only in-memory ramfs with SpawnPath and Open/Read/Close
  syscalls; a shell on the boot COM1 serial console with `ls`/`cat`
  browsing the real ramfs.
- Foundations: physical frame allocation, four-level page-table
  builders, user address-space contract (W^X, no-HUGE, no-GLOBAL
  user leaves), capability/IPC/syscall ABI and service registry,
  PCI enumeration, VirtIO contracts/probe primitives, bounded
  block storage/GPT/VFS/journaling contracts, and IPv4/UDP/TCP
  transport foundations.
- Host-side 33ID enrollment producer (`scripts/cellkernel-identity.py`):
  operator-run enrollment of `cellkernel-node` under a local
  account root, linked-local-only, approved 0. The kernel itself
  implements no 33ID runtime interface and has no runtime
  dependency on 33ID.

Known limits, honestly: no SMP/APIC runtime, demand paging,
copy-on-write or page-fault resolution; no VirtIO block
request/completion or durable persistence proof; no NIC-backed
networking; no ARM64/RISC-V runtime validation or
physical-hardware testing; and no 33ID conformance score or grade
is claimed (score `null`, "Not graded").
