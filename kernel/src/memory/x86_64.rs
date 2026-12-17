#![no_std]

//! Minimal x86_64 paging activation for the first real CellKernel runtime.
//!
//! The bootstrap map identity-maps the first 1 GiB with 2 MiB pages. It keeps
//! the loader/kernel/Multiboot data reachable while the permanent VM subsystem
//! is brought online. It is deliberately not the final userspace VM manager.

use core::arch::asm;

use super::paging::{PageFlags, PageTableEntry};

const ENTRIES: usize = 512;
const HUGE_2M: u64 = 1 << 7;

/// Permissions for non-leaf bootstrap page-table entries. User access is
/// deliberately absent until a real per-process address space is installed.
pub const BOOTSTRAP_TABLE_FLAGS: u64 = PageFlags::PRESENT.0 | PageFlags::WRITABLE.0;

/// Permissions for the 2 MiB bootstrap identity-map leaves.
pub const BOOTSTRAP_LEAF_FLAGS: u64 = BOOTSTRAP_TABLE_FLAGS | HUGE_2M;

#[repr(C, align(4096))]
struct Table([u64; ENTRIES]);

impl Table {
    const fn empty() -> Self {
        Self([0; ENTRIES])
    }
}

static mut PML4: Table = Table::empty();
static mut PDPT: Table = Table::empty();
static mut PD: Table = Table::empty();

/// First Ring 3 user cell window: code page at 1 GiB, stack page right
/// above it. This sits in PDPT slot 1, outside the supervisor-only
/// 0..1 GiB identity branch in PDPT slot 0, so granting USER on the
/// shared PML4[0] entry cannot expose kernel pages: PDPT[0] still
/// refuses user access to the whole kernel branch.
pub const USER_CELL_CODE_VA: u64 = 0x4000_0000;
pub const USER_CELL_STACK_VA: u64 = 0x4000_1000;
pub const USER_CELL_STACK_TOP: u64 = 0x4000_2000;

/// General user window for loaded programs (ELF64 loader): 64 pages
/// starting at the same base, still inside PDPT slot 1 / one PD
/// entry / one PT, so the existing table shape covers it. The top
/// page is the loader-provided stack; segments live below it. Must
/// match `crate::elf::ELF_USER_BASE`/`ELF_USER_PAGES` (host-tested).
pub const USER_WINDOW_BASE: u64 = USER_CELL_CODE_VA;
pub const USER_WINDOW_PAGES: usize = 64;
pub const USER_WINDOW_END: u64 = USER_WINDOW_BASE + (USER_WINDOW_PAGES as u64) * 4096;
pub const USER_STACK_VA: u64 = USER_WINDOW_END - 4096;
pub const USER_STACK_TOP: u64 = USER_WINDOW_END;

/// Non-leaf flags on the user branch (PDPT[1] -> PD -> PT).
pub const USER_CELL_TABLE_FLAGS: u64 =
    PageFlags::PRESENT.0 | PageFlags::WRITABLE.0 | PageFlags::USER.0;
/// Code leaf: user-readable/executable, never writable (W^X).
pub const USER_CELL_CODE_FLAGS: u64 = PageFlags::PRESENT.0 | PageFlags::USER.0;
/// Stack leaf: user-writable, never executable (W^X). Requires EFER.NXE;
/// installing it without NXE would make bit 63 a reserved-bit fault.
pub const USER_CELL_STACK_FLAGS: u64 =
    PageFlags::PRESENT.0 | PageFlags::WRITABLE.0 | PageFlags::USER.0 | PageFlags::NO_EXECUTE.0;

/// Leaf flags for a loaded-program page: always present+user (x86-64
/// user pages are inherently readable), writable only when the
/// segment asks, NX unless the segment is executable. W^X is
/// structural here: `writable && executable` is the caller's bug and
/// [`fill_process_tables_with_user_pages`] refuses such leaves.
pub const fn user_leaf_flags(writable: bool, executable: bool) -> u64 {
    let mut flags = PageFlags::PRESENT.0 | PageFlags::USER.0;
    if writable {
        flags |= PageFlags::WRITABLE.0;
    }
    if !executable {
        flags |= PageFlags::NO_EXECUTE.0;
    }
    flags
}

static mut USER_PD: Table = Table::empty();
static mut USER_PT: Table = Table::empty();

/// Per-process address spaces for Ring 3 cells: each slot has its own
/// PML4/PDPT/PD tables, distinct from the bootstrap tables above and
/// from the other slot. The kernel branch (PDPT[0], 0..1 GiB identity,
/// 2 MiB leaves) is rebuilt supervisor-only so SYSCALL/IRQ entry code
/// and kernel stacks stay reachable while a process CR3 is loaded; the
/// user window lives only in that root's PDPT[1] branch, so under the
/// bootstrap CR3 (or the other slot's CR3) the user VAs map different
/// frames or nothing. Two slots: slot 0 is the bootstrap cell / spawn
/// parent, slot 1 is the process created by the `Spawn` syscall. Both
/// can be live at once under separate scheduler threads; that is the
/// whole multi-process scope today (no general slot allocator yet).
pub const PROCESS_SLOTS: usize = 2;
static mut PROC_PML4: [Table; PROCESS_SLOTS] = [const { Table::empty() }; PROCESS_SLOTS];
static mut PROC_PDPT: [Table; PROCESS_SLOTS] = [const { Table::empty() }; PROCESS_SLOTS];
static mut PROC_PD: [Table; PROCESS_SLOTS] = [const { Table::empty() }; PROCESS_SLOTS];
static mut PROC_USER_PD: [Table; PROCESS_SLOTS] = [const { Table::empty() }; PROCESS_SLOTS];
static mut PROC_USER_PT: [Table; PROCESS_SLOTS] = [const { Table::empty() }; PROCESS_SLOTS];

/// Validated page-table entries for the Ring 3 user cell window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UserCellPlan {
    pub code_entry: u64,
    pub stack_entry: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UserCellError {
    /// Backing frame is null, misaligned, or out of representable range.
    InvalidFrame,
    /// Code and stack must be distinct physical pages.
    AliasedFrames,
    /// The bootstrap tables in this module are not the active CR3, so
    /// writing them would not affect the running address space.
    BootstrapTablesNotActive,
    /// EFER.NXE is clear; the NX stack leaf would fault as reserved.
    NxNotEnabled,
    /// PDPT[1] is already occupied by something that is not this cell.
    WindowOccupied,
    /// User leaf index is outside the user window, or the leaf is not
    /// a present user page with a valid frame (incl. W+X leaves).
    InvalidUserLeaf,
    /// Two user leaves claim the same window page.
    DuplicateUserPage,
}

/// Pure plan: validate backing frames and derive leaf entries.
pub const fn plan_user_cell(
    code_phys: u64,
    stack_phys: u64,
) -> Result<UserCellPlan, UserCellError> {
    const fn valid(phys: u64) -> bool {
        phys != 0 && phys & 0xfff == 0 && phys & !PageTableEntry::ADDRESS_MASK == 0
    }
    if !valid(code_phys) || !valid(stack_phys) {
        return Err(UserCellError::InvalidFrame);
    }
    if code_phys == stack_phys {
        return Err(UserCellError::AliasedFrames);
    }
    Ok(UserCellPlan {
        code_entry: code_phys | USER_CELL_CODE_FLAGS,
        stack_entry: stack_phys | USER_CELL_STACK_FLAGS,
    })
}

/// Legacy shared-window install (WAVE-6): install the Ring 3 user
/// cell window into the active bootstrap tables. The cell now runs
/// under its own per-process CR3 ([`build_process_address_space`]);
/// this path is preserved but no longer used at boot.
///
/// Only the two leaf pages become user-accessible. Every kernel mapping
/// stays supervisor-only because PDPT[0] (the 0..1 GiB identity branch)
/// never gains the USER bit; PML4[0] gains it solely so the CPU can
/// traverse to PDPT[1].
///
/// # Safety
/// Must run on the single boot CPU with interrupts masked, after
/// [`activate_bootstrap_identity_map`] made these tables active and
/// EFER.NXE was enabled. `code_phys`/`stack_phys` must be dedicated
/// page-aligned frames owned by the cell for its whole lifetime.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn install_user_cell(code_phys: u64, stack_phys: u64) -> Result<(), UserCellError> {
    let plan = plan_user_cell(code_phys, stack_phys)?;
    unsafe {
        let pml4 = core::ptr::addr_of_mut!(PML4);
        let pdpt = core::ptr::addr_of_mut!(PDPT);
        let user_pd = core::ptr::addr_of_mut!(USER_PD);
        let user_pt = core::ptr::addr_of_mut!(USER_PT);

        // Fail closed unless these exact tables are live in CR3; the
        // boot stub's tables are replaced by activate_bootstrap_identity_map
        // before scheduler threads run, and installing into dead tables
        // would silently map nothing.
        let cr3: u64;
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        if cr3 & PageTableEntry::ADDRESS_MASK != pml4 as u64 {
            return Err(UserCellError::BootstrapTablesNotActive);
        }
        let efer = crate::arch::x86_64::read_msr(crate::syscall::IA32_EFER_MSR);
        if efer & (1 << 11) == 0 {
            return Err(UserCellError::NxNotEnabled);
        }
        let existing = (*pdpt).0[1];
        if existing != 0 && existing != (user_pd as u64) | USER_CELL_TABLE_FLAGS {
            return Err(UserCellError::WindowOccupied);
        }

        // Leaves first, then the branch, then USER on PML4[0] last, so no
        // intermediate state exposes a half-built user window.
        (*user_pt).0[0] = plan.code_entry;
        (*user_pt).0[1] = plan.stack_entry;
        (*user_pd).0[0] = (user_pt as u64) | USER_CELL_TABLE_FLAGS;
        (*pdpt).0[1] = (user_pd as u64) | USER_CELL_TABLE_FLAGS;
        (*pml4).0[0] |= PageFlags::USER.0;

        // Flush stale translations for the window (full CR3 reload is
        // simplest and correct at this single-CPU bring-up stage).
        asm!("mov cr3, {}", in(reg) pml4 as u64, options(nostack, preserves_flags));
    }
    Ok(())
}

/// Physical address (identity VA) of the bootstrap PML4: the CR3
/// kernel threads run under.
pub fn bootstrap_cr3() -> u64 {
    core::ptr::addr_of!(PML4) as u64
}

/// Physical address of slot 0's per-process PML4: the CR3 the
/// bootstrap Ring 3 cell / spawn parent runs under. Distinct from
/// [`bootstrap_cr3`] by construction.
pub fn process_cr3() -> u64 {
    process_cr3_slot(0)
}

/// Physical address of `slot`'s per-process PML4 (its CR3 value), or
/// 0 for an out-of-range slot (0 is never a valid CR3 here, so every
/// comparison against it fails closed).
pub fn process_cr3_slot(slot: usize) -> u64 {
    if slot >= PROCESS_SLOTS {
        return 0;
    }
    // SAFETY: taking the address of a dedicated static table frame;
    // identity-mapped, so the VA is the physical address.
    unsafe { core::ptr::addr_of!(PROC_PML4[slot]) as u64 }
}

/// Which process slot a CR3 value belongs to, if any. The bootstrap
/// root and every other value return `None`.
pub fn process_slot_of_cr3(cr3: u64) -> Option<usize> {
    (0..PROCESS_SLOTS).find(|&slot| process_cr3_slot(slot) == cr3)
}

/// Whether `cr3` is a root this module owns: bootstrap or a process
/// slot. Anything else must never be loaded or registered.
pub fn is_known_cr3(cr3: u64) -> bool {
    cr3 == bootstrap_cr3() || process_slot_of_cr3(cr3).is_some()
}

/// Fill a per-process address space into caller-provided tables.
///
/// Pure table construction (host-testable): every table is zeroed
/// first, then exactly these entries are published —
/// PML4[0] (USER, only so the CPU can traverse to the user branch),
/// PDPT[0] supervisor-only kernel identity branch with the same
/// 2 MiB leaves as bootstrap, PDPT[1] user branch down to the code
/// (RO+X) and stack (RW+NX) leaves. No other entry is present, so
/// every other VA faults in this address space.
pub fn fill_process_tables(
    pml4: &mut [u64; ENTRIES],
    pdpt: &mut [u64; ENTRIES],
    pd: &mut [u64; ENTRIES],
    user_pd: &mut [u64; ENTRIES],
    user_pt: &mut [u64; ENTRIES],
    table_phys: [u64; 4], // [pdpt, pd, user_pd, user_pt]
    plan: UserCellPlan,
) {
    // Indices 0/1 and plan entries are valid by construction.
    let _ = fill_process_tables_with_user_pages(
        pml4,
        pdpt,
        pd,
        user_pd,
        user_pt,
        table_phys,
        &[(0, plan.code_entry), (1, plan.stack_entry)],
    );
}

/// Validate one user leaf entry: present + user, page-aligned frame
/// inside the representable address mask, no flag bits outside
/// PRESENT/WRITABLE/USER/NO_EXECUTE, and never writable+executable
/// (writable with NX clear). W^X is enforced again here even though
/// the ELF loader already refuses W+X segments, so no caller can
/// publish a W+X user page through this path.
const fn validate_user_leaf(entry: u64) -> Result<(), UserCellError> {
    const ALLOWED_FLAGS: u64 =
        PageFlags::PRESENT.0 | PageFlags::WRITABLE.0 | PageFlags::USER.0 | PageFlags::NO_EXECUTE.0;
    let flags = entry & !PageTableEntry::ADDRESS_MASK;
    let frame = entry & PageTableEntry::ADDRESS_MASK;
    if frame == 0
        || flags & !ALLOWED_FLAGS != 0
        || flags & PageFlags::PRESENT.0 == 0
        || flags & PageFlags::USER.0 == 0
        || (flags & PageFlags::WRITABLE.0 != 0 && flags & PageFlags::NO_EXECUTE.0 == 0)
    {
        return Err(UserCellError::InvalidUserLeaf);
    }
    Ok(())
}

/// Generalized [`fill_process_tables`]: the user branch maps exactly
/// `user_leaves` — `(window page index, leaf entry)` pairs, index
/// counted from [`USER_WINDOW_BASE`]. This is the ELF loader's
/// mapping path (segment pages + stack page); holes in the window
/// stay unmapped and fault. All leaves are validated before any
/// table is touched, so a refused fill leaves the tables unchanged.
pub fn fill_process_tables_with_user_pages(
    pml4: &mut [u64; ENTRIES],
    pdpt: &mut [u64; ENTRIES],
    pd: &mut [u64; ENTRIES],
    user_pd: &mut [u64; ENTRIES],
    user_pt: &mut [u64; ENTRIES],
    table_phys: [u64; 4], // [pdpt, pd, user_pd, user_pt]
    user_leaves: &[(u16, u64)],
) -> Result<(), UserCellError> {
    for (position, (index, entry)) in user_leaves.iter().enumerate() {
        if *index as usize >= USER_WINDOW_PAGES {
            return Err(UserCellError::InvalidUserLeaf);
        }
        validate_user_leaf(*entry)?;
        if user_leaves[..position]
            .iter()
            .any(|(other, _)| other == index)
        {
            return Err(UserCellError::DuplicateUserPage);
        }
    }

    *pml4 = [0; ENTRIES];
    *pdpt = [0; ENTRIES];
    *pd = [0; ENTRIES];
    *user_pd = [0; ENTRIES];
    *user_pt = [0; ENTRIES];

    for (index, entry) in user_leaves {
        user_pt[*index as usize] = *entry;
    }
    user_pd[0] = table_phys[3] | USER_CELL_TABLE_FLAGS;
    pd[0..ENTRIES]
        .iter_mut()
        .enumerate()
        .for_each(|(index, entry)| {
            *entry = ((index as u64) * 0x20_0000) | BOOTSTRAP_LEAF_FLAGS;
        });
    pdpt[0] = table_phys[1] | BOOTSTRAP_TABLE_FLAGS;
    pdpt[1] = table_phys[2] | USER_CELL_TABLE_FLAGS;
    pml4[0] = table_phys[0] | USER_CELL_TABLE_FLAGS;
    Ok(())
}

/// Whether every page of `buf..buf+len` is a present user page in
/// the given process tables. Pure walk (host-testable) used by the
/// `Write` syscall before it copies from a user buffer: window
/// membership alone is not enough once loaded programs can leave
/// unmapped holes in the window, and the kernel must refuse —
/// never dereference — a buffer touching a hole. A zero-length
/// range dereferences nothing and is always acceptable here (the
/// caller still window-validates the pointer itself).
pub fn user_range_mapped_in_tables(
    pml4: &[u64; ENTRIES],
    pdpt: &[u64; ENTRIES],
    user_pd: &[u64; ENTRIES],
    user_pt: &[u64; ENTRIES],
    buf: u64,
    len: u64,
) -> bool {
    user_range_in_tables(pml4, pdpt, user_pd, user_pt, buf, len, false)
}

/// Like [`user_range_mapped_in_tables`], but every page of the range
/// must additionally be user-*writable*. The `Read` syscall copies
/// file bytes into the caller's buffer from supervisor mode, where
/// a read-only user page would not fault the kernel — so without
/// this check a program could make the kernel overwrite its own
/// RO text/rodata (or a page it could never write itself). A
/// zero-length range writes nothing and is always acceptable here.
pub fn user_range_writable_in_tables(
    pml4: &[u64; ENTRIES],
    pdpt: &[u64; ENTRIES],
    user_pd: &[u64; ENTRIES],
    user_pt: &[u64; ENTRIES],
    buf: u64,
    len: u64,
) -> bool {
    user_range_in_tables(pml4, pdpt, user_pd, user_pt, buf, len, true)
}

fn user_range_in_tables(
    pml4: &[u64; ENTRIES],
    pdpt: &[u64; ENTRIES],
    user_pd: &[u64; ENTRIES],
    user_pt: &[u64; ENTRIES],
    buf: u64,
    len: u64,
    require_writable: bool,
) -> bool {
    if len == 0 {
        return true;
    }
    let Some(end) = buf.checked_add(len) else {
        return false;
    };
    if buf < USER_WINDOW_BASE || end > USER_WINDOW_END {
        return false;
    }
    let traversable =
        |entry: u64| entry & PageFlags::PRESENT.0 != 0 && entry & PageFlags::USER.0 != 0;
    if !traversable(pml4[0]) || !traversable(pdpt[1]) || !traversable(user_pd[0]) {
        return false;
    }
    let first_page = (buf - USER_WINDOW_BASE) / 4096;
    let last_page = (end - 1 - USER_WINDOW_BASE) / 4096;
    (first_page..=last_page).all(|page| {
        let entry = user_pt[page as usize];
        traversable(entry) && (!require_writable || entry & PageFlags::WRITABLE.0 != 0)
    })
}

/// Build the cell's per-process address space in the dedicated
/// process tables and return its CR3 value. Does not load CR3.
///
/// Fails closed unless a known root other than slot 0 is live (the
/// process tables are built from kernel context, then activated by
/// the caller) and EFER.NXE is enabled for the NX stack leaf.
///
/// # Safety
/// Single boot CPU, interrupts masked; `code_phys`/`stack_phys` are
/// dedicated page-aligned frames owned by the cell. Any previous
/// process address space must already be torn down / not loaded.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn build_process_address_space(
    code_phys: u64,
    stack_phys: u64,
) -> Result<u64, UserCellError> {
    let plan = plan_user_cell(code_phys, stack_phys)?;
    // SAFETY: forwarded from this function's contract.
    unsafe {
        build_process_address_space_with_user_pages(&[(0, plan.code_entry), (1, plan.stack_entry)])
    }
}

/// Generalized [`build_process_address_space`] for loaded programs:
/// build slot 0's process tables mapping exactly `user_leaves` in the
/// user window (ELF segment pages + stack page) and return the
/// process CR3. Does not load CR3.
///
/// # Safety
/// See [`build_process_address_space_slot`].
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn build_process_address_space_with_user_pages(
    user_leaves: &[(u16, u64)],
) -> Result<u64, UserCellError> {
    // SAFETY: forwarded from this function's contract.
    unsafe { build_process_address_space_slot(0, user_leaves) }
}

/// Build `slot`'s process tables mapping exactly `user_leaves` in the
/// user window and return that slot's CR3. Does not load CR3.
///
/// Fails closed unless EFER.NXE is enabled for the NX leaves, the slot
/// exists, and the live CR3 is a known root *other than this slot*:
/// building slot 0 runs from bootstrap context, building the spawned
/// child's slot 1 runs from the parent's `Spawn` syscall under the
/// parent's root (kernel statics are identity-mapped supervisor-only
/// in every root, so the tables are writable either way). Mutating
/// the live root's tables, or building from an unknown root, is
/// refused. Leaves are validated by
/// [`fill_process_tables_with_user_pages`] before anything changes.
///
/// # Safety
/// Single boot CPU, interrupts masked; leaf frames are dedicated
/// page-aligned frames owned by this slot. Any previous address space
/// in this slot must already be torn down / not loaded, and no other
/// thread may be running under this slot's root.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn build_process_address_space_slot(
    slot: usize,
    user_leaves: &[(u16, u64)],
) -> Result<u64, UserCellError> {
    if slot >= PROCESS_SLOTS {
        return Err(UserCellError::InvalidFrame);
    }
    unsafe {
        let cr3: u64;
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        let live = cr3 & PageTableEntry::ADDRESS_MASK;
        if !is_known_cr3(live) || live == process_cr3_slot(slot) {
            return Err(UserCellError::BootstrapTablesNotActive);
        }
        let efer = crate::arch::x86_64::read_msr(crate::syscall::IA32_EFER_MSR);
        if efer & (1 << 11) == 0 {
            return Err(UserCellError::NxNotEnabled);
        }
        let pml4 = core::ptr::addr_of_mut!(PROC_PML4[slot]);
        let pdpt = core::ptr::addr_of_mut!(PROC_PDPT[slot]);
        let pd = core::ptr::addr_of_mut!(PROC_PD[slot]);
        let user_pd = core::ptr::addr_of_mut!(PROC_USER_PD[slot]);
        let user_pt = core::ptr::addr_of_mut!(PROC_USER_PT[slot]);
        fill_process_tables_with_user_pages(
            &mut (*pml4).0,
            &mut (*pdpt).0,
            &mut (*pd).0,
            &mut (*user_pd).0,
            &mut (*user_pt).0,
            [pdpt as u64, pd as u64, user_pd as u64, user_pt as u64],
            user_leaves,
        )?;
    }
    Ok(process_cr3_slot(slot))
}

/// Whether `buf..buf+len` is fully mapped user memory in slot 0's
/// process tables (see [`process_user_range_mapped_slot`]).
///
/// # Safety
/// Single CPU with interrupts masked, so the tables cannot change
/// during the walk (the syscall entry context).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn process_user_range_mapped(buf: u64, len: u64) -> bool {
    // SAFETY: forwarded from this function's contract.
    unsafe { process_user_range_mapped_slot(0, buf, len) }
}

/// Whether `buf..buf+len` is fully mapped user memory in `slot`'s
/// process tables (see [`user_range_mapped_in_tables`]). An
/// out-of-range slot maps nothing. Caller must already know that
/// slot's CR3 is the loaded root, so the VAs mean that process's
/// pages.
///
/// # Safety
/// Single CPU with interrupts masked, so the tables cannot change
/// during the walk (the syscall entry context).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn process_user_range_mapped_slot(slot: usize, buf: u64, len: u64) -> bool {
    if slot >= PROCESS_SLOTS {
        return false;
    }
    // SAFETY: forwarded from this function's contract; the process
    // tables are dedicated statics owned by the slot.
    unsafe {
        user_range_mapped_in_tables(
            &(*core::ptr::addr_of!(PROC_PML4[slot])).0,
            &(*core::ptr::addr_of!(PROC_PDPT[slot])).0,
            &(*core::ptr::addr_of!(PROC_USER_PD[slot])).0,
            &(*core::ptr::addr_of!(PROC_USER_PT[slot])).0,
            buf,
            len,
        )
    }
}

/// Whether `buf..buf+len` is fully mapped user-*writable* memory in
/// `slot`'s process tables (see [`user_range_writable_in_tables`]).
/// The `Read` syscall's destination check: the kernel copy must
/// never land in a read-only user page. An out-of-range slot maps
/// nothing. Caller must already know that slot's CR3 is loaded.
///
/// # Safety
/// Single CPU with interrupts masked, so the tables cannot change
/// during the walk (the syscall entry context).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn process_user_range_writable_slot(slot: usize, buf: u64, len: u64) -> bool {
    if slot >= PROCESS_SLOTS {
        return false;
    }
    // SAFETY: forwarded from this function's contract; the process
    // tables are dedicated statics owned by the slot.
    unsafe {
        user_range_writable_in_tables(
            &(*core::ptr::addr_of!(PROC_PML4[slot])).0,
            &(*core::ptr::addr_of!(PROC_PDPT[slot])).0,
            &(*core::ptr::addr_of!(PROC_USER_PD[slot])).0,
            &(*core::ptr::addr_of!(PROC_USER_PT[slot])).0,
            buf,
            len,
        )
    }
}

/// Load CR3 with one of the known roots (bootstrap or a process
/// slot). Any other value is refused, so a corrupted CR3 argument can
/// never point the CPU at arbitrary memory as page tables.
///
/// # Safety
/// The target tables must map the currently executing kernel code and
/// stack (both roots identity-map 0..1 GiB supervisor-only, so this
/// holds for kernel context) and interrupts must be masked.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn activate_address_space(cr3: u64) -> Result<(), UserCellError> {
    if !is_known_cr3(cr3) {
        return Err(UserCellError::InvalidFrame);
    }
    unsafe {
        asm!("mov cr3, {}", in(reg) cr3, options(nostack, preserves_flags));
    }
    Ok(())
}

/// Currently loaded CR3 (address bits only).
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub fn current_cr3() -> u64 {
    let cr3: u64;
    unsafe {
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
    }
    cr3 & PageTableEntry::ADDRESS_MASK
}

/// Tear down slot 0's per-process address space (see
/// [`destroy_process_address_space_slot`]).
///
/// # Safety
/// Single CPU, interrupts masked, no other context will load slot
/// 0's CR3 again until it is rebuilt.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn destroy_process_address_space() -> Result<(), UserCellError> {
    // SAFETY: forwarded from this function's contract.
    unsafe { destroy_process_address_space_slot(0) }
}

/// Tear down `slot`'s per-process address space: zero its tables so
/// no stale user mapping survives the process. Refuses while that
/// slot's CR3 is still loaded (the caller restores bootstrap first)
/// and for out-of-range slots. The other slot is untouched, so the
/// parent can be reaped while the spawned child keeps running.
///
/// # Safety
/// Single CPU, interrupts masked, no other context will load this
/// slot's CR3 again until it is rebuilt.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn destroy_process_address_space_slot(slot: usize) -> Result<(), UserCellError> {
    if slot >= PROCESS_SLOTS || current_cr3() == process_cr3_slot(slot) {
        return Err(UserCellError::BootstrapTablesNotActive);
    }
    unsafe {
        for table in [
            core::ptr::addr_of_mut!(PROC_PML4[slot]),
            core::ptr::addr_of_mut!(PROC_PDPT[slot]),
            core::ptr::addr_of_mut!(PROC_PD[slot]),
            core::ptr::addr_of_mut!(PROC_USER_PD[slot]),
            core::ptr::addr_of_mut!(PROC_USER_PT[slot]),
        ] {
            (*table).0 = [0; ENTRIES];
        }
    }
    Ok(())
}

/// Prepare and activate the bootstrap identity map.
///
/// # Safety
/// Must execute in x86_64 long mode with interrupts disabled. The first 1 GiB
/// of physical memory must remain identity-addressable during bootstrap.
#[inline(never)]
pub unsafe fn activate_bootstrap_identity_map() {
    unsafe {
        let pml4 = core::ptr::addr_of_mut!(PML4);
        let pdpt = core::ptr::addr_of_mut!(PDPT);
        let pd = core::ptr::addr_of_mut!(PD);

        // Non-leaf entries must not carry PS/HUGE; only the PD leafs do.
        (*pml4).0[0] = (pdpt as u64) | BOOTSTRAP_TABLE_FLAGS;
        (*pdpt).0[0] = (pd as u64) | BOOTSTRAP_TABLE_FLAGS;

        // Identity-map 0..1 GiB with 2 MiB leaf entries.
        let mut index = 0usize;
        while index < ENTRIES {
            let physical = (index as u64) * 0x20_0000;
            (*pd).0[index] = physical | BOOTSTRAP_LEAF_FLAGS;
            index += 1;
        }

        asm!("mov cr3, {0}", in(reg) pml4 as u64, options(nostack, preserves_flags));
    }
}

/// Leaf flags for a device-MMIO 2 MiB identity leaf: supervisor-only,
/// writable, cache-disabled (PCD set, PWT clear: UC- under the default
/// PAT, matching `mmio_map::MMIO_LEAF_FLAGS` policy) and NX (W^X).
/// Requires EFER.NXE, checked by [`map_bootstrap_mmio`].
pub const MMIO_BOOTSTRAP_LEAF_FLAGS: u64 = PageFlags::PRESENT.0
    | PageFlags::WRITABLE.0
    | PageFlags::CACHE_DISABLE.0
    | PageFlags::NO_EXECUTE.0
    | HUGE_2M;

/// Dedicated PD for the one PDPT slot (outside the 0..1 GiB identity
/// branch and the PDPT[1] user window) that device MMIO may occupy.
/// PCI BARs on the QEMU pc machine live in the 3..4 GiB slot; a
/// second slot is refused rather than silently aliasing this table.
static mut MMIO_PD: Table = Table::empty();
/// PDPT slot `MMIO_PD` is installed in; `usize::MAX` = not installed.
static mut MMIO_PDPT_SLOT: usize = usize::MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MmioMapError {
    /// Address is null, beyond the representable physical range, or in
    /// PDPT[1] (the user window, never device MMIO).
    InvalidAddress,
    /// A different PDPT slot already owns the MMIO PD table.
    SlotOccupied,
    /// The bootstrap tables are not the active CR3.
    BootstrapTablesNotActive,
    /// EFER.NXE is clear; the NX leaf would fault as reserved.
    NxNotEnabled,
}

/// Pure plan for one MMIO identity leaf: `(pdpt_index, pd_index,
/// leaf_entry)` for the 2 MiB window containing `phys`. PDPT[0] is
/// already identity-mapped by the bootstrap map, so it plans to the
/// existing leaf shape and needs no install; PDPT[1] is refused.
pub const fn plan_mmio_leaf(phys: u64) -> Result<(usize, usize, u64), MmioMapError> {
    if phys == 0 || phys & !PageTableEntry::ADDRESS_MASK & !0xfff != 0 {
        return Err(MmioMapError::InvalidAddress);
    }
    let pdpt_index = ((phys >> 30) & 0x1ff) as usize;
    if pdpt_index == 1 {
        return Err(MmioMapError::InvalidAddress);
    }
    let pd_index = ((phys >> 21) & 0x1ff) as usize;
    let leaf = (phys & !0x1f_ffff) | MMIO_BOOTSTRAP_LEAF_FLAGS;
    Ok((pdpt_index, pd_index, leaf))
}

/// Identity-map the 2 MiB window containing device-MMIO `phys` into
/// the active bootstrap tables (supervisor-only, UC-, NX), so a PCI
/// BAR above 1 GiB becomes reachable at VA == PA. Idempotent for an
/// already-mapped window; a window inside the bootstrap 0..1 GiB
/// identity branch is already mapped and is a no-op success (its
/// leaf keeps bootstrap flags — callers must not assume UC- there).
/// Per-process roots do NOT inherit this mapping: device access is
/// boot/bootstrap-CR3 only until a real VM subsystem owns MMIO.
///
/// # Safety
/// Single boot CPU, interrupts masked, after
/// [`activate_bootstrap_identity_map`]. `phys` must be a real device
/// MMIO window (e.g. an assigned PCI BAR), never RAM the kernel owns.
#[cfg(all(target_arch = "x86_64", target_os = "none"))]
pub unsafe fn map_bootstrap_mmio(phys: u64) -> Result<(), MmioMapError> {
    let (pdpt_index, pd_index, leaf) = plan_mmio_leaf(phys)?;
    if pdpt_index == 0 {
        return Ok(());
    }
    unsafe {
        let pml4 = core::ptr::addr_of_mut!(PML4);
        let pdpt = core::ptr::addr_of_mut!(PDPT);
        let mmio_pd = core::ptr::addr_of_mut!(MMIO_PD);
        let cr3: u64;
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        if cr3 & PageTableEntry::ADDRESS_MASK != pml4 as u64 {
            return Err(MmioMapError::BootstrapTablesNotActive);
        }
        let efer = crate::arch::x86_64::read_msr(crate::syscall::IA32_EFER_MSR);
        if efer & (1 << 11) == 0 {
            return Err(MmioMapError::NxNotEnabled);
        }
        let slot = core::ptr::addr_of_mut!(MMIO_PDPT_SLOT);
        if *slot != usize::MAX && *slot != pdpt_index {
            return Err(MmioMapError::SlotOccupied);
        }
        let existing_branch = (*pdpt).0[pdpt_index];
        if existing_branch != 0 && existing_branch != (mmio_pd as u64) | BOOTSTRAP_TABLE_FLAGS {
            return Err(MmioMapError::SlotOccupied);
        }
        let existing_leaf = (*mmio_pd).0[pd_index];
        if existing_leaf != 0 && existing_leaf != leaf {
            return Err(MmioMapError::SlotOccupied);
        }
        // Leaf first, then publish the branch, then flush.
        (*mmio_pd).0[pd_index] = leaf;
        (*pdpt).0[pdpt_index] = (mmio_pd as u64) | BOOTSTRAP_TABLE_FLAGS;
        *slot = pdpt_index;
        asm!("mov cr3, {}", in(reg) pml4 as u64, options(nostack, preserves_flags));
    }
    Ok(())
}

/// Return the physical address encoded in a page-table entry.
pub const fn bootstrap_entry_address(entry: u64) -> u64 {
    PageTableEntry::new(entry & 0x000f_ffff_ffff_f000, PageFlags::empty()).address()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_megabyte_leafs_cover_one_gib() {
        assert_eq!(ENTRIES as u64 * 0x20_0000, 0x4000_0000);
        assert_eq!(BOOTSTRAP_TABLE_FLAGS & HUGE_2M, 0);
        assert_eq!(
            BOOTSTRAP_LEAF_FLAGS & PageFlags::PRESENT.0,
            PageFlags::PRESENT.0
        );
        assert_eq!(BOOTSTRAP_LEAF_FLAGS & HUGE_2M, HUGE_2M);
    }

    fn assert_supervisor_only(table_flags: u64, leaf_flags: u64) {
        assert!(table_flags & PageFlags::PRESENT.0 != 0);
        assert!(table_flags & PageFlags::WRITABLE.0 != 0);
        assert_eq!(table_flags & PageFlags::USER.0, 0);
        assert!(leaf_flags & HUGE_2M != 0);
        assert_eq!(leaf_flags & PageFlags::USER.0, 0);
    }

    #[test]
    fn bootstrap_identity_map_is_supervisor_only() {
        assert_supervisor_only(BOOTSTRAP_TABLE_FLAGS, BOOTSTRAP_LEAF_FLAGS);
    }

    #[test]
    fn user_cell_window_is_outside_kernel_branch_and_wx() {
        // Code/stack live in PDPT slot 1; the kernel identity branch is
        // PDPT slot 0 and stays supervisor-only.
        assert_eq!((USER_CELL_CODE_VA >> 30) & 0x1ff, 1);
        assert_eq!((USER_CELL_STACK_VA >> 30) & 0x1ff, 1);
        assert_eq!(USER_CELL_STACK_TOP, USER_CELL_STACK_VA + 0x1000);
        assert_eq!(BOOTSTRAP_TABLE_FLAGS & PageFlags::USER.0, 0);
        // W^X: code is not writable, stack is writable + NX.
        assert_eq!(USER_CELL_CODE_FLAGS & PageFlags::WRITABLE.0, 0);
        assert_ne!(USER_CELL_CODE_FLAGS & PageFlags::USER.0, 0);
        assert_ne!(USER_CELL_STACK_FLAGS & PageFlags::WRITABLE.0, 0);
        assert_ne!(USER_CELL_STACK_FLAGS & PageFlags::NO_EXECUTE.0, 0);
        assert_ne!(USER_CELL_STACK_FLAGS & PageFlags::USER.0, 0);
    }

    #[test]
    fn user_cell_plan_fails_closed() {
        let plan = plan_user_cell(0x20_0000, 0x20_1000).expect("valid frames");
        assert_eq!(plan.code_entry, 0x20_0000 | USER_CELL_CODE_FLAGS);
        assert_eq!(plan.stack_entry, 0x20_1000 | USER_CELL_STACK_FLAGS);
        for (code, stack) in [(0, 0x1000), (0x1001, 0x2000), (0x1000, 0), (0x1000, 0x2001)] {
            assert_eq!(
                plan_user_cell(code, stack),
                Err(UserCellError::InvalidFrame)
            );
        }
        assert_eq!(
            plan_user_cell(0x3000, 0x3000),
            Err(UserCellError::AliasedFrames)
        );
    }

    #[test]
    fn process_tables_map_kernel_supervisor_and_user_wx_only() {
        let plan = plan_user_cell(0x20_0000, 0x20_1000).expect("valid frames");
        let (mut pml4, mut pdpt, mut pd, mut user_pd, mut user_pt) = (
            [9u64; ENTRIES],
            [9u64; ENTRIES],
            [9u64; ENTRIES],
            [9u64; ENTRIES],
            [9u64; ENTRIES],
        );
        fill_process_tables(
            &mut pml4,
            &mut pdpt,
            &mut pd,
            &mut user_pd,
            &mut user_pt,
            [0x30_0000, 0x30_1000, 0x30_2000, 0x30_3000],
            plan,
        );
        // Root traversable to the user branch; kernel branch is not.
        assert_eq!(pml4[0], 0x30_0000 | USER_CELL_TABLE_FLAGS);
        assert_eq!(pdpt[0], 0x30_1000 | BOOTSTRAP_TABLE_FLAGS);
        assert_eq!(pdpt[0] & PageFlags::USER.0, 0);
        assert_eq!(pdpt[1], 0x30_2000 | USER_CELL_TABLE_FLAGS);
        // Kernel identity leaves: present, huge, supervisor-only.
        for (index, entry) in pd.iter().enumerate() {
            assert_eq!(*entry, ((index as u64) * 0x20_0000) | BOOTSTRAP_LEAF_FLAGS);
            assert_eq!(entry & PageFlags::USER.0, 0);
        }
        // User leaves keep W^X; nothing else is mapped anywhere.
        assert_eq!(user_pd[0], 0x30_3000 | USER_CELL_TABLE_FLAGS);
        assert_eq!(user_pt[0], 0x20_0000 | USER_CELL_CODE_FLAGS);
        assert_eq!(user_pt[1], 0x20_1000 | USER_CELL_STACK_FLAGS);
        assert!(pml4[1..].iter().all(|entry| *entry == 0));
        assert!(pdpt[2..].iter().all(|entry| *entry == 0));
        assert!(user_pd[1..].iter().all(|entry| *entry == 0));
        assert!(user_pt[2..].iter().all(|entry| *entry == 0));
        // The process root is a different table frame than bootstrap.
        assert_ne!(bootstrap_cr3(), process_cr3());
        assert_eq!(bootstrap_cr3() & 0xfff, 0);
        assert_eq!(process_cr3() & 0xfff, 0);
    }

    #[test]
    fn user_window_and_leaf_flags_are_wx() {
        assert_eq!(USER_WINDOW_BASE, USER_CELL_CODE_VA);
        assert_eq!(USER_WINDOW_END, USER_WINDOW_BASE + 64 * 4096);
        assert_eq!(USER_STACK_VA, USER_WINDOW_END - 4096);
        assert_eq!(USER_STACK_TOP, USER_WINDOW_END);
        // Window stays inside PDPT slot 1 / one PT (512 entries).
        assert_eq!((USER_WINDOW_END - 1) >> 30, 1);
        const {
            assert!(USER_WINDOW_PAGES <= ENTRIES);
        }
        // RO+X text, R rodata, RW+NX data/stack.
        assert_eq!(user_leaf_flags(false, true), USER_CELL_CODE_FLAGS);
        assert_eq!(user_leaf_flags(true, false), USER_CELL_STACK_FLAGS);
        let rodata = user_leaf_flags(false, false);
        assert_eq!(rodata & PageFlags::WRITABLE.0, 0);
        assert_ne!(rodata & PageFlags::NO_EXECUTE.0, 0);
        assert_ne!(rodata & PageFlags::USER.0, 0);
    }

    #[test]
    fn process_tables_with_user_pages_map_exactly_the_leaves() {
        let (mut pml4, mut pdpt, mut pd, mut user_pd, mut user_pt) = (
            [9u64; ENTRIES],
            [9u64; ENTRIES],
            [9u64; ENTRIES],
            [9u64; ENTRIES],
            [9u64; ENTRIES],
        );
        let leaves = [
            (0u16, 0x20_0000 | user_leaf_flags(false, true)),
            (2, 0x20_2000 | user_leaf_flags(true, false)),
            (63, 0x20_3000 | user_leaf_flags(true, false)),
        ];
        fill_process_tables_with_user_pages(
            &mut pml4,
            &mut pdpt,
            &mut pd,
            &mut user_pd,
            &mut user_pt,
            [0x30_0000, 0x30_1000, 0x30_2000, 0x30_3000],
            &leaves,
        )
        .expect("valid leaves");
        assert_eq!(user_pt[0], leaves[0].1);
        assert_eq!(user_pt[1], 0, "hole stays unmapped");
        assert_eq!(user_pt[2], leaves[1].1);
        assert_eq!(user_pt[63], leaves[2].1);
        assert!(user_pt[3..63].iter().all(|entry| *entry == 0));
        assert_eq!(
            pdpt[0] & PageFlags::USER.0,
            0,
            "kernel branch supervisor-only"
        );

        // Mapped-range walk: mapped pages yes, holes/edges no.
        let mapped =
            |buf, len| user_range_mapped_in_tables(&pml4, &pdpt, &user_pd, &user_pt, buf, len);
        assert!(mapped(USER_WINDOW_BASE, 16));
        assert!(mapped(USER_STACK_VA, 4096));
        assert!(
            mapped(USER_WINDOW_BASE, 0),
            "zero length dereferences nothing"
        );
        assert!(!mapped(USER_WINDOW_BASE + 0x1000, 16), "hole page");
        assert!(!mapped(USER_WINDOW_BASE + 0x800, 0x1000), "spans into hole");
        assert!(!mapped(0x10_0000, 16), "kernel VA");
        assert!(!mapped(USER_WINDOW_END - 4, 8), "past window end");
        assert!(!mapped(u64::MAX - 3, 8), "wrapping range");

        // Writable-range walk (Read destination): the R+X code page
        // is mapped but must refuse as a write target, the RW data
        // and stack pages accept, holes/edges still refuse.
        let writable =
            |buf, len| user_range_writable_in_tables(&pml4, &pdpt, &user_pd, &user_pt, buf, len);
        assert!(!writable(USER_WINDOW_BASE, 16), "RO+X code page");
        assert!(writable(USER_WINDOW_BASE + 0x2000, 16), "RW data page");
        assert!(writable(USER_STACK_VA, 4096), "RW stack page");
        assert!(writable(USER_WINDOW_BASE, 0), "zero length writes nothing");
        assert!(
            !writable(USER_WINDOW_BASE + 0x1f00, 0x200),
            "spans RW page into hole"
        );
        assert!(!writable(USER_WINDOW_BASE + 0x1000, 16), "hole page");
        assert!(!writable(0x10_0000, 16), "kernel VA");
    }

    #[test]
    fn process_tables_with_user_pages_fail_closed() {
        let fill = |leaves: &[(u16, u64)]| {
            let (mut pml4, mut pdpt, mut pd, mut user_pd, mut user_pt) = (
                [9u64; ENTRIES],
                [9u64; ENTRIES],
                [9u64; ENTRIES],
                [9u64; ENTRIES],
                [9u64; ENTRIES],
            );
            let result = fill_process_tables_with_user_pages(
                &mut pml4,
                &mut pdpt,
                &mut pd,
                &mut user_pd,
                &mut user_pt,
                [0x30_0000, 0x30_1000, 0x30_2000, 0x30_3000],
                leaves,
            );
            // A refused fill must not have touched the tables.
            if result.is_err() {
                assert!(pml4.iter().all(|entry| *entry == 9));
                assert!(user_pt.iter().all(|entry| *entry == 9));
            }
            result
        };
        let good = 0x20_0000 | user_leaf_flags(false, true);
        assert_eq!(
            fill(&[(64, good)]),
            Err(UserCellError::InvalidUserLeaf),
            "index past window"
        );
        assert_eq!(
            fill(&[(0, good), (0, good)]),
            Err(UserCellError::DuplicateUserPage)
        );
        // W+X leaf: writable with NX clear.
        let wx = 0x20_0000 | PageFlags::PRESENT.0 | PageFlags::WRITABLE.0 | PageFlags::USER.0;
        assert_eq!(fill(&[(0, wx)]), Err(UserCellError::InvalidUserLeaf));
        // Supervisor leaf, not-present leaf, null frame, stray bits.
        for leaf in [
            0x20_0000 | PageFlags::PRESENT.0,
            0x20_0000 | PageFlags::USER.0,
            user_leaf_flags(false, true),
            good | (1 << 9),
        ] {
            assert_eq!(fill(&[(0, leaf)]), Err(UserCellError::InvalidUserLeaf));
        }
    }

    #[test]
    fn process_slots_have_distinct_known_roots() {
        assert_eq!(PROCESS_SLOTS, 2);
        let roots = [process_cr3_slot(0), process_cr3_slot(1)];
        assert_eq!(process_cr3(), roots[0]);
        assert_ne!(roots[0], roots[1]);
        for (slot, root) in roots.iter().enumerate() {
            assert_ne!(*root, bootstrap_cr3());
            assert_eq!(root & 0xfff, 0, "CR3 is a table frame");
            assert_eq!(process_slot_of_cr3(*root), Some(slot));
            assert!(is_known_cr3(*root));
        }
        assert!(is_known_cr3(bootstrap_cr3()));
        assert_eq!(process_slot_of_cr3(bootstrap_cr3()), None);
        // Out-of-range slot and arbitrary values fail closed.
        assert_eq!(process_cr3_slot(PROCESS_SLOTS), 0);
        assert_eq!(process_slot_of_cr3(0), None);
        assert!(!is_known_cr3(0));
        assert!(!is_known_cr3(0xdead_0000));
    }

    #[test]
    fn mmio_leaf_plan_is_supervisor_uc_nx_and_fails_closed() {
        // QEMU pc-machine PCI BAR window (3..4 GiB, PDPT slot 3).
        let (pdpt, pd, leaf) = plan_mmio_leaf(0xfeb0_0000).expect("BAR window plans");
        assert_eq!((pdpt, pd), (3, 0x1f5));
        assert_eq!(
            leaf & !0x1f_ffff & PageTableEntry::ADDRESS_MASK,
            0xfea0_0000
        );
        assert_ne!(leaf & PageFlags::PRESENT.0, 0);
        assert_ne!(leaf & PageFlags::WRITABLE.0, 0);
        assert_ne!(leaf & PageFlags::CACHE_DISABLE.0, 0);
        assert_ne!(leaf & PageFlags::NO_EXECUTE.0, 0);
        assert_ne!(leaf & HUGE_2M, 0);
        assert_eq!(leaf & PageFlags::USER.0, 0);
        // Unaligned BAR offset still plans its containing window.
        assert_eq!(plan_mmio_leaf(0xfeb0_1234).unwrap().2, leaf);
        // Null, user-window slot, and unrepresentable addresses refuse.
        assert_eq!(plan_mmio_leaf(0), Err(MmioMapError::InvalidAddress));
        assert_eq!(
            plan_mmio_leaf(USER_CELL_CODE_VA),
            Err(MmioMapError::InvalidAddress)
        );
        assert_eq!(plan_mmio_leaf(1 << 52), Err(MmioMapError::InvalidAddress));
    }

    #[test]
    fn entry_address_masks_flags() {
        assert_eq!(
            bootstrap_entry_address(0x1234_5000 | BOOTSTRAP_LEAF_FLAGS),
            0x1234_5000
        );
    }
}
