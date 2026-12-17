#![no_std]

use super::pci::{ConfigSpace, PciFunction};
use super::virtio::VirtioFeatures;
use super::virtio_pci::{
    Bar, PciError, PciId, VIRTIO_VENDOR_ID, VirtioCapRegion, VirtioPciCapabilities,
    VirtioPciCapabilityPlan, VirtioPciTransport,
};
use crate::arch::x86_64::idt::Idt;
use crate::memory::kernel_page_table_build::KernelMapping;
use crate::memory::mmio_map::MmioMappingPlan;

/// Maximum number of VirtIO functions admitted by one bounded probe pass.
pub const MAX_VIRTIO_PROBES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VirtioDeviceKind {
    Unknown,
    Network,
    Block,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProbeError {
    NotVirtio,
    InvalidBar,
    UnsupportedTransport,
    CapacityExceeded,
    /// A config-space read/write failed while collecting the
    /// snapshot or sizing BARs; original BAR/command values are
    /// restored on a best-effort basis before this is returned.
    ConfigAccessFailed,
    /// A resolved config window cannot be planned into the kernel
    /// MMIO region: an I/O-space window, a virtual base outside the
    /// region, or extents that overflow the bounded region.
    MmioPlanRejected,
    /// An MSI-X config write (masked enable or function-mask
    /// clear) was issued but the live Message Control read-back
    /// did not equal the planned value (table size preserved,
    /// reserved bits zero, Enable set, Function Mask as planned).
    /// Distinct from a pre-write rejection, where nothing was
    /// written: after this error the function's interrupt state
    /// is unverified, so the caller must not program entries,
    /// unmask entries, or clear the function mask and should
    /// quarantine/disable the function through a separate path.
    MsixConfigVerificationFailed,
    /// A post-unmask re-mask of one MSI-X table entry was
    /// attempted (the entry had been unmasked, then a later
    /// verification step failed) but the re-mask could not be
    /// verified: the mask write errored, the read-back
    /// errored (including a write-only/default-deny backend),
    /// or vector control did not read back exactly 1 (still
    /// unmasked, or reserved bits set). Distinct from the
    /// original verification error, which stands only when
    /// the re-mask read back verified: after this error the
    /// entry may still be unmasked while unaccounted, so the
    /// caller must not account it, clear the function mask,
    /// or keep programming through the session (the session
    /// quarantines itself) and should keep the function mask
    /// set / disable the function through a separate path.
    MsixRemaskVerificationFailed,
    /// A post-clear re-mask of the MSI-X Function Mask was
    /// attempted (the function-mask clear had verified, then
    /// the post-clear PBA snapshot could not be captured) but
    /// the re-mask could not be verified: the masked-enable
    /// write-back errored, its read-back errored, or Message
    /// Control did not read back exactly as the masked value.
    /// Distinct from the original snapshot error, which stands
    /// only when the re-mask read back verified, and from
    /// [`ProbeError::MsixRemaskVerificationFailed`], which is
    /// one table entry: after this error the Function Mask may
    /// still be clear while the post-clear pending state is
    /// unobserved, so every IDT-bound entry may deliver and
    /// the caller must not treat the function as masked or
    /// keep operating through the session (the session
    /// quarantines itself) and should disable the function
    /// through a separate path.
    MsixFunctionMaskRemaskVerificationFailed,
}

/// Validated MMIO mapping plans for one function's resolved VirtIO
/// config windows, allocated sequentially from a caller-supplied
/// virtual base inside the kernel MMIO region. Plans only: nothing
/// is installed into a page table and no register is touched until a
/// later activation step installs `kernel_mappings` into a root and
/// the CR3 contract permits publishing that root.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioMmioPlans {
    pub common: MmioMappingPlan,
    pub notify: MmioMappingPlan,
    pub device: Option<MmioMappingPlan>,
    pub isr: Option<MmioMappingPlan>,
    /// MSI-X table/PBA plans, present exactly when the function
    /// advertises MSI-X. Planned under the same uncacheable device
    /// policy; planning maps nothing and programs no vector.
    pub msix_table: Option<MmioMappingPlan>,
    pub msix_pba: Option<MmioMappingPlan>,
}

impl VirtioMmioPlans {
    /// First virtual address past the last allocated plan, where a
    /// caller planning the next function should continue.
    pub const fn next_virtual_base(&self) -> u64 {
        // Allocation order is common, notify, device, ISR, MSI-X
        // table, MSI-X PBA; the last present plan in that order
        // bounds the allocation.
        if let Some(plan) = self.msix_pba {
            return plan.virtual_end();
        }
        if let Some(plan) = self.msix_table {
            return plan.virtual_end();
        }
        if let Some(plan) = self.isr {
            return plan.virtual_end();
        }
        if let Some(plan) = self.device {
            return plan.virtual_end();
        }
        self.notify.virtual_end()
    }

    /// The kernel-half mappings to install for these plans, written
    /// into `out` in common/notify/device/ISR/MSI-X-table/MSI-X-PBA
    /// order; returns how many entries were written.
    pub fn kernel_mappings(&self, out: &mut [KernelMapping; 6]) -> usize {
        let plans = [
            Some(self.common),
            Some(self.notify),
            self.device,
            self.isr,
            self.msix_table,
            self.msix_pba,
        ];
        let mut count = 0;
        for plan in plans.into_iter().flatten() {
            out[count] = plan.kernel_mapping();
            count += 1;
        }
        count
    }
}

/// One planned MSI-X table-entry programming sequence. Planning only:
/// no MMIO is touched and no vector is unmasked by constructing this.
/// The write order masks the entry first, then programs message
/// address/data, so a device can never fire a half-programmed vector;
/// unmasking is a separate explicit write the caller issues only after
/// the IDT handler for `vector` is installed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MsixVectorPlan {
    /// Virtual address of the 16-byte table entry inside the planned
    /// MSI-X table mapping.
    pub entry_virtual: u64,
    pub entry_index: u16,
    /// IDT vector (32..=254; 0..=31 are CPU exceptions, 255 is the
    /// spurious-interrupt vector and is never a device vector).
    pub vector: u8,
    /// xAPIC physical destination ID (0..=255). Logical/cluster
    /// destination modes are not planned: they need a destination
    /// format this layer does not own.
    pub destination_apic_id: u8,
}

impl MsixVectorPlan {
    pub fn new(
        plans: &VirtioMmioPlans,
        entry_index: u16,
        vector: u8,
        destination_apic_id: u32,
    ) -> Result<Self, ProbeError> {
        let table = plans.msix_table.ok_or(ProbeError::UnsupportedTransport)?;
        if !(32..=254).contains(&vector) || destination_apic_id > 0xFF {
            return Err(ProbeError::UnsupportedTransport);
        }
        // Entry must lie wholly inside the advertised table window
        // (window_length is table_size * 16 from the capability).
        let offset = (entry_index as u64) * 16;
        if offset
            .checked_add(16)
            .map_or(true, |end| end > table.window_length)
        {
            return Err(ProbeError::CapacityExceeded);
        }
        let entry_virtual = table
            .window_address(offset)
            .ok_or(ProbeError::MmioPlanRejected)?;
        Ok(Self {
            entry_virtual,
            entry_index,
            vector,
            destination_apic_id: destination_apic_id as u8,
        })
    }

    /// MSI message address: fixed xAPIC base, physical destination,
    /// edge-triggered fixed delivery (address bits 3/2 = 0).
    pub const fn message_address(&self) -> u32 {
        0xFEE0_0000 | ((self.destination_apic_id as u32) << 12)
    }

    /// MSI message data: fixed delivery mode, edge trigger, vector.
    pub const fn message_data(&self) -> u32 {
        self.vector as u32
    }

    /// Ordered (entry-relative offset, value) 32-bit writes:
    /// vector-control masked first, then address low/high and data.
    /// The entry stays masked after these writes.
    pub const fn masked_writes(&self) -> [(u64, u32); 4] {
        [
            (12, 1), // vector control: mask bit
            (0, self.message_address()),
            (4, 0), // message address high: below 4 GiB by construction
            (8, self.message_data()),
        ]
    }

    /// The separate unmask write (vector control = 0), as data
    /// only: issuing it through a sink requires an
    /// [`MsixUnmaskPlan`] built from an [`MsixIdtVectorProof`];
    /// the generic sink write path rejects it.
    pub const fn unmask_write(&self) -> (u64, u32) {
        (12, 0)
    }
}

/// Caller-owned 32-bit MMIO write sink. The real implementation is
/// `VolatileMsixSink`, gated on an `MsixTableActivationProof` that
/// the table mapping is installed+activated; this layer owns
/// ordering and bounds only, so it can be exercised with a fake
/// in-memory backend in tests. Returning Err stops the sequence
/// immediately.
pub trait MmioWrite32 {
    fn write32(&mut self, virtual_address: u64, value: u32) -> Result<(), ProbeError>;
}

impl MsixVectorPlan {
    /// Issue the masked programming sequence through `writer`.
    /// Re-validates that this plan's entry still lies wholly inside
    /// `plans`' MSI-X table window before the first write (a plan
    /// built against other plans, or hand-assembled, fails closed
    /// with nothing written). Writes mask-first and leaves the entry
    /// masked: unmasking is never done here, it requires the IDT
    /// handler plus installed/activated mapping at the call site.
    /// A writer error mid-sequence leaves the entry masked (the
    /// first write) and is propagated; no later write is attempted.
    pub fn execute_masked_writes<W: MmioWrite32>(
        &self,
        plans: &VirtioMmioPlans,
        writer: &mut W,
    ) -> Result<(), ProbeError> {
        let table = plans.msix_table.ok_or(ProbeError::UnsupportedTransport)?;
        let offset = (self.entry_index as u64) * 16;
        if offset
            .checked_add(16)
            .map_or(true, |end| end > table.window_length)
            || table.window_address(offset) != Some(self.entry_virtual)
            || !(32..=254).contains(&self.vector)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        for (rel, value) in self.masked_writes() {
            let address = self
                .entry_virtual
                .checked_add(rel)
                .ok_or(ProbeError::MmioPlanRejected)?;
            writer.write32(address, value)?;
        }
        Ok(())
    }
}

/// Re-validate a purported MSI-X table window and return its
/// `(virtual_base, length)`. The plan's fields are public, so a
/// hand-assembled or tampered plan must not be trusted: the window
/// must be whole 16-byte entries, dword-aligned, non-wrapping, and
/// exactly the plan `MmioMappingPlan::new` derives from its own
/// physical window and virtual base (which re-checks the MMIO
/// region, page rounding and leaf policy). Anything else fails
/// closed.
fn validate_msix_table_window(table: MmioMappingPlan) -> Result<(u64, u64), ProbeError> {
    if table.window_length < 16 || table.window_length % 16 != 0 {
        return Err(ProbeError::MmioPlanRejected);
    }
    let virtual_base = table
        .virtual_start
        .checked_add(table.window_offset)
        .ok_or(ProbeError::MmioPlanRejected)?;
    // Table offsets are 8-byte granular in the capability parser;
    // anything less aligned cannot be a real MSI-X table window.
    if virtual_base % 8 != 0 || virtual_base.checked_add(table.window_length).is_none() {
        return Err(ProbeError::MmioPlanRejected);
    }
    let physical_base = table
        .physical_start
        .checked_add(table.window_offset)
        .ok_or(ProbeError::MmioPlanRejected)?;
    match MmioMappingPlan::new(physical_base, table.window_length, table.virtual_start, &[]) {
        Ok(rederived) if rederived == table => Ok((virtual_base, table.window_length)),
        _ => Err(ProbeError::MmioPlanRejected),
    }
}

/// Re-validate a purported MSI-X Pending Bit Array window for
/// `vector_count` vectors and return its `(virtual_base, length)`.
/// Same distrust of public plan fields as
/// `validate_msix_table_window`: the window must hold exactly one
/// pending bit per vector rounded up to whole qwords, be
/// qword-aligned and non-wrapping, and equal the plan
/// `MmioMappingPlan::new` re-derives from its own physical window
/// and virtual base. Anything else fails closed.
fn validate_msix_pba_window(
    pba: MmioMappingPlan,
    vector_count: u16,
) -> Result<(u64, u64), ProbeError> {
    if !(1..=2048).contains(&vector_count)
        || pba.window_length != (vector_count as u64).div_ceil(64) * 8
    {
        return Err(ProbeError::MmioPlanRejected);
    }
    let virtual_base = pba
        .virtual_start
        .checked_add(pba.window_offset)
        .ok_or(ProbeError::MmioPlanRejected)?;
    // PBA offsets are 8-byte granular in the capability parser;
    // anything less aligned cannot be a real MSI-X PBA window.
    if virtual_base % 8 != 0 || virtual_base.checked_add(pba.window_length).is_none() {
        return Err(ProbeError::MmioPlanRejected);
    }
    let physical_base = pba
        .physical_start
        .checked_add(pba.window_offset)
        .ok_or(ProbeError::MmioPlanRejected)?;
    match MmioMappingPlan::new(physical_base, pba.window_length, pba.virtual_start, &[]) {
        Ok(rederived) if rederived == pba => Ok((virtual_base, pba.window_length)),
        _ => Err(ProbeError::MmioPlanRejected),
    }
}

/// Proof that one function's MSI-X table mapping is installed in the
/// currently active page-table root. No such token existed before
/// (the CR3 contract only checks activation preconditions), so this
/// is the gate the volatile sink requires: it has private fields, is
/// neither `Clone` nor `Copy`, and is consumed by sink construction,
/// so safe code cannot fabricate or reuse it. The `'root` lifetime
/// ties it to the activation that produced it.
pub struct MsixTableActivationProof<'root> {
    table: MmioMappingPlan,
    _root: core::marker::PhantomData<&'root ()>,
}

impl<'root> MsixTableActivationProof<'root> {
    /// Assert that `plans`' MSI-X table mapping is live.
    ///
    /// # Safety
    /// The caller must guarantee that the kernel mappings for
    /// `plans` (see `VirtioMmioPlans::kernel_mappings`) have been
    /// installed into a page-table root, that root is the currently
    /// active one on every CPU that may use the resulting sink, and
    /// the mapping stays installed and unchanged for the whole
    /// `'root` lifetime. Constructing this proof for a merely
    /// planned (not installed+activated) window, or letting the
    /// mapping be torn down while a sink built from it exists, is
    /// undefined behaviour at the first volatile write.
    pub unsafe fn assume_installed_and_activated(
        plans: &VirtioMmioPlans,
    ) -> Result<Self, ProbeError> {
        let table = plans.msix_table.ok_or(ProbeError::UnsupportedTransport)?;
        validate_msix_table_window(table)?;
        Ok(Self {
            table,
            _root: core::marker::PhantomData,
        })
    }

    /// The validated MSI-X table window this proof covers.
    pub const fn table(&self) -> MmioMappingPlan {
        self.table
    }
}

/// Sealed token authorising one backend unmask write. Its field
/// is private and it is neither `Clone` nor `Copy`, so safe code
/// outside this module cannot forge or reuse it; the only
/// constructor site is [`MsixUnmaskPlan::execute`], after the IDT
/// proof, plan and sink window have all been validated. This is
/// what stops a caller who extracted a backend from its sink
/// (e.g. via `into_backend`) from unmasking without IDT proof.
pub struct MsixUnmaskToken {
    _sealed: (),
}

/// Backend a [`MsixWindowSink`] forwards already-validated writes
/// to: `offset` is a dword-aligned byte offset wholly inside the
/// table window, and vector-control writes through
/// `write_table_dword` carry exactly the mask bit.
/// Implementations must not widen that contract.
pub trait MsixWriteBackend {
    fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError>;

    /// Read back one table dword at `offset` for verification.
    /// Default-deny: a backend that does not explicitly opt in
    /// cannot be read back, so verified programming paths fail
    /// closed instead of claiming device-side confirmation they
    /// never observed.
    fn read_table_dword(&mut self, _offset: u64) -> Result<u32, ProbeError> {
        Err(ProbeError::MmioPlanRejected)
    }

    /// Write vector control = 0 at `offset` (an entry's +12
    /// dword), unmasking that entry. Only reachable with a
    /// [`MsixUnmaskToken`], which only the IDT-gated unmask plan
    /// executor can mint. Default-deny: a backend that does not
    /// explicitly opt in can never unmask.
    fn write_table_unmask(
        &mut self,
        _offset: u64,
        _token: MsixUnmaskToken,
    ) -> Result<(), ProbeError> {
        Err(ProbeError::MmioPlanRejected)
    }
}

/// MSI-X table write sink over a validated table window. Every
/// generic write is bounds- and alignment-checked against the
/// window before reaching the backend, and a vector-control write
/// (entry offset 12) is accepted only with exactly the mask bit
/// set: through [`MmioWrite32`] this sink can mask and program
/// entries, it can never unmask one. Unmasking is a separate path
/// gated on an [`MsixIdtVectorProof`] via [`MsixUnmaskPlan`].
pub struct MsixWindowSink<B> {
    window_base: u64,
    window_length: u64,
    backend: B,
}

impl<B> MsixWindowSink<B> {
    /// Build a sink for `table`, re-validating the window (see
    /// `validate_msix_table_window`) rather than trusting its
    /// public fields.
    pub fn new(table: MmioMappingPlan, backend: B) -> Result<Self, ProbeError> {
        let (window_base, window_length) = validate_msix_table_window(table)?;
        Ok(Self {
            window_base,
            window_length,
            backend,
        })
    }

    pub const fn window_base(&self) -> u64 {
        self.window_base
    }

    pub const fn window_length(&self) -> u64 {
        self.window_length
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn into_backend(self) -> B {
        self.backend
    }
}

impl<B: MsixWriteBackend> MmioWrite32 for MsixWindowSink<B> {
    fn write32(&mut self, virtual_address: u64, value: u32) -> Result<(), ProbeError> {
        let offset = virtual_address
            .checked_sub(self.window_base)
            .ok_or(ProbeError::MmioPlanRejected)?;
        // Wholly inside the window and dword-aligned; the checked
        // end also rejects addresses past the window that wrapped.
        if offset % 4 != 0
            || offset
                .checked_add(4)
                .map_or(true, |end| end > self.window_length)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        // Vector control: mask-only. Any other value (unmask, or
        // reserved bits) is rejected before the backend sees it.
        if offset % 16 == 12 && value != 1 {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.backend.write_table_dword(offset, value)
    }
}

/// Evidence that one table entry was masked through a
/// [`MsixWindowSink`]: the vector-control mask write for exactly
/// this entry was issued through that sink's backend and the
/// backend accepted it. Private fields, neither `Clone` nor
/// `Copy`, constructible only by
/// [`MsixWindowSink::mask_entry`], so safe code cannot fabricate
/// or reuse it; [`MsixAllEntriesProof`] consumes one per masked
/// entry. It proves the mask write was issued through the sink
/// supplied, at that time only: this layer has no table read
/// path, so there is no device-side read-back confirmation, and
/// a later unmask (or another writer) can still change the
/// entry. The caller must supply the sink for the same function
/// the proof is built for and hold the function exclusively
/// until the function-mask clear has executed.
pub struct MsixMaskedEntryReceipt {
    entry_virtual: u64,
    entry_index: u16,
}

impl MsixMaskedEntryReceipt {
    pub const fn entry_virtual(&self) -> u64 {
        self.entry_virtual
    }

    pub const fn entry_index(&self) -> u16 {
        self.entry_index
    }
}

/// Evidence that one programmed MSI-X entry was read back from
/// the table and matched its plan exactly: message address
/// low/high, message data, and vector control still masked (1).
/// Private fields, neither `Clone` nor `Copy`, constructible
/// only by [`MsixWindowSink::verify_masked_entry`]. It proves
/// the table contents at read-back time only; a later writer
/// can still change the entry.
pub struct MsixEntryReadbackReceipt {
    entry_virtual: u64,
    entry_index: u16,
    vector: u8,
}

impl MsixEntryReadbackReceipt {
    pub const fn entry_virtual(&self) -> u64 {
        self.entry_virtual
    }

    pub const fn entry_index(&self) -> u16 {
        self.entry_index
    }

    pub const fn vector(&self) -> u8 {
        self.vector
    }
}

/// Evidence that one table entry was re-masked through a
/// [`MsixWindowSink`] and vector control read back exactly 1
/// (masked, no reserved bits set) afterwards. Private fields,
/// neither `Clone` nor `Copy`, constructible only by
/// [`MsixWindowSink::remask_entry_verified`], so safe code
/// cannot fabricate or reuse it. It proves the masked state
/// at read-back time only; a later unmask (or another writer)
/// can still change the entry. Unlike
/// [`MsixMaskedEntryReceipt`] (mask write issued, no
/// read-back) this is the receipt the post-unmask failure
/// paths rest on before they may claim the entry is safely
/// masked again.
pub struct MsixRemaskReadbackReceipt {
    entry_virtual: u64,
    entry_index: u16,
}

impl MsixRemaskReadbackReceipt {
    pub const fn entry_virtual(&self) -> u64 {
        self.entry_virtual
    }

    pub const fn entry_index(&self) -> u16 {
        self.entry_index
    }
}

impl<B: MsixWriteBackend> MsixWindowSink<B> {
    /// Read back the entry `vector_plan` describes and require
    /// an exact match with the masked programming sequence:
    /// address low/high, data, vector control = 1 (still
    /// masked). Fails closed when the entry lies outside this
    /// sink's window, the backend does not opt into reads
    /// (default-deny), a read errors, or any dword differs —
    /// a mismatch means the device-side table does not hold
    /// what was programmed and must not be accounted.
    pub fn verify_masked_entry(
        &mut self,
        vector_plan: &MsixVectorPlan,
    ) -> Result<MsixEntryReadbackReceipt, ProbeError> {
        let offset = (vector_plan.entry_index as u64) * 16;
        if offset
            .checked_add(16)
            .is_none_or(|end| end > self.window_length)
            || self.window_base + offset != vector_plan.entry_virtual
            || !(32..=254).contains(&vector_plan.vector)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        let expected = [
            vector_plan.message_address(),
            0,
            vector_plan.message_data(),
            1,
        ];
        for (index, want) in expected.into_iter().enumerate() {
            if self.backend.read_table_dword(offset + index as u64 * 4)? != want {
                return Err(ProbeError::MmioPlanRejected);
            }
        }
        Ok(MsixEntryReadbackReceipt {
            entry_virtual: vector_plan.entry_virtual,
            entry_index: vector_plan.entry_index,
            vector: vector_plan.vector,
        })
    }

    /// Read back vector control for the entry at
    /// `entry_virtual`/`entry_index` and require it to read
    /// exactly 0 (unmasked, no reserved bits set). Fails
    /// closed when the entry lies outside this sink's window,
    /// the backend does not opt into reads (default-deny), a
    /// read errors, or the dword differs — an unmask write
    /// that cannot be read back as 0 must not be accounted as
    /// IDT-bound.
    pub fn verify_unmasked_entry(
        &mut self,
        entry_virtual: u64,
        entry_index: u16,
    ) -> Result<(), ProbeError> {
        let offset = (entry_index as u64) * 16;
        if offset
            .checked_add(16)
            .is_none_or(|end| end > self.window_length)
            || self.window_base + offset != entry_virtual
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        if self.backend.read_table_dword(offset + 12)? != 0 {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(())
    }

    /// Re-mask the entry at `entry_virtual`/`entry_index`
    /// (vector control = 1) through this sink and require
    /// vector control to read back exactly 1 (masked, no
    /// reserved bits set) before returning the receipt.
    /// This is the verified counterpart of [`mask_entry`]
    /// for the post-unmask failure paths, where the entry
    /// was unmasked and the caller must not claim it is
    /// safely masked again on the strength of the write
    /// alone.
    ///
    /// Fails closed writing nothing with
    /// [`ProbeError::MmioPlanRejected`] when the entry does
    /// not lie wholly inside this sink's window at exactly
    /// `entry_virtual` (a foreign table's entry included).
    /// Once the mask write has been attempted, any failure —
    /// the write erroring, the backend not opting into reads
    /// (default-deny), a read error, or vector control
    /// reading back anything other than exactly 1 — is
    /// [`ProbeError::MsixRemaskVerificationFailed`]: the
    /// entry's masked state is unverified and it may still
    /// be unmasked.
    ///
    /// [`mask_entry`]: Self::mask_entry
    pub fn remask_entry_verified(
        &mut self,
        entry_virtual: u64,
        entry_index: u16,
    ) -> Result<MsixRemaskReadbackReceipt, ProbeError> {
        let offset = (entry_index as u64) * 16;
        if offset
            .checked_add(16)
            .is_none_or(|end| end > self.window_length)
            || self.window_base + offset != entry_virtual
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.backend
            .write_table_dword(offset + 12, 1)
            .map_err(|_| ProbeError::MsixRemaskVerificationFailed)?;
        match self.backend.read_table_dword(offset + 12) {
            Ok(1) => Ok(MsixRemaskReadbackReceipt {
                entry_virtual,
                entry_index,
            }),
            _ => Err(ProbeError::MsixRemaskVerificationFailed),
        }
    }

    /// Mask entry `entry_index` (vector control = 1) through
    /// this sink and return the receipt
    /// [`MsixAllEntriesProof`] requires for a masked entry.
    /// Fails closed, writing nothing, when the entry does not
    /// lie wholly inside this sink's window; a backend error is
    /// propagated and mints no receipt. Masking is the safe
    /// direction and is already reachable through the generic
    /// [`MmioWrite32`] path; this entry point exists so the
    /// write is bound to a validated entry index and recorded
    /// as evidence. It does not program message address/data:
    /// an entry that will later be unmasked still needs the
    /// masked-first programming sequence first.
    pub fn mask_entry(&mut self, entry_index: u16) -> Result<MsixMaskedEntryReceipt, ProbeError> {
        let offset = (entry_index as u64) * 16;
        if offset
            .checked_add(16)
            .is_none_or(|end| end > self.window_length)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.backend.write_table_dword(offset + 12, 1)?;
        Ok(MsixMaskedEntryReceipt {
            // Cannot wrap: the window was validated non-wrapping
            // and the entry lies wholly inside it.
            entry_virtual: self.window_base + offset,
            entry_index,
        })
    }

    /// The gated unmask write, callable only from
    /// [`MsixUnmaskPlan::execute`] (module-private): re-validates
    /// that `entry_virtual` is exactly entry `entry_index` wholly
    /// inside this sink's window, so a plan validated against one
    /// function's table cannot unmask through another function's
    /// sink, then forwards vector control = 0 with a fresh sealed
    /// token. A backend that has not opted in rejects it.
    fn write_unmask(&mut self, entry_virtual: u64, entry_index: u16) -> Result<(), ProbeError> {
        let offset = entry_virtual
            .checked_sub(self.window_base)
            .ok_or(ProbeError::MmioPlanRejected)?;
        if offset % 16 != 0
            || offset / 16 != entry_index as u64
            || offset
                .checked_add(16)
                .is_none_or(|end| end > self.window_length)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.backend
            .write_table_unmask(offset + 12, MsixUnmaskToken { _sealed: () })
    }
}

/// Volatile backend: the real MMIO writer. Its fields are private
/// and the only constructor path is
/// [`VolatileMsixSink::from_activation`], which consumes an
/// [`MsixTableActivationProof`]; without that proof this type is
/// unreachable in safe code.
pub struct VolatileMsixBackend<'root> {
    window_base: u64,
    window_length: u64,
    _root: core::marker::PhantomData<&'root ()>,
}

impl MsixWriteBackend for VolatileMsixBackend<'_> {
    fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
        // Re-check even though the sink already validated: this
        // trait method is public, so a direct call must stay
        // inside the proven window and mask-only too.
        if offset % 4 != 0
            || offset
                .checked_add(4)
                .map_or(true, |end| end > self.window_length)
            || (offset % 16 == 12 && value != 1)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        // SAFETY: `window_base + offset` lies inside the MSI-X
        // table window whose mapping the consumed activation proof
        // guarantees is installed in the active root for `'root`;
        // the address is dword-aligned and the write is exactly
        // one volatile dword, as MSI-X table programming requires.
        unsafe {
            core::ptr::write_volatile((self.window_base + offset) as *mut u32, value);
        }
        Ok(())
    }

    fn read_table_dword(&mut self, offset: u64) -> Result<u32, ProbeError> {
        // Same re-check as the write path: direct trait calls
        // stay inside the proven window, dword-aligned.
        if offset % 4 != 0
            || offset
                .checked_add(4)
                .map_or(true, |end| end > self.window_length)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        // SAFETY: as `write_table_dword` above; exactly one
        // volatile dword read inside the proven table window.
        Ok(unsafe { core::ptr::read_volatile((self.window_base + offset) as *const u32) })
    }

    fn write_table_unmask(
        &mut self,
        offset: u64,
        _token: MsixUnmaskToken,
    ) -> Result<(), ProbeError> {
        // The token proves the IDT gate was passed; still re-check
        // the offset on direct trait calls: it must be exactly a
        // vector-control dword wholly inside the proven window.
        if offset % 16 != 12
            || offset
                .checked_add(4)
                .is_none_or(|end| end > self.window_length)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        // SAFETY: as `write_table_dword` above, plus the sealed
        // token guarantees an `MsixIdtVectorProof` for this
        // entry's vector was validated by the unmask plan executor
        // before this write could be reached.
        unsafe {
            core::ptr::write_volatile((self.window_base + offset) as *mut u32, 0);
        }
        Ok(())
    }
}

/// The gated volatile MSI-X sink: an [`MsixWindowSink`] whose
/// backend performs real volatile MMIO writes. Constructible only
/// from an [`MsixTableActivationProof`].
pub type VolatileMsixSink<'root> = MsixWindowSink<VolatileMsixBackend<'root>>;

impl<'root> MsixWindowSink<VolatileMsixBackend<'root>> {
    /// Build the volatile sink, consuming the activation proof so
    /// one proof yields exactly one sink. The window is
    /// re-validated; a proof over a tampered window fails closed.
    pub fn from_activation(proof: MsixTableActivationProof<'root>) -> Result<Self, ProbeError> {
        let (window_base, window_length) = validate_msix_table_window(proof.table)?;
        Ok(Self {
            window_base,
            window_length,
            backend: VolatileMsixBackend {
                window_base,
                window_length,
                _root: core::marker::PhantomData,
            },
        })
    }
}

/// Backend a [`MsixPbaWindowSink`] forwards already-validated
/// Pending Bit Array reads to: `offset` is a qword-aligned byte
/// offset wholly inside the PBA window. The PBA is read-only
/// device state (one pending bit per vector, set by the device
/// while delivery is masked or otherwise blocked), so this
/// trait deliberately has no write method. Default-deny: a
/// backend that does not explicitly opt in cannot be read back,
/// so PBA verification fails closed instead of claiming
/// device-side pending state it never observed.
pub trait MsixPbaReadBackend {
    fn read_pba_qword(&mut self, _offset: u64) -> Result<u64, ProbeError> {
        Err(ProbeError::MmioPlanRejected)
    }
}

/// Evidence that the whole Pending Bit Array was read back
/// through a [`MsixPbaWindowSink`] and validated: every qword
/// read succeeded and the reserved bits past `vector_count` in
/// the last qword read as zero. Private fields, neither `Clone`
/// nor `Copy`, constructible only by
/// [`MsixPbaWindowSink::read_pending_snapshot`]. It proves the
/// pending state at read-back time only; the device updates the
/// PBA asynchronously, so bits can change immediately after.
pub struct MsixPbaReadbackReceipt {
    vector_count: u16,
    pending_count: u16,
}

impl MsixPbaReadbackReceipt {
    pub const fn vector_count(&self) -> u16 {
        self.vector_count
    }

    /// Vectors whose pending bit read as set in the snapshot.
    /// A masked entry with a pending bit is normal device
    /// behaviour, not an error; callers decide what a nonzero
    /// count means for their sequencing.
    pub const fn pending_count(&self) -> u16 {
        self.pending_count
    }
}

/// MSI-X Pending Bit Array read sink over a validated PBA
/// window bound to one vector count. Read-only by construction:
/// there is no write path to the PBA through this type.
pub struct MsixPbaWindowSink<B> {
    window_base: u64,
    window_length: u64,
    vector_count: u16,
    backend: B,
}

impl<B> MsixPbaWindowSink<B> {
    /// Build a sink for `pba`, re-validating the window against
    /// `vector_count` (see `validate_msix_pba_window`) rather
    /// than trusting its public fields.
    pub fn new(pba: MmioMappingPlan, vector_count: u16, backend: B) -> Result<Self, ProbeError> {
        let (window_base, window_length) = validate_msix_pba_window(pba, vector_count)?;
        Ok(Self {
            window_base,
            window_length,
            vector_count,
            backend,
        })
    }

    pub const fn window_base(&self) -> u64 {
        self.window_base
    }

    pub const fn window_length(&self) -> u64 {
        self.window_length
    }

    pub const fn vector_count(&self) -> u16 {
        self.vector_count
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn into_backend(self) -> B {
        self.backend
    }
}

impl<B: MsixPbaReadBackend> MsixPbaWindowSink<B> {
    /// Reserved bits past the vector count in the last PBA
    /// qword must read as zero; a device (or a wrong window)
    /// reporting them set is not the PBA this sink validated.
    fn check_reserved_bits(&self, qword_index: u64, value: u64) -> Result<(), ProbeError> {
        let remainder = self.vector_count as u64 % 64;
        if remainder != 0 && qword_index == self.window_length / 8 - 1 {
            let valid_mask = (1u64 << remainder) - 1;
            if value & !valid_mask != 0 {
                return Err(ProbeError::MmioPlanRejected);
            }
        }
        Ok(())
    }

    /// Read the whole PBA into `out` (exactly one qword per 64
    /// vectors, bit `i % 64` of qword `i / 64` is entry `i`'s
    /// pending bit) and return the read-back receipt. Fails
    /// closed when `out` is not exactly the PBA qword count
    /// (nothing is read), the backend does not opt into reads
    /// (default-deny), a read errors, or reserved bits past
    /// the vector count read as set; on failure `out` may hold
    /// a partial snapshot and is not evidence of anything.
    pub fn read_pending_snapshot(
        &mut self,
        out: &mut [u64],
    ) -> Result<MsixPbaReadbackReceipt, ProbeError> {
        if out.len() as u64 != self.window_length / 8 {
            return Err(ProbeError::MmioPlanRejected);
        }
        let mut pending_count: u16 = 0;
        for (index, slot) in out.iter_mut().enumerate() {
            let value = self.backend.read_pba_qword(index as u64 * 8)?;
            self.check_reserved_bits(index as u64, value)?;
            // At most 2048 vectors, so the count fits u16.
            pending_count += value.count_ones() as u16;
            *slot = value;
        }
        Ok(MsixPbaReadbackReceipt {
            vector_count: self.vector_count,
            pending_count,
        })
    }

    /// Read back entry `entry_index`'s pending bit. Fails
    /// closed for an out-of-range entry (nothing is read), a
    /// default-deny/erroring backend, or reserved bits set in
    /// the containing qword.
    pub fn entry_pending(&mut self, entry_index: u16) -> Result<bool, ProbeError> {
        if entry_index >= self.vector_count {
            return Err(ProbeError::MmioPlanRejected);
        }
        let qword_index = entry_index as u64 / 64;
        let value = self.backend.read_pba_qword(qword_index * 8)?;
        self.check_reserved_bits(qword_index, value)?;
        Ok(value & (1u64 << (entry_index % 64)) != 0)
    }
}

/// Proof that one function's MSI-X PBA mapping is installed in
/// the currently active page-table root: the PBA counterpart of
/// [`MsixTableActivationProof`], with the same private-field,
/// non-`Clone`/non-`Copy`, consumed-on-construction discipline.
pub struct MsixPbaActivationProof<'root> {
    pba: MmioMappingPlan,
    vector_count: u16,
    _root: core::marker::PhantomData<&'root ()>,
}

impl<'root> MsixPbaActivationProof<'root> {
    /// Assert that `plans`' MSI-X PBA mapping is live.
    ///
    /// # Safety
    /// The caller must guarantee that the kernel mappings for
    /// `plans` (see `VirtioMmioPlans::kernel_mappings`) have
    /// been installed into a page-table root, that root is the
    /// currently active one on every CPU that may use the
    /// resulting sink, and the mapping stays installed and
    /// unchanged for the whole `'root` lifetime. Constructing
    /// this proof for a merely planned (not
    /// installed+activated) window, or letting the mapping be
    /// torn down while a sink built from it exists, is
    /// undefined behaviour at the first volatile read.
    pub unsafe fn assume_installed_and_activated(
        plans: &VirtioMmioPlans,
        vector_count: u16,
    ) -> Result<Self, ProbeError> {
        let pba = plans.msix_pba.ok_or(ProbeError::UnsupportedTransport)?;
        validate_msix_pba_window(pba, vector_count)?;
        Ok(Self {
            pba,
            vector_count,
            _root: core::marker::PhantomData,
        })
    }

    /// The validated MSI-X PBA window this proof covers.
    pub const fn pba(&self) -> MmioMappingPlan {
        self.pba
    }

    pub const fn vector_count(&self) -> u16 {
        self.vector_count
    }
}

/// Volatile PBA backend: the real MMIO reader. Its fields are
/// private and the only constructor path is
/// [`VolatileMsixPbaSink::from_activation`], which consumes an
/// [`MsixPbaActivationProof`]; without that proof this type is
/// unreachable in safe code.
pub struct VolatileMsixPbaBackend<'root> {
    window_base: u64,
    window_length: u64,
    _root: core::marker::PhantomData<&'root ()>,
}

impl MsixPbaReadBackend for VolatileMsixPbaBackend<'_> {
    fn read_pba_qword(&mut self, offset: u64) -> Result<u64, ProbeError> {
        // Re-check even though the sink already validated: this
        // trait method is public, so a direct call must stay
        // inside the proven window and qword-aligned too.
        if offset % 8 != 0
            || offset
                .checked_add(8)
                .map_or(true, |end| end > self.window_length)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        // SAFETY: `window_base + offset` lies inside the MSI-X
        // PBA window whose mapping the consumed activation
        // proof guarantees is installed in the active root for
        // `'root`; the address is qword-aligned and the read is
        // exactly one volatile qword, as PBA reads require.
        Ok(unsafe { core::ptr::read_volatile((self.window_base + offset) as *const u64) })
    }
}

/// The gated volatile MSI-X PBA sink: an [`MsixPbaWindowSink`]
/// whose backend performs real volatile MMIO reads.
/// Constructible only from an [`MsixPbaActivationProof`].
pub type VolatileMsixPbaSink<'root> = MsixPbaWindowSink<VolatileMsixPbaBackend<'root>>;

impl<'root> MsixPbaWindowSink<VolatileMsixPbaBackend<'root>> {
    /// Build the volatile sink, consuming the activation proof
    /// so one proof yields exactly one sink. The window is
    /// re-validated; a proof over a tampered window fails
    /// closed.
    pub fn from_activation(proof: MsixPbaActivationProof<'root>) -> Result<Self, ProbeError> {
        let (window_base, window_length) = validate_msix_pba_window(proof.pba, proof.vector_count)?;
        Ok(Self {
            window_base,
            window_length,
            vector_count: proof.vector_count,
            backend: VolatileMsixPbaBackend {
                window_base,
                window_length,
                _root: core::marker::PhantomData,
            },
        })
    }
}

/// Proof that an IDT handler for one MSI-X vector is installed and
/// loaded, so unmasking that vector cannot deliver an interrupt to
/// a missing gate. Private fields, neither `Clone` nor `Copy`,
/// consumed by [`MsixUnmaskPlan::new`]: safe code cannot fabricate
/// or reuse it. The `'idt` lifetime ties it to a shared borrow of
/// the IDT, so safe code cannot remove or replace the handler
/// (`set_handler` needs `&mut Idt`) while the proof or a plan built
/// from it exists.
pub struct MsixIdtVectorProof<'idt> {
    vector: u8,
    _idt: core::marker::PhantomData<&'idt Idt>,
}

impl<'idt> MsixIdtVectorProof<'idt> {
    /// Assert that `idt`'s handler for `vector` is live. The
    /// vector range (32..=254) and the presence of a handler in
    /// `idt` are checked here and fail closed; what cannot be
    /// checked from this layer is the caller's assertion below.
    ///
    /// # Safety
    /// The caller must guarantee that `idt` is the IDT actually
    /// loaded (`lidt`) on every CPU that may receive this vector
    /// (the MSI destination APIC), that it stays loaded and the
    /// handler stays valid for the whole `'idt` lifetime, and that
    /// the handler can service the device interrupt (including
    /// EOI). Minting this proof for an IDT that is merely built
    /// but not loaded, or unloading/replacing it while an unmask
    /// plan built from the proof exists, can deliver an interrupt
    /// to a missing or wrong gate.
    pub unsafe fn assume_handler_loaded(idt: &'idt Idt, vector: u8) -> Result<Self, ProbeError> {
        if !(32..=254).contains(&vector) || !idt.is_present(vector) {
            return Err(ProbeError::UnsupportedTransport);
        }
        Ok(Self {
            vector,
            _idt: core::marker::PhantomData,
        })
    }

    /// The vector this proof covers.
    pub const fn vector(&self) -> u8 {
        self.vector
    }
}

/// One validated MSI-X unmask: entry, vector and the IDT proof for
/// exactly that vector, bound together. Constructible only from a
/// [`MsixVectorPlan`], the function's plans and an
/// [`MsixIdtVectorProof`] whose vector matches the plan's; fields
/// are private and it is neither `Clone` nor `Copy`.
/// [`execute`](Self::execute) consumes it, so one proof yields at
/// most one unmask write.
///
/// This validates addressing and the IDT gate only. It does not
/// verify device-side state: the caller must have programmed the
/// entry masked-first (`execute_masked_writes`), and the
/// function's MSI-X enable / function-mask bits are the separate
/// config-space step planned by [`MsixConfigEnablePlan`], which
/// keeps the function mask set — so an entry unmask alone still
/// cannot deliver until [`MsixFunctionMaskClearPlan`] executes
/// behind an [`MsixAllEntriesProof`], for which
/// [`execute_with_receipt`](Self::execute_with_receipt) provides
/// the IDT-bound disposition of this entry.
pub struct MsixUnmaskPlan<'idt> {
    entry_virtual: u64,
    entry_index: u16,
    vector: u8,
    _proof: MsixIdtVectorProof<'idt>,
}

impl<'idt> MsixUnmaskPlan<'idt> {
    /// Bind `proof` to `plan`'s entry in `plans`' MSI-X table.
    /// Fails closed, consuming the proof, when the proof covers a
    /// different vector, the table window does not re-validate, or
    /// the entry does not lie wholly inside it at the planned
    /// address (hand-assembled or cross-function plans included).
    pub fn new(
        plan: &MsixVectorPlan,
        plans: &VirtioMmioPlans,
        proof: MsixIdtVectorProof<'idt>,
    ) -> Result<Self, ProbeError> {
        let table = plans.msix_table.ok_or(ProbeError::UnsupportedTransport)?;
        validate_msix_table_window(table)?;
        let offset = (plan.entry_index as u64) * 16;
        if proof.vector != plan.vector
            || !(32..=254).contains(&plan.vector)
            || offset
                .checked_add(16)
                .is_none_or(|end| end > table.window_length)
            || table.window_address(offset) != Some(plan.entry_virtual)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(Self {
            entry_virtual: plan.entry_virtual,
            entry_index: plan.entry_index,
            vector: plan.vector,
            _proof: proof,
        })
    }

    pub const fn entry_virtual(&self) -> u64 {
        self.entry_virtual
    }

    pub const fn entry_index(&self) -> u16 {
        self.entry_index
    }

    pub const fn vector(&self) -> u8 {
        self.vector
    }

    /// Issue the single unmask write (vector control = 0) through
    /// the gated sink, consuming the plan and its proof. The sink
    /// re-validates the entry against its own window, so a sink
    /// for a different table rejects it with nothing written; a
    /// backend that has not opted into unmasking also rejects it,
    /// leaving the entry masked. Masking again afterwards stays
    /// available through the ordinary masked write path.
    pub fn execute<B: MsixWriteBackend>(
        self,
        sink: &mut MsixWindowSink<B>,
    ) -> Result<(), ProbeError> {
        self.execute_with_receipt(sink).map(|_| ())
    }

    /// Like [`execute`](Self::execute), but on success returns
    /// the [`MsixUnmaskReceipt`] [`MsixAllEntriesProof`]
    /// requires for an IDT-bound entry. A rejected unmask (wrong
    /// sink, default-deny backend) mints no receipt and leaves
    /// the entry masked.
    pub fn execute_with_receipt<B: MsixWriteBackend>(
        self,
        sink: &mut MsixWindowSink<B>,
    ) -> Result<MsixUnmaskReceipt<'idt>, ProbeError> {
        sink.write_unmask(self.entry_virtual, self.entry_index)?;
        Ok(MsixUnmaskReceipt {
            entry_virtual: self.entry_virtual,
            entry_index: self.entry_index,
            vector: self.vector,
            _idt: core::marker::PhantomData,
        })
    }

    /// Like [`execute_with_receipt`](Self::execute_with_receipt),
    /// plus table read-back: vector control must read exactly 0
    /// after the unmask write before a receipt is minted. If
    /// the read-back fails (write-only backend, read error, or
    /// the entry still reads masked/reserved bits set), the
    /// entry is re-masked with read-back verification
    /// ([`MsixWindowSink::remask_entry_verified`]: vector
    /// control must read back exactly 1) — the safe direction,
    /// proven rather than assumed — and the original read-back
    /// error is returned with no receipt, so the caller can
    /// retry with a fresh proof or account the entry as
    /// masked. If the re-mask itself cannot be verified, the
    /// error escalates to
    /// [`ProbeError::MsixRemaskVerificationFailed`] instead:
    /// the entry was unmasked and may still be, so no caller
    /// may treat it as safely masked or retry it as though
    /// nothing happened.
    pub fn execute_with_verified_receipt<B: MsixWriteBackend>(
        self,
        sink: &mut MsixWindowSink<B>,
    ) -> Result<MsixUnmaskReceipt<'idt>, ProbeError> {
        sink.write_unmask(self.entry_virtual, self.entry_index)?;
        if let Err(error) = sink.verify_unmasked_entry(self.entry_virtual, self.entry_index) {
            // Verified re-mask: the original error stands only
            // once vector control reads back exactly masked.
            // Any re-mask failure (the window was already
            // validated by the unmask write above, so this is
            // a post-write failure) escalates, and no receipt
            // is minted either way.
            return match sink.remask_entry_verified(self.entry_virtual, self.entry_index) {
                Ok(_) => Err(error),
                Err(_) => Err(ProbeError::MsixRemaskVerificationFailed),
            };
        }
        Ok(MsixUnmaskReceipt {
            entry_virtual: self.entry_virtual,
            entry_index: self.entry_index,
            vector: self.vector,
            _idt: core::marker::PhantomData,
        })
    }
}

/// Evidence that one table entry was unmasked through the
/// IDT-gated path: an [`MsixUnmaskPlan`] bound to an
/// [`MsixIdtVectorProof`] for exactly this entry's vector
/// executed its single vector-control write through a sink for
/// this entry's table. Private fields, neither `Clone` nor
/// `Copy`, constructible only by
/// [`MsixUnmaskPlan::execute_with_receipt`], so safe code
/// cannot fabricate or reuse it; [`MsixAllEntriesProof`]
/// consumes one per IDT-bound entry. The `'idt` lifetime ties
/// it to the IDT borrow the proof was minted from, so safe code
/// cannot remove the handler while the receipt (or a proof or
/// clear plan built from it) exists. It proves the unmask write
/// was issued through the sink supplied, at that time only:
/// there is no table read-back, and a later mask write or
/// another writer can still change the entry, so the caller
/// must hold the function exclusively until the function-mask
/// clear has executed.
pub struct MsixUnmaskReceipt<'idt> {
    entry_virtual: u64,
    entry_index: u16,
    vector: u8,
    _idt: core::marker::PhantomData<&'idt Idt>,
}

impl MsixUnmaskReceipt<'_> {
    pub const fn entry_virtual(&self) -> u64 {
        self.entry_virtual
    }

    pub const fn entry_index(&self) -> u16 {
        self.entry_index
    }

    /// The IDT vector the consumed proof covered.
    pub const fn vector(&self) -> u8 {
        self.vector
    }
}

/// One validated MSI-X config-space enable, as data only: the
/// single 16-bit Message Control write that sets Enable (bit 15)
/// while keeping Function Mask (bit 14) set. Planning only — no
/// config-space or MMIO write is performed by constructing this,
/// and nothing here has been executed on hardware.
///
/// The function mask is deliberately kept set rather than cleared
/// as a final step of this plan. Clearing it is a *global* unmask:
/// every table entry whose per-vector mask is clear — including
/// stale entries firmware may have left programmed — could then
/// deliver. Fail-closed means this plan never clears it: that is
/// [`MsixFunctionMaskClearPlan`], gated on an
/// [`MsixAllEntriesProof`] that every entry is either masked or
/// IDT-bound and on this plan's enable receipt, issued only
/// after the masked enable, masked-first entry programming, and
/// per-vector IDT proofs.
///
/// The snapshot this plan was built from is stale by execution
/// time, so [`execute_masked_enable`](Self::execute_masked_enable)
/// re-reads the capability header and Message Control live,
/// rejects if the table size or reserved bits changed, issues
/// the write as a 16-bit config access (not a dword that could
/// clobber the capability header), and reads back to verify
/// Enable + Function Mask both read as set before returning a
/// receipt. The caller must still ensure neither legacy INTx
/// nor MSI is in use for the function (enabling MSI-X
/// supersedes both), that the sink addresses the same function
/// this plan was built from, and that it holds the function
/// exclusively across the re-read/write/read-back sequence. If
/// firmware left the function enabled and unmasked, the planned
/// write re-masks it — the safe direction — but only the live
/// re-read can show that.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MsixConfigEnablePlan {
    capability_offset: u16,
    vector_count: u16,
    initial_message_control: u16,
}

impl MsixConfigEnablePlan {
    /// Validate the MSI-X capability at `capability_offset` in a
    /// 256-byte config-space snapshot against `plans` and plan
    /// the masked enable. Fails closed when the offset is not a
    /// dword-aligned standard-capability offset whose 12-byte
    /// structure fits the snapshot, the capability ID is not
    /// MSI-X (0x11), the next pointer is misaligned, below the
    /// capability area, or lands inside this structure, Message
    /// Control reserved bits 13:11 are nonzero, `plans` carries
    /// no MSI-X table/PBA, or the advertised table size
    /// (bits 10:0, vectors − 1) disagrees with the planned table
    /// window (`vectors * 16` bytes) or PBA window (one pending
    /// bit per vector, rounded up to whole qwords).
    pub fn new(
        config: &[u8],
        capability_offset: u16,
        plans: &VirtioMmioPlans,
    ) -> Result<Self, ProbeError> {
        let at = capability_offset as usize;
        if config.len() < 256
            || capability_offset % 4 != 0
            || !(0x40..=0xf4).contains(&capability_offset)
            || config[at] != 0x11
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let next = config[at + 1] as u16;
        if next != 0
            && (next % 4 != 0
                || next < 0x40
                || (capability_offset..capability_offset + 12).contains(&next))
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let control = u16::from_le_bytes([config[at + 2], config[at + 3]]);
        if control & 0x3800 != 0 {
            return Err(ProbeError::UnsupportedTransport);
        }
        let vector_count = (control & 0x07ff) + 1;
        let table = plans.msix_table.ok_or(ProbeError::UnsupportedTransport)?;
        let pba = plans.msix_pba.ok_or(ProbeError::UnsupportedTransport)?;
        validate_msix_table_window(table)?;
        validate_msix_pba_window(pba, vector_count)?;
        if table.window_length != vector_count as u64 * 16
            || pba.window_length != (vector_count as u64).div_ceil(64) * 8
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(Self {
            capability_offset,
            vector_count,
            initial_message_control: control,
        })
    }

    pub const fn capability_offset(&self) -> u16 {
        self.capability_offset
    }

    /// Config offset of the Message Control register.
    pub const fn message_control_offset(&self) -> u16 {
        self.capability_offset + 2
    }

    /// Advertised table size in vectors (1..=2048), cross-checked
    /// against the planned table/PBA windows at construction.
    pub const fn vector_count(&self) -> u16 {
        self.vector_count
    }

    /// Enable bit as found in the snapshot. Not device truth: a
    /// future executor must re-read it live (see type docs).
    pub const fn initial_enabled(&self) -> bool {
        self.initial_message_control & 0x8000 != 0
    }

    /// Function-mask bit as found in the snapshot; same staleness
    /// caveat as [`initial_enabled`](Self::initial_enabled).
    pub const fn initial_function_masked(&self) -> bool {
        self.initial_message_control & 0x4000 != 0
    }

    /// The one planned config write, as `(offset, value)` for a
    /// 16-bit access: table-size bits preserved exactly as
    /// advertised, reserved bits zero, Enable and Function Mask
    /// both set. There is intentionally no function-mask-clear
    /// write on this plan (see type docs).
    pub const fn masked_enable_write(&self) -> (u16, u16) {
        (
            self.message_control_offset(),
            (self.vector_count - 1) | 0xc000,
        )
    }

    /// Execute the masked enable through `sink`, the caller's
    /// 16-bit config-space access path for this one function.
    ///
    /// Sequence, fail-closed at each step: re-read the capability
    /// header live and reject (nothing written) if it is no
    /// longer an MSI-X capability with a sane next pointer;
    /// re-read Message Control live and reject (nothing written)
    /// if reserved bits are set or the advertised table size no
    /// longer matches this plan; issue exactly the one planned
    /// 16-bit write (Enable set, Function Mask kept set — this
    /// executor has no mask-clear write); read Message Control
    /// back and require it to equal the planned value exactly,
    /// otherwise [`ProbeError::MsixConfigVerificationFailed`].
    /// A sink error is propagated as-is; an error returned after
    /// the write was issued (write or read-back failure) leaves
    /// the function's state unverified, exactly like a read-back
    /// mismatch, and must be treated the same way.
    ///
    /// The live Enable/Function-Mask bits may hold any
    /// combination: disabled, already masked-enabled (the write
    /// is then idempotent), or firmware-left enabled+unmasked
    /// (the write re-masks — the safe direction). What the
    /// caller must guarantee, because this layer cannot check
    /// it: `sink` addresses the same function this plan was
    /// built from, the caller holds that function exclusively
    /// for the whole sequence (no concurrent config writer can
    /// interleave between re-read and write), and neither legacy
    /// INTx nor MSI is in use for the function. Not yet executed
    /// on real hardware: the CF8/CFC backend
    /// ([`PciCf8ConfigSink`], driven through
    /// [`MsixMaskedEnablePath`]) is not hardware/QEMU-verified,
    /// so this is exercised only against fake sinks.
    pub fn execute_masked_enable<S: MsixConfigSink>(
        &self,
        sink: &mut S,
    ) -> Result<MsixConfigEnableReceipt, ProbeError> {
        // Plan fields are private and validated at construction;
        // re-check anyway so the executor never trusts a plan
        // value it has not itself bounded.
        if self.capability_offset % 4 != 0
            || !(0x40..=0xf4).contains(&self.capability_offset)
            || !(1..=2048).contains(&self.vector_count)
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let header = sink.read_config16(self.capability_offset)?;
        let next = (header >> 8) as u16;
        if header as u8 != 0x11
            || (next != 0
                && (next % 4 != 0
                    || next < 0x40
                    || (self.capability_offset..self.capability_offset + 12).contains(&next)))
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let (offset, value) = self.masked_enable_write();
        let live = sink.read_config16(offset)?;
        if live & 0x3800 != 0 || live & 0x07ff != self.vector_count - 1 {
            return Err(ProbeError::UnsupportedTransport);
        }
        sink.write_config16(offset, value, MsixConfigWriteToken { _sealed: () })?;
        let readback = sink.read_config16(offset)?;
        if readback != value {
            return Err(ProbeError::MsixConfigVerificationFailed);
        }
        Ok(MsixConfigEnableReceipt {
            capability_offset: self.capability_offset,
            vector_count: self.vector_count,
            live_message_control: live,
            readback_message_control: readback,
        })
    }
}

/// Sealed token authorising one MSI-X config-space write. Its
/// field is private and it is neither `Clone` nor `Copy`, so
/// safe code outside this module cannot forge or reuse it; the
/// only constructor sites are the two gated executors,
/// [`MsixConfigEnablePlan::execute_masked_enable`] and
/// [`MsixFunctionMaskClearPlan::execute`], each after its live
/// header/control re-validation, plus the session full-clear
/// flow's verified function-mask re-mask
/// ([`MsixEntryProgrammingSession::execute_function_mask_clear_full_flow`]),
/// which writes only the masked-enable value back after a
/// verified clear whose post-clear PBA snapshot failed. This
/// is what stops a caller holding a sink from writing Message
/// Control directly — in particular from clearing the Function
/// Mask without the all-entries proof — bypassing the plan
/// executors and their read-back verification.
pub struct MsixConfigWriteToken {
    _sealed: (),
}

/// Caller-owned 16-bit config-space sink for one PCI function,
/// the access path the gated config executors
/// ([`MsixConfigEnablePlan::execute_masked_enable`] and
/// [`MsixFunctionMaskClearPlan::execute`]) drive.
/// Implementations must perform true 16-bit accesses
/// (a dword access at the Message Control offset could clobber
/// the capability header or Table Offset register) against the
/// one function the plan was built from, and must not widen
/// that contract. The write side is default-deny, like
/// [`MsixWriteBackend::write_table_unmask`]: a backend that
/// does not explicitly opt in can never write, and opting in
/// still requires the sealed [`MsixConfigWriteToken`] only the
/// executors (and the session full-clear flow's re-mask) mint,
/// so the only values ever written through this trait in safe
/// code are the planned masked-enable value — including when
/// it is written back as the re-mask — and, behind the
/// all-entries proof, the planned function-mask-clear value.
pub trait MsixConfigSink {
    fn read_config16(&mut self, offset: u16) -> Result<u16, ProbeError>;

    /// Write `value` as one 16-bit config access at `offset`.
    /// Only reachable with a [`MsixConfigWriteToken`], which
    /// only the gated config executors can mint.
    fn write_config16(
        &mut self,
        _offset: u16,
        _value: u16,
        _token: MsixConfigWriteToken,
    ) -> Result<(), ProbeError> {
        Err(ProbeError::MmioPlanRejected)
    }
}

/// PCI configuration mechanism #1 address for one 16-bit access:
/// enable bit + bus/device/function + dword-aligned register.
/// `None` for an out-of-range device/function or an offset that is
/// not an even byte offset inside the 256-byte legacy config
/// space — mechanism #1 cannot reach extended config space, and
/// an odd offset cannot be one true 16-bit access.
pub fn pci_cf8_address(bus: u8, device: u8, function: u8, offset: u16) -> Option<u32> {
    if device >= 32 || function >= 8 || offset >= 256 || offset % 2 != 0 {
        return None;
    }
    Some(
        0x8000_0000
            | ((bus as u32) << 16)
            | ((device as u32) << 11)
            | ((function as u32) << 8)
            | ((offset as u32) & 0xFC),
    )
}

/// Data port for a 16-bit access at `offset`: CFC plus the byte
/// lane inside the addressed dword (0 or 2 for an even offset).
pub fn pci_cfc_port16(offset: u16) -> u16 {
    0xCFC + (offset & 0x2)
}

/// Real 16-bit config-space backend for one PCI function over
/// mechanism #1 (CF8/CFC port I/O), the platform sink the gated
/// MSI-X config executors drive. Reads/writes are true 16-bit
/// `inw`/`outw` accesses at the addressed byte lane, never dword
/// accesses that could clobber neighbouring registers.
///
/// Not hardware/QEMU-verified yet: the encoding and validation are
/// unit-tested, the port I/O path compiles only for x86_64
/// non-test builds and has not run on a machine.
pub struct PciCf8ConfigSink {
    bus: u8,
    device: u8,
    function: u8,
}

impl PciCf8ConfigSink {
    /// Bind to `function`'s bus/device/function.
    ///
    /// # Safety
    /// The caller must guarantee exclusive ownership of that PCI
    /// function for the sink's lifetime and that no other code
    /// (including interrupt handlers) performs CF8/CFC accesses
    /// concurrently: mechanism #1 is a global two-step latch, so
    /// an interleaved access would redirect this sink's data-port
    /// access to a different function/register. The caller must
    /// also guarantee port I/O is permitted at the current
    /// privilege level and the platform implements mechanism #1.
    pub unsafe fn new(function: &PciFunction) -> Result<Self, ProbeError> {
        if function.device >= 32 || function.function >= 8 {
            return Err(ProbeError::ConfigAccessFailed);
        }
        Ok(Self {
            bus: function.bus,
            device: function.device,
            function: function.function,
        })
    }

    fn address(&self, offset: u16) -> Result<u32, ProbeError> {
        pci_cf8_address(self.bus, self.device, self.function, offset)
            .ok_or(ProbeError::ConfigAccessFailed)
    }
}

#[cfg(all(target_arch = "x86_64", not(test)))]
fn cf8_read16(address: u32, port: u16) -> u16 {
    let value: u16;
    unsafe {
        core::arch::asm!("out dx, eax", in("dx") 0xCF8u16, in("eax") address,
            options(nomem, nostack, preserves_flags));
        core::arch::asm!("in ax, dx", in("dx") port, out("ax") value,
            options(nomem, nostack, preserves_flags));
    }
    value
}

#[cfg(all(target_arch = "x86_64", not(test)))]
fn cf8_write16(address: u32, port: u16, value: u16) {
    unsafe {
        core::arch::asm!("out dx, eax", in("dx") 0xCF8u16, in("eax") address,
            options(nomem, nostack, preserves_flags));
        core::arch::asm!("out dx, ax", in("dx") port, in("ax") value,
            options(nomem, nostack, preserves_flags));
    }
}

impl MsixConfigSink for PciCf8ConfigSink {
    fn read_config16(&mut self, offset: u16) -> Result<u16, ProbeError> {
        let address = self.address(offset)?;
        #[cfg(all(target_arch = "x86_64", not(test)))]
        {
            Ok(cf8_read16(address, pci_cfc_port16(offset)))
        }
        #[cfg(not(all(target_arch = "x86_64", not(test))))]
        {
            let _ = address;
            Err(ProbeError::ConfigAccessFailed)
        }
    }

    fn write_config16(
        &mut self,
        offset: u16,
        value: u16,
        _token: MsixConfigWriteToken,
    ) -> Result<(), ProbeError> {
        let address = self.address(offset)?;
        #[cfg(all(target_arch = "x86_64", not(test)))]
        {
            cf8_write16(address, pci_cfc_port16(offset), value);
            Ok(())
        }
        #[cfg(not(all(target_arch = "x86_64", not(test))))]
        {
            let _ = (address, value);
            Err(ProbeError::ConfigAccessFailed)
        }
    }
}

/// Proof that the caller exclusively owns one PCI function, so
/// config-space writes to it cannot race another driver and the
/// CF8/CFC latch cannot be redirected mid-sequence. This is the
/// ownership gate the probe-to-masked-enable caller path
/// ([`MsixMaskedEnablePath`]) requires: without it there is no
/// safe-code route from a probed function to the real
/// [`PciCf8ConfigSink`], whose constructor is `unsafe` precisely
/// because it needs the guarantees asserted here. Private
/// fields, neither `Clone` nor `Copy`, consumed by path
/// construction, so safe code cannot fabricate or reuse it; the
/// `'owner` lifetime ties it to the ownership assertion. The
/// identity checks that can be done here (addressable
/// bus/device/function, a present vendor, header type 0) fail
/// closed; exclusivity itself is the caller's assertion below.
pub struct PciFunctionOwnershipProof<'owner> {
    function: PciFunction,
    _owner: core::marker::PhantomData<&'owner ()>,
}

impl<'owner> PciFunctionOwnershipProof<'owner> {
    /// Assert exclusive ownership of `function`.
    ///
    /// # Safety
    /// The caller must guarantee, for the whole `'owner`
    /// lifetime: it exclusively owns this PCI function (no other
    /// driver or firmware agent writes its config space, BARs,
    /// or MSI-X table, and neither legacy INTx nor MSI is in use
    /// for it, since enabling MSI-X supersedes both); no other
    /// code, including interrupt handlers, performs CF8/CFC
    /// accesses concurrently (mechanism #1 is a global two-step
    /// latch); port I/O is permitted at the current privilege
    /// level and the platform implements configuration
    /// mechanism #1. Minting this proof for a function another
    /// owner may touch can redirect config writes to the wrong
    /// function/register or enable interrupts nobody services.
    pub unsafe fn assume_exclusive_ownership(function: &PciFunction) -> Result<Self, ProbeError> {
        if function.device >= 32
            || function.function >= 8
            || function.header_type != 0
            || function.vendor_id == 0
            || function.vendor_id == 0xffff
            || function.bar0 != function.bars[0]
            || function.bar1 != function.bars[1]
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        Ok(Self {
            function: *function,
            _owner: core::marker::PhantomData,
        })
    }

    /// The owned function exactly as asserted at minting time.
    pub const fn function(&self) -> PciFunction {
        self.function
    }

    /// Whether `function` is the owned function: same
    /// bus/device/function and the same vendor/device IDs, so a
    /// proof minted for one function cannot be spent on another
    /// (or on a different device later appearing at the same
    /// address) through the caller path.
    pub const fn matches(&self, function: &PciFunction) -> bool {
        self.function.bus == function.bus
            && self.function.device == function.device
            && self.function.function == function.function
            && self.function.vendor_id == function.vendor_id
            && self.function.device_id == function.device_id
    }
}

/// The probe-to-masked-enable caller path, bound together:
/// a probed VirtIO function, its config-space snapshot and sized
/// BARs, the MMIO plans derived from them, and the
/// [`PciFunctionOwnershipProof`] for that exact function.
/// Construction re-proves every binding the gated executor
/// previously left to the caller — proof identity, snapshot
/// identity (vendor/device/BARs), the MSI-X capability offset
/// taken from the validated capability parse (never a
/// caller-supplied offset), and the planned table/PBA windows
/// resolving to this function's own BAR windows — then builds
/// the [`MsixConfigEnablePlan`]. Execution drives that plan's
/// gated executor (live header/control re-read, the single
/// masked-enable write, read-back verification); the function
/// mask is kept set, so clearing it still requires the
/// [`MsixAllEntriesProof`] path on the returned receipt.
///
/// Consumed by execution, like the proofs it binds: one
/// ownership assertion yields at most one masked-enable
/// attempt through this path. Callers continuing to entry
/// programming and the function-mask clear should use
/// [`MsixEntryProgrammingSession`] instead, which holds the
/// proof across the whole sequence. Nothing
/// here has run on hardware: the CF8 backend's port I/O
/// compiles only for x86_64 non-test builds and QEMU/hardware
/// verification is still outstanding.
pub struct MsixMaskedEnablePath<'owner> {
    proof: PciFunctionOwnershipProof<'owner>,
    plan: MsixConfigEnablePlan,
}

impl<'owner> MsixMaskedEnablePath<'owner> {
    /// Bind `proof` to a probed function and plan its masked
    /// MSI-X enable. `config`/`bar_sizes` are the probe inputs
    /// for `function` (see [`VirtioPciProbe::collect_inputs`])
    /// and `plans` the MMIO plans for its prepared transport
    /// (see [`VirtioPciProbe::mmio_mapping_plans`]). Fails
    /// closed, writing nothing, when the proof names a
    /// different function, the snapshot does not describe this
    /// function, the capability chain has no MSI-X capability
    /// (or does not validate), the table/PBA windows do not
    /// resolve inside this function's BARs at the sized
    /// lengths, or `plans`' table/PBA windows are not exactly
    /// those resolved windows.
    pub fn from_probe(
        proof: PciFunctionOwnershipProof<'owner>,
        function: &PciFunction,
        config: &[u8],
        bar_sizes: [u64; 6],
        plans: &VirtioMmioPlans,
    ) -> Result<Self, ProbeError> {
        if !proof.matches(function) {
            return Err(ProbeError::UnsupportedTransport);
        }
        VirtioPciProbe::classify(function)?;
        // The snapshot must describe the owned function exactly,
        // the same identity check `prepare` applies, so the
        // capability offset and BAR windows below cannot be
        // read off a different function's config space.
        if config.len() < 256
            || u16::from_le_bytes([config[0x00], config[0x01]]) != function.vendor_id
            || u16::from_le_bytes([config[0x02], config[0x03]]) != function.device_id
            || config[0x0e] & 0x7f != 0
            || (0..6).any(|index| {
                let at = 0x10 + 4 * index;
                u32::from_le_bytes([config[at], config[at + 1], config[at + 2], config[at + 3]])
                    != function.bars[index]
            })
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let regions = VirtioPciCapabilityPlan::parse(config)
            .map_err(ProbeError::from)?
            .regions();
        let msix = regions.msix.ok_or(ProbeError::UnsupportedTransport)?;
        // The planned windows must be this function's resolved
        // table/PBA windows, not merely same-sized windows from
        // another function's plans: physical base and length
        // must match the BAR resolution exactly.
        for (region, planned) in [(msix.table, plans.msix_table), (msix.pba, plans.msix_pba)] {
            let resolved = VirtioPciProbe::resolve_region(function, region, &bar_sizes)?;
            let planned = planned.ok_or(ProbeError::UnsupportedTransport)?;
            if planned.physical_start.checked_add(planned.window_offset) != Some(resolved.base)
                || planned.window_length != resolved.size
            {
                return Err(ProbeError::MmioPlanRejected);
            }
        }
        let plan = MsixConfigEnablePlan::new(config, msix.capability_offset, plans)?;
        Ok(Self { proof, plan })
    }

    /// The owned function this path will enable MSI-X on.
    pub const fn function(&self) -> PciFunction {
        self.proof.function()
    }

    /// The validated masked-enable plan (capability offset,
    /// vector count, planned write) bound to the proof.
    pub const fn plan(&self) -> MsixConfigEnablePlan {
        self.plan
    }

    /// Execute the masked enable over the real CF8/CFC backend
    /// for the owned function. The sink is built from the
    /// proof's own function identity — never a caller-supplied
    /// address — and the proof's safety contract is exactly
    /// the sink constructor's (exclusive ownership, no
    /// concurrent CF8/CFC access, port I/O permitted,
    /// mechanism #1 present, no INTx/MSI in use), which is
    /// what makes this safe-code call sound. In test and
    /// non-x86_64 builds the backend performs no port I/O and
    /// the executor's first live re-read fails closed with
    /// [`ProbeError::ConfigAccessFailed`], minting no receipt.
    pub fn execute_masked_enable_cf8(self) -> Result<MsixConfigEnableReceipt, ProbeError> {
        // SAFETY: the consumed ownership proof asserted every
        // guarantee `PciCf8ConfigSink::new` requires for this
        // exact function (see `assume_exclusive_ownership`).
        let mut sink = unsafe { PciCf8ConfigSink::new(&self.proof.function) }?;
        self.plan.execute_masked_enable(&mut sink)
    }

    /// Execute the masked enable through a caller-supplied
    /// sink (an alternative platform backend, or a fake in
    /// tests), under the same proof-bound plan. Unlike the
    /// CF8 path, sink identity cannot be bound here: the
    /// caller must guarantee `sink` addresses the owned
    /// function. The executor's live re-validation, single
    /// masked write, and read-back verification are identical.
    pub fn execute_masked_enable<S: MsixConfigSink>(
        self,
        sink: &mut S,
    ) -> Result<MsixConfigEnableReceipt, ProbeError> {
        self.plan.execute_masked_enable(sink)
    }
}

/// Evidence that one masked enable executed and verified: the
/// live Message Control found before the write and the read-back
/// after it, which the executor required to equal the planned
/// value (Enable + Function Mask set, table size preserved,
/// reserved bits zero). Private fields, neither `Clone` nor
/// `Copy`, constructible only by
/// [`MsixConfigEnablePlan::execute_masked_enable`], so safe code
/// cannot fabricate it; [`MsixAllEntriesProof`] requires this
/// receipt rather than a bare claim that the enable happened.
/// It proves the state at read-back time only — later config
/// writes by other code can still change it, which is why the
/// function-mask-clear executor re-reads Message Control live
/// and requires it to still equal the masked-enable value.
pub struct MsixConfigEnableReceipt {
    capability_offset: u16,
    vector_count: u16,
    live_message_control: u16,
    readback_message_control: u16,
}

impl MsixConfigEnableReceipt {
    pub const fn capability_offset(&self) -> u16 {
        self.capability_offset
    }

    pub const fn vector_count(&self) -> u16 {
        self.vector_count
    }

    /// Message Control as re-read live immediately before the
    /// write (Enable/Function-Mask as firmware or a previous
    /// step left them).
    pub const fn live_message_control(&self) -> u16 {
        self.live_message_control
    }

    /// Message Control read back after the write; verified
    /// equal to the planned masked-enable value.
    pub const fn readback_message_control(&self) -> u16 {
        self.readback_message_control
    }

    /// Enable read back set (always true for a receipt; stated
    /// explicitly so call sites read as the check they rely on).
    pub const fn enabled(&self) -> bool {
        self.readback_message_control & 0x8000 != 0
    }

    /// Function Mask read back still set (always true for a
    /// receipt): no entry can deliver until the gated
    /// function-mask clear behind an all-entries proof.
    pub const fn function_masked(&self) -> bool {
        self.readback_message_control & 0x4000 != 0
    }
}

/// The requested end state of one MSI-X table entry in the
/// mixed bring-up composition
/// ([`MsixEntryProgrammingSession::execute_mixed_enable_full_flow`]):
/// programmed and left masked, or programmed and unmasked
/// behind an IDT proof so it may deliver once the Function
/// Mask clears. This is a request, not evidence — unlike
/// [`MsixEntryDisposition`] it carries no receipt and
/// accounts for nothing by itself; the composition still
/// has to earn each entry's disposition through the
/// verified masked programming or the PBA-gated verified
/// unmask, exactly as the per-entry operations do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MsixEntryTarget {
    /// Program the entry and leave it masked: it cannot
    /// deliver after the function-mask clear.
    Masked,
    /// Program the entry and unmask it behind an IDT proof
    /// for its vector: it may deliver after the
    /// function-mask clear.
    IdtBound,
}

/// The accounted state of one MSI-X table entry for
/// [`MsixAllEntriesProof`]: either masked, evidenced by the
/// receipt of the mask write, or IDT-bound, evidenced by the
/// receipt of the IDT-gated unmask. There is deliberately no
/// bare-claim variant: an entry with neither receipt — never
/// masked through a sink, or unmasked without an IDT proof, or
/// a stale firmware entry nobody touched — cannot be accounted
/// for, and the proof fails closed without it.
pub enum MsixEntryDisposition<'idt> {
    Masked(MsixMaskedEntryReceipt),
    IdtBound(MsixUnmaskReceipt<'idt>),
}

impl MsixEntryDisposition<'_> {
    const fn entry_index(&self) -> u16 {
        match self {
            Self::Masked(receipt) => receipt.entry_index,
            Self::IdtBound(receipt) => receipt.entry_index,
        }
    }

    const fn entry_virtual(&self) -> u64 {
        match self {
            Self::Masked(receipt) => receipt.entry_virtual,
            Self::IdtBound(receipt) => receipt.entry_virtual,
        }
    }
}

/// Proof that every entry of one function's MSI-X table is
/// accounted for — masked or IDT-bound — on top of a verified
/// masked enable, so clearing the Function Mask cannot deliver
/// an interrupt to a missing or wrong IDT gate. This is the
/// gate [`MsixFunctionMaskClearPlan`] requires; without it
/// there is no function-mask-clear write in safe code.
///
/// Constructible only by [`new`](Self::new), which consumes
/// the [`MsixConfigEnableReceipt`] and one
/// [`MsixEntryDisposition`] per entry. Private fields, neither
/// `Clone` nor `Copy`; the `'idt` lifetime ties it to the IDT
/// borrow the bound entries' proofs were minted from.
///
/// What this layer cannot check, and the caller must
/// guarantee: the receipt, `plans`, the sinks the disposition
/// receipts were minted through, and the sink the clear later
/// executes through all address the same function; the caller
/// holds that function exclusively from the masked enable
/// until the clear executes, so no entry state changes between
/// a disposition receipt and the clear (in particular no
/// masked entry is unmasked, and no bound entry is reprogrammed
/// to another vector); and neither legacy INTx nor MSI is in
/// use. Disposition receipts prove writes issued through the
/// sinks supplied, with no table read-back (see
/// [`MsixMaskedEntryReceipt`]); nothing here is
/// hardware/QEMU-verified, and the CF8/CFC config backend
/// ([`PciCf8ConfigSink`]) has not run on a machine either.
pub struct MsixAllEntriesProof<'idt> {
    capability_offset: u16,
    vector_count: u16,
    masked_entry_count: u16,
    idt_bound_entry_count: u16,
    _idt: core::marker::PhantomData<&'idt Idt>,
}

impl<'idt> MsixAllEntriesProof<'idt> {
    /// Validate `dispositions` against the enable `receipt` and
    /// `plans`' MSI-X table. Fails closed, consuming the
    /// receipt and every disposition it pulled, when the
    /// receipt is not a verified masked enable (capability
    /// offset, vector count, or read-back value out of bounds),
    /// `plans` carries no MSI-X table or its window does not
    /// re-validate or disagrees with the receipt's vector
    /// count, or the dispositions do not cover each entry
    /// `0..vector_count` exactly once at its planned address in
    /// this table — a missing, duplicate, extra, out-of-range,
    /// or cross-table entry all reject. At most
    /// `vector_count + 1` dispositions are pulled, so an
    /// unbounded iterator cannot make this loop forever. On
    /// failure the caller can re-run the idempotent masked
    /// enable for a fresh receipt and re-mask/re-account the
    /// entries; nothing has been written by this constructor.
    pub fn new(
        receipt: MsixConfigEnableReceipt,
        plans: &VirtioMmioPlans,
        dispositions: impl IntoIterator<Item = MsixEntryDisposition<'idt>>,
    ) -> Result<Self, ProbeError> {
        // Receipt fields are private and executor-minted;
        // re-check anyway so the proof never rests on a value
        // it has not itself bounded.
        if receipt.capability_offset % 4 != 0
            || !(0x40..=0xf4).contains(&receipt.capability_offset)
            || !(1..=2048).contains(&receipt.vector_count)
            || receipt.readback_message_control != (receipt.vector_count - 1) | 0xc000
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let table = plans.msix_table.ok_or(ProbeError::UnsupportedTransport)?;
        validate_msix_table_window(table)?;
        if table.window_length != receipt.vector_count as u64 * 16 {
            return Err(ProbeError::MmioPlanRejected);
        }
        // One bit per possible entry (2048 max): exact-once
        // coverage without allocation.
        let mut seen = [0u64; 32];
        let mut masked_entry_count = 0u16;
        let mut idt_bound_entry_count = 0u16;
        for disposition in dispositions {
            if masked_entry_count + idt_bound_entry_count >= receipt.vector_count {
                return Err(ProbeError::MmioPlanRejected);
            }
            let entry_index = disposition.entry_index();
            if entry_index >= receipt.vector_count
                || table.window_address(entry_index as u64 * 16)
                    != Some(disposition.entry_virtual())
            {
                return Err(ProbeError::MmioPlanRejected);
            }
            if matches!(
                &disposition,
                MsixEntryDisposition::IdtBound(unmask)
                    if !(32..=254).contains(&unmask.vector)
            ) {
                return Err(ProbeError::MmioPlanRejected);
            }
            let word = &mut seen[entry_index as usize / 64];
            let bit = 1u64 << (entry_index % 64);
            if *word & bit != 0 {
                return Err(ProbeError::MmioPlanRejected);
            }
            *word |= bit;
            match disposition {
                MsixEntryDisposition::Masked(_) => masked_entry_count += 1,
                MsixEntryDisposition::IdtBound(_) => idt_bound_entry_count += 1,
            }
        }
        if masked_entry_count + idt_bound_entry_count != receipt.vector_count {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(Self {
            capability_offset: receipt.capability_offset,
            vector_count: receipt.vector_count,
            masked_entry_count,
            idt_bound_entry_count,
            _idt: core::marker::PhantomData,
        })
    }

    pub const fn capability_offset(&self) -> u16 {
        self.capability_offset
    }

    /// Advertised table size in vectors (1..=2048), agreed by
    /// the enable receipt, the planned table window, and the
    /// disposition count.
    pub const fn vector_count(&self) -> u16 {
        self.vector_count
    }

    /// Entries accounted masked; they stay masked across the
    /// function-mask clear and cannot deliver.
    pub const fn masked_entry_count(&self) -> u16 {
        self.masked_entry_count
    }

    /// Entries accounted IDT-bound (unmasked through the gated
    /// path); after the clear they may deliver, each to the
    /// handler its proof covered.
    pub const fn idt_bound_entry_count(&self) -> u16 {
        self.idt_bound_entry_count
    }

    /// Build the proof from entries a
    /// [`MsixEntryProgrammingSession`] already accounted.
    /// Module-private, and the session is its only caller: the
    /// session consumed and validated each entry's disposition
    /// receipt (exact entry index/address in this table,
    /// exact-once bitmap) at the moment the entry was masked or
    /// IDT-bound through a sink bound to this table window, so
    /// the counts here rest on those receipts exactly as
    /// [`new`](Self::new) rests on the receipts it pulls. This
    /// is not a bare-claim route: safe code outside this module
    /// cannot call it, and the session only calls it once every
    /// entry is accounted. Receipt, table window, and counts
    /// are re-validated here regardless.
    fn from_accounted_entries(
        receipt: MsixConfigEnableReceipt,
        plans: &VirtioMmioPlans,
        masked_entry_count: u16,
        idt_bound_entry_count: u16,
    ) -> Result<Self, ProbeError> {
        if receipt.capability_offset % 4 != 0
            || !(0x40..=0xf4).contains(&receipt.capability_offset)
            || !(1..=2048).contains(&receipt.vector_count)
            || receipt.readback_message_control != (receipt.vector_count - 1) | 0xc000
            || masked_entry_count.checked_add(idt_bound_entry_count) != Some(receipt.vector_count)
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let table = plans.msix_table.ok_or(ProbeError::UnsupportedTransport)?;
        validate_msix_table_window(table)?;
        if table.window_length != receipt.vector_count as u64 * 16 {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(Self {
            capability_offset: receipt.capability_offset,
            vector_count: receipt.vector_count,
            masked_entry_count,
            idt_bound_entry_count,
            _idt: core::marker::PhantomData,
        })
    }
}

/// One validated MSI-X function-mask clear, as data plus its
/// gated executor: the single 16-bit Message Control write
/// that keeps Enable (bit 15) set and clears Function Mask
/// (bit 14), preserving the advertised table size.
/// Constructible only from an [`MsixAllEntriesProof`], which
/// it consumes; fields are private and it is neither `Clone`
/// nor `Copy`, and [`execute`](Self::execute) consumes it, so
/// one proof yields at most one clear attempt.
///
/// Clearing the function mask is the moment IDT-bound entries
/// can deliver. Masked entries still cannot, and unmasking
/// one afterwards remains the separate IDT-gated per-entry
/// path. The caller guarantees documented on
/// [`MsixAllEntriesProof`] (same function throughout,
/// exclusive ownership, no entry state change since the
/// disposition receipts) must still hold at execution.
pub struct MsixFunctionMaskClearPlan<'idt> {
    proof: MsixAllEntriesProof<'idt>,
}

impl<'idt> MsixFunctionMaskClearPlan<'idt> {
    pub fn new(proof: MsixAllEntriesProof<'idt>) -> Self {
        Self { proof }
    }

    pub const fn capability_offset(&self) -> u16 {
        self.proof.capability_offset
    }

    /// Config offset of the Message Control register.
    pub const fn message_control_offset(&self) -> u16 {
        self.proof.capability_offset + 2
    }

    pub const fn vector_count(&self) -> u16 {
        self.proof.vector_count
    }

    pub const fn masked_entry_count(&self) -> u16 {
        self.proof.masked_entry_count
    }

    pub const fn idt_bound_entry_count(&self) -> u16 {
        self.proof.idt_bound_entry_count
    }

    /// The one planned config write, as `(offset, value)` for a
    /// 16-bit access: table-size bits preserved exactly as
    /// advertised, reserved bits zero, Enable set, Function
    /// Mask clear.
    pub const fn function_mask_clear_write(&self) -> (u16, u16) {
        (
            self.message_control_offset(),
            (self.proof.vector_count - 1) | 0x8000,
        )
    }

    /// Execute the function-mask clear through `sink`, the
    /// caller's 16-bit config-space access path for this one
    /// function, consuming the plan and its proof.
    ///
    /// Sequence, fail-closed at each step: re-read the
    /// capability header live and reject (nothing written) if
    /// it is no longer an MSI-X capability with a sane next
    /// pointer; re-read Message Control live and reject
    /// (nothing written) unless it still equals the verified
    /// masked-enable value exactly — Enable and Function Mask
    /// both set, table size as proven, reserved bits zero — so
    /// a function someone else already unmasked, disabled, or
    /// resized is never cleared on this proof; issue exactly
    /// the one planned 16-bit write; read Message Control back
    /// and require it to equal the planned clear value
    /// exactly, otherwise
    /// [`ProbeError::MsixConfigVerificationFailed`]. A sink
    /// error is propagated as-is; an error returned after the
    /// write was issued (write or read-back failure) leaves
    /// the function's state unverified, exactly like a
    /// read-back mismatch, and must be treated the same way.
    /// Not yet executed on real hardware: the CF8/CFC backend
    /// ([`PciCf8ConfigSink`]) is not hardware/QEMU-verified, so
    /// this is exercised only against fake sinks.
    pub fn execute<S: MsixConfigSink>(
        self,
        sink: &mut S,
    ) -> Result<MsixFunctionMaskClearReceipt, ProbeError> {
        let (offset, value) = self.function_mask_clear_write();
        let proof = self.proof;
        // Proof fields are private and validated at
        // construction; re-check anyway so the executor never
        // trusts a value it has not itself bounded.
        if proof.capability_offset % 4 != 0
            || !(0x40..=0xf4).contains(&proof.capability_offset)
            || !(1..=2048).contains(&proof.vector_count)
            || proof.masked_entry_count + proof.idt_bound_entry_count != proof.vector_count
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let header = sink.read_config16(proof.capability_offset)?;
        let next = header >> 8;
        if header as u8 != 0x11
            || (next != 0
                && (next % 4 != 0
                    || next < 0x40
                    || (proof.capability_offset..proof.capability_offset + 12).contains(&next)))
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let live = sink.read_config16(offset)?;
        if live != (proof.vector_count - 1) | 0xc000 {
            return Err(ProbeError::UnsupportedTransport);
        }
        sink.write_config16(offset, value, MsixConfigWriteToken { _sealed: () })?;
        let readback = sink.read_config16(offset)?;
        if readback != value {
            return Err(ProbeError::MsixConfigVerificationFailed);
        }
        Ok(MsixFunctionMaskClearReceipt {
            capability_offset: proof.capability_offset,
            vector_count: proof.vector_count,
            masked_entry_count: proof.masked_entry_count,
            idt_bound_entry_count: proof.idt_bound_entry_count,
            live_message_control: live,
            readback_message_control: readback,
        })
    }
}

/// Evidence that one gated function-mask clear executed and
/// verified: the live Message Control found before the write
/// (required to equal the masked-enable value) and the
/// read-back after it (required to equal the clear value:
/// Enable set, Function Mask clear, table size preserved,
/// reserved bits zero), plus how many entries the consumed
/// proof accounted masked vs IDT-bound. Private fields,
/// neither `Clone` nor `Copy`, constructible only by
/// [`MsixFunctionMaskClearPlan::execute`], so safe code cannot
/// fabricate it. It proves the state at read-back time only —
/// later config or table writes by other code can still
/// change it, and the IDT handlers for bound entries must
/// stay loaded for as long as those entries remain unmasked,
/// which no receipt can enforce.
pub struct MsixFunctionMaskClearReceipt {
    capability_offset: u16,
    vector_count: u16,
    masked_entry_count: u16,
    idt_bound_entry_count: u16,
    live_message_control: u16,
    readback_message_control: u16,
}

impl MsixFunctionMaskClearReceipt {
    pub const fn capability_offset(&self) -> u16 {
        self.capability_offset
    }

    pub const fn vector_count(&self) -> u16 {
        self.vector_count
    }

    pub const fn masked_entry_count(&self) -> u16 {
        self.masked_entry_count
    }

    pub const fn idt_bound_entry_count(&self) -> u16 {
        self.idt_bound_entry_count
    }

    /// Message Control as re-read live immediately before the
    /// write; verified equal to the masked-enable value.
    pub const fn live_message_control(&self) -> u16 {
        self.live_message_control
    }

    /// Message Control read back after the write; verified
    /// equal to the planned function-mask-clear value.
    pub const fn readback_message_control(&self) -> u16 {
        self.readback_message_control
    }

    /// Enable read back set (always true for a receipt).
    pub const fn enabled(&self) -> bool {
        self.readback_message_control & 0x8000 != 0
    }

    /// Function Mask read back clear (always false for a
    /// receipt): IDT-bound entries may now deliver, masked
    /// entries still cannot.
    pub const fn function_masked(&self) -> bool {
        self.readback_message_control & 0x4000 != 0
    }
}

/// Phase of a [`MsixEntryProgrammingSession`]. Transitions are
/// one-way and fail-closed: a failed masked-enable or
/// function-mask-clear attempt quarantines the session (the
/// attempt may have issued a write whose read-back could not
/// be verified, so the function's state is unverified and no
/// further entry or config operation is permitted through
/// this session), and a successful clear ends programming.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MsixSessionPhase {
    AwaitingMaskedEnable,
    Programming,
    FunctionMaskCleared,
    Quarantined,
}

/// The whole MSI-X bring-up sequence for one owned function,
/// bound together under a single
/// [`PciFunctionOwnershipProof`]: masked enable, per-entry
/// programming/accounting, the [`MsixAllEntriesProof`], and
/// the function-mask clear. This closes the caller guarantees
/// the individual pieces previously documented — same function
/// throughout, exclusive ownership from enable to clear, no
/// entry state change between a disposition receipt and the
/// clear — by construction rather than by convention:
///
/// - Construction is [`from_probe`](Self::from_probe), the
///   same proof/snapshot/BAR-window binding as
///   [`MsixMaskedEnablePath::from_probe`], and the proof is
///   held (not consumed) for the whole session, so the CF8
///   config sink for both the masked enable and the clear is
///   built from the proof's own function identity.
/// - Entry operations are accepted only after the masked
///   enable verified, only through a table sink whose window
///   is exactly this function's planned MSI-X table window,
///   and each entry is accounted exactly once: masking,
///   masked-first programming (left masked), or masked-first
///   programming plus the IDT-gated unmask. Duplicate,
///   out-of-range, cross-table, and wrong-vector attempts
///   fail closed before any write. Disposition receipts are
///   consumed and validated internally; safe code cannot
///   supply, extract, or replay them. The PBA full unmask
///   flow
///   ([`program_and_unmask_entry_verified_pba_full_flow`](MsixEntryProgrammingSession::program_and_unmask_entry_verified_pba_full_flow))
///   additionally gates the unmask on this entry's pending
///   bit being clear in a pre-unmask snapshot and captures a
///   post-unmask snapshot, re-masking the entry with
///   read-back verification (no quarantine while that
///   re-mask verifies — the function mask is still set) if
///   that snapshot cannot be taken. In both verified-unmask
///   flows, a re-mask that cannot be verified
///   ([`ProbeError::MsixRemaskVerificationFailed`])
///   quarantines the session: the entry may still be
///   unmasked while unaccounted, so no further programming
///   or clear may proceed through it.
/// - The function-mask clear is reachable only once every
///   entry is accounted; the session then builds the
///   [`MsixAllEntriesProof`] from its accounted entries and
///   the stored enable receipt and drives
///   [`MsixFunctionMaskClearPlan`]'s gated executor. A
///   premature clear attempt writes nothing and leaves the
///   session usable; once the executor is invoked, any error
///   quarantines the session. The full clear flow
///   ([`execute_function_mask_clear_full_flow`](MsixEntryProgrammingSession::execute_function_mask_clear_full_flow))
///   additionally gates the clear on a quiet PBA snapshot
///   and captures a post-clear snapshot, re-masking the
///   Function Mask with read-back verification and
///   quarantining if that snapshot cannot be taken; the
///   snapshot error stands only once that re-mask verifies,
///   and an unverified re-mask escalates to
///   [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`].
///   For a function whose every entry will deliver,
///   [`execute_idt_bound_enable_full_flow`](MsixEntryProgrammingSession::execute_idt_bound_enable_full_flow)
///   composes the masked enable, every entry's PBA full
///   unmask flow, and the full clear flow in one call, with
///   the whole plan set and both sinks validated before the
///   enable writes anything; its CF8-bound variant
///   ([`execute_idt_bound_enable_full_flow_cf8`](MsixEntryProgrammingSession::execute_idt_bound_enable_full_flow_cf8))
///   additionally builds the one config sink for the whole
///   composition from the proof's own function identity, so
///   no caller-supplied config sink identity remains to
///   guarantee. Its masked-only counterpart
///   ([`execute_masked_enable_full_flow`](MsixEntryProgrammingSession::execute_masked_enable_full_flow),
///   CF8-bound as
///   [`execute_masked_enable_full_flow_cf8`](MsixEntryProgrammingSession::execute_masked_enable_full_flow_cf8))
///   composes the masked enable, every entry's verified
///   masked programming, and the full clear flow for a
///   function that must not deliver yet, with the same
///   pre-enable plan-set/sink validation and no IDT proof.
///   Between them,
///   [`execute_mixed_enable_full_flow`](MsixEntryProgrammingSession::execute_mixed_enable_full_flow)
///   (CF8-bound as
///   [`execute_mixed_enable_full_flow_cf8`](MsixEntryProgrammingSession::execute_mixed_enable_full_flow_cf8))
///   composes the same enable and full clear flow around a
///   per-entry target list — verified masked programming
///   for masked targets, the PBA full unmask flow for
///   IDT-bound ones — for a function where only some
///   entries will deliver yet, with the same pre-enable
///   validation extended to the target set.
///
/// The `'idt` lifetime ties the session to the IDT borrow the
/// bound entries' proofs are minted from, so safe code cannot
/// remove a bound handler while the session exists. Nothing
/// here has run on hardware: the CF8 backend's port I/O
/// compiles only for x86_64 non-test builds, and
/// QEMU/hardware verification of the table/PBA volatile
/// backends is still outstanding — fake-sink tests exercise
/// the sequencing and gating only.
pub struct MsixEntryProgrammingSession<'owner, 'idt> {
    proof: PciFunctionOwnershipProof<'owner>,
    plan: MsixConfigEnablePlan,
    plans: VirtioMmioPlans,
    receipt: Option<MsixConfigEnableReceipt>,
    seen: [u64; 32],
    masked_entry_count: u16,
    idt_bound_entry_count: u16,
    phase: MsixSessionPhase,
    _idt: core::marker::PhantomData<&'idt Idt>,
}

impl<'owner, 'idt> MsixEntryProgrammingSession<'owner, 'idt> {
    /// Bind `proof` to a probed function and open a session
    /// for its MSI-X bring-up. Same inputs and fail-closed
    /// binding checks as [`MsixMaskedEnablePath::from_probe`];
    /// nothing is written by construction.
    pub fn from_probe(
        proof: PciFunctionOwnershipProof<'owner>,
        function: &PciFunction,
        config: &[u8],
        bar_sizes: [u64; 6],
        plans: &VirtioMmioPlans,
    ) -> Result<Self, ProbeError> {
        let path = MsixMaskedEnablePath::from_probe(proof, function, config, bar_sizes, plans)?;
        Ok(Self {
            proof: path.proof,
            plan: path.plan,
            plans: *plans,
            receipt: None,
            seen: [0; 32],
            masked_entry_count: 0,
            idt_bound_entry_count: 0,
            phase: MsixSessionPhase::AwaitingMaskedEnable,
            _idt: core::marker::PhantomData,
        })
    }

    /// The owned function this session programs.
    pub const fn function(&self) -> PciFunction {
        self.proof.function()
    }

    /// The validated masked-enable plan bound to the proof.
    pub const fn plan(&self) -> MsixConfigEnablePlan {
        self.plan
    }

    pub const fn vector_count(&self) -> u16 {
        self.plan.vector_count
    }

    /// The verified masked-enable receipt, once the enable
    /// has executed; `None` before it (and after a clear
    /// attempt consumed it into the all-entries proof).
    pub const fn enable_receipt(&self) -> Option<&MsixConfigEnableReceipt> {
        self.receipt.as_ref()
    }

    /// Masked enable executed and read back verified, and
    /// the session is still in (or past) entry programming.
    pub const fn masked_enable_verified(&self) -> bool {
        matches!(
            self.phase,
            MsixSessionPhase::Programming | MsixSessionPhase::FunctionMaskCleared
        )
    }

    /// Function-mask clear executed and read back verified.
    pub const fn function_mask_cleared(&self) -> bool {
        matches!(self.phase, MsixSessionPhase::FunctionMaskCleared)
    }

    pub const fn masked_entry_count(&self) -> u16 {
        self.masked_entry_count
    }

    pub const fn idt_bound_entry_count(&self) -> u16 {
        self.idt_bound_entry_count
    }

    /// Entries accounted exactly once so far (masked plus
    /// IDT-bound).
    pub const fn accounted_entry_count(&self) -> u16 {
        self.masked_entry_count + self.idt_bound_entry_count
    }

    /// Entries still unaccounted; the clear is unreachable
    /// while this is nonzero.
    pub const fn remaining_entry_count(&self) -> u16 {
        self.plan.vector_count - self.accounted_entry_count()
    }

    /// Every entry accounted on top of a verified masked
    /// enable: the clear may now be attempted.
    pub const fn is_complete(&self) -> bool {
        matches!(self.phase, MsixSessionPhase::Programming)
            && self.accounted_entry_count() == self.plan.vector_count
    }

    fn record_enable_result(
        &mut self,
        result: Result<MsixConfigEnableReceipt, ProbeError>,
    ) -> Result<(), ProbeError> {
        match result {
            Ok(receipt) => {
                // The receipt must be this session's enable:
                // same capability and table size as the bound
                // plan. (The executor minted it from that plan;
                // re-check so the session never rests on a
                // value it has not itself bounded.)
                if receipt.capability_offset != self.plan.capability_offset
                    || receipt.vector_count != self.plan.vector_count
                {
                    self.phase = MsixSessionPhase::Quarantined;
                    return Err(ProbeError::UnsupportedTransport);
                }
                self.receipt = Some(receipt);
                self.phase = MsixSessionPhase::Programming;
                Ok(())
            }
            Err(error) => {
                self.phase = MsixSessionPhase::Quarantined;
                Err(error)
            }
        }
    }

    /// Execute the masked enable over the real CF8/CFC
    /// backend for the owned function, built from the
    /// ownership proof's own identity (see
    /// [`MsixMaskedEnablePath::execute_masked_enable_cf8`]).
    /// Exactly one attempt per session: any error quarantines
    /// it. In test and non-x86_64 builds the backend performs
    /// no port I/O and this fails closed with
    /// [`ProbeError::ConfigAccessFailed`].
    pub fn execute_masked_enable_cf8(&mut self) -> Result<(), ProbeError> {
        if self.phase != MsixSessionPhase::AwaitingMaskedEnable {
            return Err(ProbeError::UnsupportedTransport);
        }
        // SAFETY: the held ownership proof asserted every
        // guarantee `PciCf8ConfigSink::new` requires for this
        // exact function (see `assume_exclusive_ownership`),
        // and it is held for the whole session.
        let mut sink = unsafe { PciCf8ConfigSink::new(&self.proof.function) }?;
        let result = self.plan.execute_masked_enable(&mut sink);
        self.record_enable_result(result)
    }

    /// Execute the masked enable through a caller-supplied
    /// sink (an alternative platform backend, or a fake in
    /// tests), under the same proof-bound plan. Unlike the
    /// CF8 path, sink identity cannot be bound here: the
    /// caller must guarantee `sink` addresses the owned
    /// function. Exactly one attempt per session: any error
    /// quarantines it.
    pub fn execute_masked_enable<S: MsixConfigSink>(
        &mut self,
        sink: &mut S,
    ) -> Result<(), ProbeError> {
        if self.phase != MsixSessionPhase::AwaitingMaskedEnable {
            return Err(ProbeError::UnsupportedTransport);
        }
        let result = self.plan.execute_masked_enable(sink);
        self.record_enable_result(result)
    }

    /// This session's validated table window `(base, length)`,
    /// re-derived from the bound plans and cross-checked
    /// against the plan's vector count.
    fn table_window(&self) -> Result<(u64, u64), ProbeError> {
        let table = self
            .plans
            .msix_table
            .ok_or(ProbeError::UnsupportedTransport)?;
        let (base, length) = validate_msix_table_window(table)?;
        if length != self.plan.vector_count as u64 * 16 {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok((base, length))
    }

    /// Gate every entry operation: session in programming
    /// phase, sink window exactly this function's table
    /// window (a same-sized sink for another function's table
    /// is rejected before any write).
    fn check_programming_sink<B>(&self, sink: &MsixWindowSink<B>) -> Result<(), ProbeError> {
        if self.phase != MsixSessionPhase::Programming {
            return Err(ProbeError::UnsupportedTransport);
        }
        self.check_table_sink_window(sink)
    }

    /// Gate a table sink's window identity without the phase
    /// check, so the full IDT-bound enable composition can
    /// reject a foreign sink before the masked enable writes
    /// anything.
    fn check_table_sink_window<B>(&self, sink: &MsixWindowSink<B>) -> Result<(), ProbeError> {
        let (base, length) = self.table_window()?;
        if sink.window_base() != base || sink.window_length() != length {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(())
    }

    /// Gate one entry: in range and not already accounted, so
    /// no entry is masked/programmed/unmasked twice through
    /// this session and no accounted entry changes state.
    fn check_entry_unaccounted(&self, entry_index: u16) -> Result<(), ProbeError> {
        if entry_index >= self.plan.vector_count {
            return Err(ProbeError::MmioPlanRejected);
        }
        let bit = 1u64 << (entry_index % 64);
        if self.seen[entry_index as usize / 64] & bit != 0 {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(())
    }

    /// Validate a vector plan against this session's table
    /// before any write (the masked-write executor and unmask
    /// plan re-validate too; checking here keeps a bad plan
    /// from consuming an IDT proof or issuing partial work).
    fn check_vector_plan(&self, vector_plan: &MsixVectorPlan) -> Result<(), ProbeError> {
        self.check_entry_unaccounted(vector_plan.entry_index)?;
        let table = self
            .plans
            .msix_table
            .ok_or(ProbeError::UnsupportedTransport)?;
        if !(32..=254).contains(&vector_plan.vector)
            || table.window_address(vector_plan.entry_index as u64 * 16)
                != Some(vector_plan.entry_virtual)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(())
    }

    /// Validate a whole-composition plan set before the
    /// masked enable writes anything: `vector_plans` must
    /// cover each entry `0..vector_count` exactly once (any
    /// order), each at its planned table address with a
    /// device vector, so a malformed plan set cannot strand
    /// a half-programmed table behind a spent enable.
    /// Shared by the IDT-bound and masked-only full-flow
    /// compositions.
    fn check_full_flow_plan_set(&self, vector_plans: &[MsixVectorPlan]) -> Result<(), ProbeError> {
        if vector_plans.len() != self.plan.vector_count as usize {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.table_window()?;
        let table = self
            .plans
            .msix_table
            .ok_or(ProbeError::UnsupportedTransport)?;
        let mut seen = [0u64; 32];
        for plan in vector_plans {
            if plan.entry_index >= self.plan.vector_count
                || !(32..=254).contains(&plan.vector)
                || table.window_address(plan.entry_index as u64 * 16) != Some(plan.entry_virtual)
            {
                return Err(ProbeError::MmioPlanRejected);
            }
            let word = &mut seen[plan.entry_index as usize / 64];
            let bit = 1u64 << (plan.entry_index % 64);
            if *word & bit != 0 {
                return Err(ProbeError::MmioPlanRejected);
            }
            *word |= bit;
        }
        Ok(())
    }

    /// Consume and validate one disposition receipt minted
    /// through a sink this session already bound, and account
    /// the entry. Callers pre-check range/duplicate/window,
    /// so a failure here means the receipt does not describe
    /// this table; the entry stays unaccounted.
    fn record_disposition(
        &mut self,
        disposition: MsixEntryDisposition<'idt>,
    ) -> Result<(), ProbeError> {
        let (base, _) = self.table_window()?;
        let entry_index = disposition.entry_index();
        self.check_entry_unaccounted(entry_index)?;
        if disposition.entry_virtual() != base + entry_index as u64 * 16
            || matches!(
                &disposition,
                MsixEntryDisposition::IdtBound(unmask)
                    if !(32..=254).contains(&unmask.vector)
            )
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.seen[entry_index as usize / 64] |= 1u64 << (entry_index % 64);
        match disposition {
            MsixEntryDisposition::Masked(_) => self.masked_entry_count += 1,
            MsixEntryDisposition::IdtBound(_) => self.idt_bound_entry_count += 1,
        }
        Ok(())
    }

    /// Mask entry `entry_index` through `sink` and account it
    /// as masked. Fails closed, writing nothing, before the
    /// masked enable, through a foreign table sink, or for an
    /// out-of-range/already-accounted entry; a backend error
    /// is propagated and the entry stays unaccounted, so the
    /// mask can be retried.
    pub fn mask_entry<B: MsixWriteBackend>(
        &mut self,
        entry_index: u16,
        sink: &mut MsixWindowSink<B>,
    ) -> Result<(), ProbeError> {
        self.check_programming_sink(sink)?;
        self.check_entry_unaccounted(entry_index)?;
        let receipt = sink.mask_entry(entry_index)?;
        self.record_disposition(MsixEntryDisposition::Masked(receipt))
    }

    /// Program one entry masked-first (mask, message
    /// address/data) through `sink` and account it as masked:
    /// the entry is left masked and cannot deliver after the
    /// function-mask clear. Same fail-closed gates as
    /// [`mask_entry`](Self::mask_entry); a backend error
    /// mid-sequence leaves the entry masked (first write) and
    /// unaccounted, so programming can be retried.
    pub fn program_masked_entry<B: MsixWriteBackend>(
        &mut self,
        vector_plan: &MsixVectorPlan,
        sink: &mut MsixWindowSink<B>,
    ) -> Result<(), ProbeError> {
        self.check_programming_sink(sink)?;
        self.check_vector_plan(vector_plan)?;
        vector_plan.execute_masked_writes(&self.plans, sink)?;
        // The masked sequence already left vector control
        // masked; this second mask write mints the receipt
        // the accounting rests on.
        let receipt = sink.mask_entry(vector_plan.entry_index)?;
        self.record_disposition(MsixEntryDisposition::Masked(receipt))
    }

    /// Program one entry masked-first through `sink`, read the
    /// entry back and require an exact match (address, data,
    /// still masked), and only then account it as masked.
    /// Same fail-closed gates as
    /// [`program_masked_entry`](Self::program_masked_entry),
    /// plus: a backend without read-back (default-deny), a
    /// read error, or any dword mismatch leaves the entry
    /// programmed, masked, and unaccounted, so it can be
    /// retried or accounted via the unverified path only by
    /// explicit caller choice. Returns the read-back receipt
    /// as evidence; accounting rests on the same masked
    /// receipt as the unverified path.
    pub fn program_masked_entry_verified<B: MsixWriteBackend>(
        &mut self,
        vector_plan: &MsixVectorPlan,
        sink: &mut MsixWindowSink<B>,
    ) -> Result<MsixEntryReadbackReceipt, ProbeError> {
        self.check_programming_sink(sink)?;
        self.check_vector_plan(vector_plan)?;
        vector_plan.execute_masked_writes(&self.plans, sink)?;
        let readback = sink.verify_masked_entry(vector_plan)?;
        let receipt = sink.mask_entry(vector_plan.entry_index)?;
        self.record_disposition(MsixEntryDisposition::Masked(receipt))?;
        Ok(readback)
    }

    /// Program one entry masked-first through `sink`, then
    /// unmask it behind `idt_proof`, and account it as
    /// IDT-bound: after the function-mask clear it may
    /// deliver, to the handler the proof covers. The proof's
    /// vector must match the plan's, checked before any write
    /// (the proof is consumed either way). A backend error —
    /// including a default-deny unmask backend — leaves the
    /// entry programmed and masked and unaccounted, so the
    /// caller can retry with a fresh proof or account it
    /// masked via [`mask_entry`](Self::mask_entry).
    pub fn program_and_unmask_entry<B: MsixWriteBackend>(
        &mut self,
        vector_plan: &MsixVectorPlan,
        idt_proof: MsixIdtVectorProof<'idt>,
        sink: &mut MsixWindowSink<B>,
    ) -> Result<(), ProbeError> {
        self.check_programming_sink(sink)?;
        self.check_vector_plan(vector_plan)?;
        if idt_proof.vector() != vector_plan.vector {
            return Err(ProbeError::MmioPlanRejected);
        }
        vector_plan.execute_masked_writes(&self.plans, sink)?;
        let receipt =
            MsixUnmaskPlan::new(vector_plan, &self.plans, idt_proof)?.execute_with_receipt(sink)?;
        self.record_disposition(MsixEntryDisposition::IdtBound(receipt))
    }

    /// Verified variant of
    /// [`program_and_unmask_entry`](Self::program_and_unmask_entry):
    /// the masked program must read back exactly
    /// ([`MsixWindowSink::verify_masked_entry`]) before the
    /// unmask write is issued, and vector control must read
    /// back exactly 0 after it
    /// ([`MsixUnmaskPlan::execute_with_verified_receipt`],
    /// which re-masks with read-back verification on
    /// read-back failure). Any failure leaves the entry
    /// masked (verified, when the unmask had been issued) and
    /// unaccounted, so it can be retried with a fresh proof —
    /// except a re-mask that cannot be verified
    /// ([`ProbeError::MsixRemaskVerificationFailed`]), which
    /// quarantines the session because the entry may still be
    /// unmasked while unaccounted. The proof is consumed
    /// either way. Returns the masked read-back receipt as
    /// evidence.
    pub fn program_and_unmask_entry_verified<B: MsixWriteBackend>(
        &mut self,
        vector_plan: &MsixVectorPlan,
        idt_proof: MsixIdtVectorProof<'idt>,
        sink: &mut MsixWindowSink<B>,
    ) -> Result<MsixEntryReadbackReceipt, ProbeError> {
        self.check_programming_sink(sink)?;
        self.check_vector_plan(vector_plan)?;
        if idt_proof.vector() != vector_plan.vector {
            return Err(ProbeError::MmioPlanRejected);
        }
        vector_plan.execute_masked_writes(&self.plans, sink)?;
        let readback = sink.verify_masked_entry(vector_plan)?;
        let receipt = match MsixUnmaskPlan::new(vector_plan, &self.plans, idt_proof)?
            .execute_with_verified_receipt(sink)
        {
            Ok(receipt) => receipt,
            Err(error) => {
                // An unverified re-mask leaves a possibly
                // unmasked, unaccounted entry: quarantine so
                // no later accounting or clear can proceed as
                // though it were safely masked. Every other
                // failure verified the entry masked (or never
                // unmasked it) and stays retryable.
                if error == ProbeError::MsixRemaskVerificationFailed {
                    self.phase = MsixSessionPhase::Quarantined;
                }
                return Err(error);
            }
        };
        self.record_disposition(MsixEntryDisposition::IdtBound(receipt))?;
        Ok(readback)
    }

    /// Full PBA-aware variant of
    /// [`program_and_unmask_entry_verified`](Self::program_and_unmask_entry_verified),
    /// composing the per-entry pending gate and snapshots
    /// around the verified unmask, mirroring
    /// [`execute_function_mask_clear_full_flow`](Self::execute_function_mask_clear_full_flow)
    /// at entry granularity:
    ///
    /// 1. Every gate that can fail without device state
    ///    changing is checked before any table write: session
    ///    phase, table-sink identity, entry/vector plan, IDT
    ///    proof vector, PBA-sink identity (this function's
    ///    own window and vector count), and both snapshot
    ///    buffers being exactly the PBA qword count. A
    ///    foreign/mismatched sink or wrong-sized buffer
    ///    therefore writes nothing and reads nothing.
    /// 2. Masked-first programming plus exact masked read-back,
    ///    exactly as the verified variant.
    /// 3. Pre-unmask PBA snapshot through the session-bound
    ///    sink into `pre_out`, taken immediately before the
    ///    unmask write. If this entry's own pending bit is
    ///    set, the unmask is refused: a stale pending bit
    ///    latched while the entry was masked would otherwise
    ///    be accounted IDT-bound and deliver at the
    ///    function-mask clear before the driver has seen a
    ///    real event. Other entries' pending bits do not
    ///    block — masked entries pend normally and the
    ///    function-mask clear has its own whole-PBA gate —
    ///    they are returned as evidence in the pre receipt.
    ///    Refusal (or a snapshot read failure) leaves the
    ///    entry programmed, masked, and unaccounted, so the
    ///    caller may drain/investigate and retry with a fresh
    ///    proof, or account the entry masked instead; the
    ///    session is not quarantined.
    /// 4. The verified unmask (vector control read back
    ///    exactly 0, verified re-mask on read-back failure;
    ///    an unverified re-mask quarantines the session, as
    ///    in
    ///    [`program_and_unmask_entry_verified`](Self::program_and_unmask_entry_verified)).
    /// 5. Post-unmask PBA snapshot into `post_out`. A nonzero
    ///    pending count — including this entry's bit, which
    ///    may legitimately pend while the function mask is
    ///    still set — is evidence, not an error. But if the
    ///    snapshot itself cannot be captured, the flow fails
    ///    closed: the entry is re-masked with read-back
    ///    verification (vector control must read back exactly
    ///    1, mirroring the verified unmask's own re-mask; the
    ///    function mask is still set, so nothing can deliver
    ///    meanwhile), the original snapshot error is returned
    ///    with no receipts, and the entry stays unaccounted
    ///    and retryable. If the re-mask cannot be verified,
    ///    the error escalates to
    ///    [`ProbeError::MsixRemaskVerificationFailed`] and the
    ///    session is quarantined: the entry may be left
    ///    unmasked-but-unaccounted behind the still-set
    ///    function mask, so no retry, masked accounting, or
    ///    clear may proceed through this session.
    ///
    /// Only after every step succeeds is the entry accounted
    /// IDT-bound. Returns `(masked read-back, pre-unmask PBA,
    /// post-unmask PBA)` receipts as evidence; both snapshots
    /// prove their read-back instants only, as the device
    /// updates the PBA asynchronously. The proof is consumed
    /// either way.
    pub fn program_and_unmask_entry_verified_pba_full_flow<
        B: MsixWriteBackend,
        P: MsixPbaReadBackend,
    >(
        &mut self,
        vector_plan: &MsixVectorPlan,
        idt_proof: MsixIdtVectorProof<'idt>,
        sink: &mut MsixWindowSink<B>,
        pba_sink: &mut MsixPbaWindowSink<P>,
        pre_out: &mut [u64],
        post_out: &mut [u64],
    ) -> Result<
        (
            MsixEntryReadbackReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    > {
        self.check_programming_sink(sink)?;
        self.check_vector_plan(vector_plan)?;
        if idt_proof.vector() != vector_plan.vector {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.check_pba_sink(pba_sink)?;
        let qwords = (self.plan.vector_count as usize).div_ceil(64);
        if pre_out.len() != qwords || post_out.len() != qwords {
            return Err(ProbeError::MmioPlanRejected);
        }
        vector_plan.execute_masked_writes(&self.plans, sink)?;
        let readback = sink.verify_masked_entry(vector_plan)?;
        let pre_receipt = self.read_pending_snapshot(pba_sink, pre_out)?;
        let entry_index = vector_plan.entry_index;
        if pre_out[entry_index as usize / 64] & (1u64 << (entry_index % 64)) != 0 {
            return Err(ProbeError::MmioPlanRejected);
        }
        let receipt = match MsixUnmaskPlan::new(vector_plan, &self.plans, idt_proof)?
            .execute_with_verified_receipt(sink)
        {
            Ok(receipt) => receipt,
            Err(error) => {
                // As the verified variant: an unverified
                // re-mask quarantines; a verified one leaves
                // the entry masked, unaccounted, retryable.
                if error == ProbeError::MsixRemaskVerificationFailed {
                    self.phase = MsixSessionPhase::Quarantined;
                }
                return Err(error);
            }
        };
        match self.read_pending_snapshot(pba_sink, post_out) {
            Ok(post_receipt) => {
                self.record_disposition(MsixEntryDisposition::IdtBound(receipt))?;
                Ok((readback, pre_receipt, post_receipt))
            }
            Err(error) => {
                // The unmask verified but its post-unmask
                // pending state cannot be observed: fail
                // closed. Verified re-mask (the function mask
                // is still set, so nothing can deliver
                // meanwhile); the snapshot error stands only
                // once vector control reads back exactly
                // masked, no receipt is returned, and the
                // entry stays unaccounted and retryable. An
                // unverified re-mask escalates and quarantines
                // the session instead.
                match sink.remask_entry_verified(vector_plan.entry_virtual, entry_index) {
                    Ok(_) => Err(error),
                    Err(_) => {
                        self.phase = MsixSessionPhase::Quarantined;
                        Err(ProbeError::MsixRemaskVerificationFailed)
                    }
                }
            }
        }
    }

    /// Read back this session's Pending Bit Array through
    /// `sink` into `out` (see
    /// [`MsixPbaWindowSink::read_pending_snapshot`]). Accepted
    /// only once the masked enable has verified (programming
    /// phase or after the function-mask clear — pending bits
    /// are meaningful only for an enabled function) and only
    /// through a PBA sink whose window and vector count are
    /// exactly this function's; a foreign or mismatched sink,
    /// a quarantined session, or a pre-enable attempt fails
    /// closed before any read. Read-only: this never changes
    /// entry accounting or session phase, and a pending bit
    /// for a masked entry is normal device behaviour the
    /// caller interprets, not an error here.
    pub fn read_pending_snapshot<B: MsixPbaReadBackend>(
        &self,
        sink: &mut MsixPbaWindowSink<B>,
        out: &mut [u64],
    ) -> Result<MsixPbaReadbackReceipt, ProbeError> {
        self.check_pba_sink(sink)?;
        sink.read_pending_snapshot(out)
    }

    /// Gate a PBA sink without reading it: session phase where
    /// pending bits are meaningful, and sink window/vector
    /// count exactly this function's. Split out of
    /// [`read_pending_snapshot`](Self::read_pending_snapshot)
    /// so composed flows can reject a foreign/mismatched sink
    /// before issuing any table or config write.
    fn check_pba_sink<B>(&self, sink: &MsixPbaWindowSink<B>) -> Result<(), ProbeError> {
        if !matches!(
            self.phase,
            MsixSessionPhase::Programming | MsixSessionPhase::FunctionMaskCleared
        ) {
            return Err(ProbeError::UnsupportedTransport);
        }
        self.check_pba_sink_window(sink)
    }

    /// Gate a PBA sink's window/vector-count identity without
    /// the phase check, so composed flows can reject a
    /// foreign/mismatched sink before the masked enable (or
    /// any other write) is issued.
    fn check_pba_sink_window<B>(&self, sink: &MsixPbaWindowSink<B>) -> Result<(), ProbeError> {
        let pba = self
            .plans
            .msix_pba
            .ok_or(ProbeError::UnsupportedTransport)?;
        let (base, length) = validate_msix_pba_window(pba, self.plan.vector_count)?;
        if sink.window_base() != base
            || sink.window_length() != length
            || sink.vector_count() != self.plan.vector_count
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        Ok(())
    }

    /// Build the gated clear plan from the accounted entries
    /// and the stored enable receipt. A premature attempt
    /// (wrong phase, entries still unaccounted) writes
    /// nothing, consumes nothing, and leaves the session
    /// usable; once the plan is built the session is
    /// quarantined until the executor's verified success
    /// moves it to cleared, because the attempt may issue
    /// the clear write.
    fn prepare_function_mask_clear(
        &mut self,
    ) -> Result<MsixFunctionMaskClearPlan<'idt>, ProbeError> {
        if self.phase != MsixSessionPhase::Programming {
            return Err(ProbeError::UnsupportedTransport);
        }
        if self.accounted_entry_count() != self.plan.vector_count {
            return Err(ProbeError::MmioPlanRejected);
        }
        let receipt = self
            .receipt
            .take()
            .ok_or(ProbeError::UnsupportedTransport)?;
        self.phase = MsixSessionPhase::Quarantined;
        let proof = MsixAllEntriesProof::from_accounted_entries(
            receipt,
            &self.plans,
            self.masked_entry_count,
            self.idt_bound_entry_count,
        )?;
        Ok(MsixFunctionMaskClearPlan::new(proof))
    }

    fn record_clear_result(
        &mut self,
        result: Result<MsixFunctionMaskClearReceipt, ProbeError>,
    ) -> Result<MsixFunctionMaskClearReceipt, ProbeError> {
        match result {
            Ok(receipt) => {
                self.phase = MsixSessionPhase::FunctionMaskCleared;
                Ok(receipt)
            }
            // Phase stays quarantined (set by
            // `prepare_function_mask_clear`): the clear write
            // may have been issued without verified read-back.
            Err(error) => Err(error),
        }
    }

    /// Execute the function-mask clear over the real CF8/CFC
    /// backend for the owned function, built from the
    /// ownership proof's own identity, behind the
    /// all-entries proof this session accounted. Reachable
    /// only once every entry is accounted; a premature
    /// attempt fails closed with nothing written and the
    /// session still usable. In test and non-x86_64 builds
    /// the backend performs no port I/O and a complete
    /// session's attempt fails closed with
    /// [`ProbeError::ConfigAccessFailed`] at the executor's
    /// first live re-read, quarantining the session.
    pub fn execute_function_mask_clear_cf8(
        &mut self,
    ) -> Result<MsixFunctionMaskClearReceipt, ProbeError> {
        let clear = self.prepare_function_mask_clear()?;
        // SAFETY: as `execute_masked_enable_cf8` — the held
        // ownership proof asserted every guarantee the sink
        // constructor requires for this exact function.
        let mut sink = unsafe { PciCf8ConfigSink::new(&self.proof.function) }?;
        let result = clear.execute(&mut sink);
        self.record_clear_result(result)
    }

    /// Execute the function-mask clear through a
    /// caller-supplied sink (an alternative platform backend,
    /// or a fake in tests), behind the same accounted
    /// all-entries proof. Unlike the CF8 path, sink identity
    /// cannot be bound here: the caller must guarantee `sink`
    /// addresses the owned function. Premature attempts and
    /// quarantine semantics match
    /// [`execute_function_mask_clear_cf8`](Self::execute_function_mask_clear_cf8).
    pub fn execute_function_mask_clear<S: MsixConfigSink>(
        &mut self,
        sink: &mut S,
    ) -> Result<MsixFunctionMaskClearReceipt, ProbeError> {
        let clear = self.prepare_function_mask_clear()?;
        let result = clear.execute(sink);
        self.record_clear_result(result)
    }

    /// PBA-gated variant of
    /// [`execute_function_mask_clear`](Self::execute_function_mask_clear):
    /// the whole Pending Bit Array is read back through this
    /// function's own PBA sink first, and the function-mask
    /// clear is issued only when no entry is pending. A stale
    /// pending bit would otherwise deliver the instant the
    /// function mask drops, before the driver has seen a real
    /// event. Any pending bit, a foreign/mismatched PBA sink,
    /// or a read failure fails closed BEFORE the clear is
    /// prepared: nothing is written, the session is not
    /// quarantined, and the caller may drain/investigate and
    /// retry, or choose the ungated clear explicitly. The
    /// gate proves the snapshot at read-back time only; the
    /// device updates the PBA asynchronously. Returns both
    /// receipts as evidence.
    pub fn execute_function_mask_clear_pba_gated<S: MsixConfigSink, B: MsixPbaReadBackend>(
        &mut self,
        sink: &mut S,
        pba_sink: &mut MsixPbaWindowSink<B>,
        out: &mut [u64],
    ) -> Result<(MsixFunctionMaskClearReceipt, MsixPbaReadbackReceipt), ProbeError> {
        let pba_receipt = self.read_pending_snapshot(pba_sink, out)?;
        if pba_receipt.pending_count() != 0 {
            return Err(ProbeError::MmioPlanRejected);
        }
        let clear_receipt = self.execute_function_mask_clear(sink)?;
        Ok((clear_receipt, pba_receipt))
    }

    /// CF8-bound variant of
    /// [`execute_function_mask_clear_pba_gated`](Self::execute_function_mask_clear_pba_gated):
    /// the same PBA-gated function-mask clear, but the
    /// config sink is not caller-supplied. The real
    /// CF8/CFC backend is built from the held ownership
    /// proof's own function identity — as
    /// [`execute_function_mask_clear_cf8`](Self::execute_function_mask_clear_cf8)
    /// builds its — removing the generic variant's
    /// remaining caller guarantee (that `sink` addresses
    /// the owned function) for the platform backend:
    /// config-space identity is bound by construction,
    /// exactly as the PBA sink window already is.
    ///
    /// Gate and failure semantics are the generic
    /// variant's, unchanged: building the sink performs
    /// no port I/O, so pending bits, a foreign/mismatched
    /// PBA sink, a wrong-sized buffer, or a read failure
    /// still fail closed before any config access, with
    /// the session not quarantined and the clear
    /// retryable; a premature clear (entries still
    /// unaccounted) likewise leaves the session usable.
    /// In test and non-x86_64 builds the backend performs
    /// no port I/O, so a complete session with a quiet
    /// PBA fails closed with
    /// [`ProbeError::ConfigAccessFailed`] at the clear
    /// executor's first live re-read, quarantining the
    /// session. Not hardware/QEMU-verified.
    pub fn execute_function_mask_clear_pba_gated_cf8<B: MsixPbaReadBackend>(
        &mut self,
        pba_sink: &mut MsixPbaWindowSink<B>,
        out: &mut [u64],
    ) -> Result<(MsixFunctionMaskClearReceipt, MsixPbaReadbackReceipt), ProbeError> {
        // SAFETY: as `execute_function_mask_clear_cf8` —
        // the held ownership proof asserted every guarantee
        // `PciCf8ConfigSink::new` requires for this exact
        // function, and it is held for the whole session.
        let mut sink = unsafe { PciCf8ConfigSink::new(&self.proof.function) }?;
        self.execute_function_mask_clear_pba_gated(&mut sink, pba_sink, out)
    }

    /// Verified re-mask of the function mask after a
    /// verified clear: write the masked-enable value (Enable
    /// and Function Mask both set, table size as proven,
    /// reserved bits zero) back through `sink` and require it
    /// to read back exactly; a write error, a read-back
    /// error, or any read-back mismatch is
    /// [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`],
    /// never the sink's raw error, so the caller can tell a
    /// proven re-mask from an unverified one. Only called by
    /// [`execute_function_mask_clear_full_flow`](Self::execute_function_mask_clear_full_flow)
    /// once the clear executor has already re-validated the
    /// capability header and Message Control live and verified
    /// the clear read-back, so the register identity is proven
    /// moments before; it is never used to paper over a clear
    /// executor failure, where the header/control state is
    /// unverified and quarantine is the fail-closed answer.
    fn remask_function_mask<S: MsixConfigSink>(&self, sink: &mut S) -> Result<(), ProbeError> {
        let offset = self.plan.capability_offset + 2;
        let value = (self.plan.vector_count - 1) | 0xc000;
        sink.write_config16(offset, value, MsixConfigWriteToken { _sealed: () })
            .map_err(|_| ProbeError::MsixFunctionMaskRemaskVerificationFailed)?;
        match sink.read_config16(offset) {
            Ok(readback) if readback == value => Ok(()),
            _ => Err(ProbeError::MsixFunctionMaskRemaskVerificationFailed),
        }
    }

    /// Full verified clear flow, composing the pieces above
    /// in order:
    ///
    /// 1. PBA gate: the whole Pending Bit Array is read back
    ///    through this function's own PBA sink and the flow
    ///    proceeds only when no entry is pending — exactly
    ///    [`execute_function_mask_clear_pba_gated`](Self::execute_function_mask_clear_pba_gated)'s
    ///    gate. Pending bits, a foreign/mismatched sink, or a
    ///    read failure fail closed before anything is
    ///    written; the session is not quarantined and the
    ///    caller may drain/investigate and retry.
    /// 2. Function-mask clear through
    ///    [`execute_function_mask_clear`](Self::execute_function_mask_clear):
    ///    live header/control re-validation, the one planned
    ///    write, and exact read-back verification, behind the
    ///    accounted all-entries proof. Any executor error
    ///    quarantines the session (the write may have been
    ///    issued without verified read-back); no re-mask is
    ///    attempted on this path because the register state
    ///    is unverified.
    /// 3. Post-clear PBA snapshot through the same session
    ///    sink, captured into `out` (the pre-clear snapshot
    ///    it overwrites was proven all-zero by the gate, so
    ///    no evidence is lost; the pre-clear receipt is
    ///    returned alongside). A nonzero post-clear pending
    ///    count is evidence, not an error: IDT-bound entries
    ///    may legitimately pend and deliver once the function
    ///    mask drops, and masked entries pend normally — the
    ///    caller interprets the returned receipt. But if the
    ///    snapshot itself cannot be captured (read failure or
    ///    reserved bits set), the flow fails closed: the
    ///    session is quarantined and the function mask is
    ///    re-masked with read-back verification (the safe
    ///    direction, mirroring the per-entry verified
    ///    unmask). The original snapshot error is returned,
    ///    with no receipts, only once that re-mask verifies;
    ///    if the re-mask cannot be verified the flow instead
    ///    returns
    ///    [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`]:
    ///    the Function Mask may still be clear while the
    ///    post-clear pending state is unobserved, and the
    ///    quarantined session permits no further operation.
    ///
    /// Returns `(clear, pre-clear PBA, post-clear PBA)`
    /// receipts as evidence. Both snapshots prove their
    /// read-back instants only; the device updates the PBA
    /// asynchronously.
    pub fn execute_function_mask_clear_full_flow<S: MsixConfigSink, B: MsixPbaReadBackend>(
        &mut self,
        sink: &mut S,
        pba_sink: &mut MsixPbaWindowSink<B>,
        out: &mut [u64],
    ) -> Result<
        (
            MsixFunctionMaskClearReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    > {
        let pre_receipt = self.read_pending_snapshot(pba_sink, out)?;
        if pre_receipt.pending_count() != 0 {
            return Err(ProbeError::MmioPlanRejected);
        }
        let clear_receipt = self.execute_function_mask_clear(sink)?;
        match self.read_pending_snapshot(pba_sink, out) {
            Ok(post_receipt) => Ok((clear_receipt, pre_receipt, post_receipt)),
            Err(error) => {
                // The clear verified but its post-clear
                // pending state cannot be observed: fail
                // closed. Quarantine first so no session
                // operation can proceed even if the re-mask
                // panics the backend, then re-mask with
                // read-back verification. The snapshot error
                // stands only once the re-mask verifies; an
                // unverified re-mask escalates, because the
                // Function Mask may still be clear. No
                // receipt is returned either way.
                self.phase = MsixSessionPhase::Quarantined;
                match self.remask_function_mask(sink) {
                    Ok(()) => Err(error),
                    Err(remask_error) => Err(remask_error),
                }
            }
        }
    }

    /// CF8-bound variant of
    /// [`execute_function_mask_clear_full_flow`](Self::execute_function_mask_clear_full_flow):
    /// the same full verified clear flow — PBA gate,
    /// verified function-mask clear, post-clear PBA
    /// snapshot — but the config sink is not
    /// caller-supplied. One real CF8/CFC backend is built
    /// from the held ownership proof's own function
    /// identity — as
    /// [`execute_function_mask_clear_cf8`](Self::execute_function_mask_clear_cf8)
    /// builds its — and that single sink instance drives
    /// both the clear and the verified function-mask
    /// re-mask if the post-clear snapshot fails. This
    /// removes the generic flow's remaining caller
    /// guarantee (that `sink` addresses the owned
    /// function) for the platform backend: config-space
    /// identity is bound by construction for the whole
    /// flow, exactly as the PBA sink window already is.
    ///
    /// Gate and failure semantics are the generic flow's,
    /// unchanged: building the sink performs no port I/O,
    /// so pending bits, a foreign/mismatched PBA sink, a
    /// wrong-sized buffer, or a gate read failure still
    /// fail closed before any config access, with the
    /// session not quarantined and the clear retryable; a
    /// clear-executor failure quarantines with no re-mask
    /// attempted, and a post-clear snapshot failure
    /// quarantines with a verified re-mask through this
    /// same sink — escalating to
    /// [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`]
    /// when that re-mask cannot be verified. In test and
    /// non-x86_64 builds the backend performs no port
    /// I/O, so a complete session with a quiet PBA fails
    /// closed with [`ProbeError::ConfigAccessFailed`] at
    /// the clear executor's first live re-read,
    /// quarantining the session before any post-clear
    /// snapshot is attempted. Not hardware/QEMU-verified.
    pub fn execute_function_mask_clear_full_flow_cf8<B: MsixPbaReadBackend>(
        &mut self,
        pba_sink: &mut MsixPbaWindowSink<B>,
        out: &mut [u64],
    ) -> Result<
        (
            MsixFunctionMaskClearReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    > {
        // SAFETY: as `execute_function_mask_clear_cf8` —
        // the held ownership proof asserted every guarantee
        // `PciCf8ConfigSink::new` requires for this exact
        // function, and it is held for the whole session,
        // so it covers both the clear and any re-mask this
        // flow may issue.
        let mut sink = unsafe { PciCf8ConfigSink::new(&self.proof.function) }?;
        self.execute_function_mask_clear_full_flow(&mut sink, pba_sink, out)
    }

    /// Full IDT-bound enable composition: the whole bring-up
    /// for a function whose every entry will deliver, in one
    /// call — masked enable, then
    /// [`program_and_unmask_entry_verified_pba_full_flow`](Self::program_and_unmask_entry_verified_pba_full_flow)
    /// for every entry, then
    /// [`execute_function_mask_clear_full_flow`](Self::execute_function_mask_clear_full_flow).
    /// No entry is left masked-only here; a caller wanting
    /// some entries masked drives
    /// [`execute_mixed_enable_full_flow`](Self::execute_mixed_enable_full_flow)
    /// or the per-entry operations and the clear itself
    /// instead.
    ///
    /// `vector_plans` must cover each entry
    /// `0..vector_count` exactly once (any order), and
    /// `mint_proof` is called once per plan, in slice order,
    /// with that plan's vector to mint its
    /// [`MsixIdtVectorProof`] — proofs are consumed per entry
    /// and cannot be supplied as a slice, so the caller mints
    /// each one (with that constructor's safety obligations)
    /// exactly when its entry is reached. `pre_out`/`post_out`
    /// are the per-entry PBA snapshot buffers, reused for
    /// every entry; the clear flow then reuses `post_out`, so
    /// on success it holds the post-clear snapshot.
    ///
    /// Fail-closed staging, mirroring the flows it composes:
    ///
    /// 1. Before anything is written or read and before
    ///    `mint_proof` is ever called: the session must still
    ///    await its masked enable, the plan set must cover
    ///    every entry exactly once at its planned address
    ///    with a device vector, both sinks must be this
    ///    function's own table/PBA windows, and both buffers
    ///    must be exactly the PBA qword count. A failure here
    ///    leaves the session untouched and the composition
    ///    retryable.
    /// 2. The masked enable through `config_sink` (the caller
    ///    must guarantee it addresses the owned function, as
    ///    [`execute_masked_enable`](Self::execute_masked_enable));
    ///    a failure quarantines the session, as there.
    /// 3. Each entry's PBA full flow in slice order. A proof
    ///    minting failure, a proof for the wrong vector, or a
    ///    per-entry failure stops the composition before the
    ///    clear is attempted: the function stays enabled with
    ///    the Function Mask set, entries already completed
    ///    stay accounted IDT-bound, the failing entry keeps
    ///    that flow's masked/unaccounted semantics, and later
    ///    entries are untouched. The session stays in
    ///    programming (not quarantined), so the caller can
    ///    finish manually — retry the entry, account the rest
    ///    masked, then clear — but the composition itself is
    ///    not re-runnable, as the enable is spent. The one
    ///    exception is an unverified post-unmask re-mask
    ///    ([`ProbeError::MsixRemaskVerificationFailed`]),
    ///    which quarantines the session: that entry may still
    ///    be unmasked while unaccounted.
    /// 4. The full clear flow. Its failures keep their
    ///    semantics: a pending PBA at the gate leaves a
    ///    complete session whose clear can be retried once
    ///    quiet, while an executor or post-clear snapshot
    ///    failure quarantines (with a verified function-mask
    ///    re-mask in the snapshot case, escalating to
    ///    [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`]
    ///    if that re-mask cannot be verified).
    ///
    /// On success every entry is accounted IDT-bound
    /// (`masked_entry_count` 0 in the returned clear receipt)
    /// and the Function Mask is verified clear. Returns the
    /// clear flow's `(clear, pre-clear PBA, post-clear PBA)`
    /// receipts; the per-entry read-back/PBA receipts are
    /// validated inside each entry flow and dropped, so the
    /// buffers hold only the last entry's pre snapshot and
    /// the post-clear snapshot as raw evidence.
    pub fn execute_idt_bound_enable_full_flow<S, B, P>(
        &mut self,
        config_sink: &mut S,
        table_sink: &mut MsixWindowSink<B>,
        pba_sink: &mut MsixPbaWindowSink<P>,
        vector_plans: &[MsixVectorPlan],
        mut mint_proof: impl FnMut(u8) -> Result<MsixIdtVectorProof<'idt>, ProbeError>,
        pre_out: &mut [u64],
        post_out: &mut [u64],
    ) -> Result<
        (
            MsixFunctionMaskClearReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    >
    where
        S: MsixConfigSink,
        B: MsixWriteBackend,
        P: MsixPbaReadBackend,
    {
        if self.phase != MsixSessionPhase::AwaitingMaskedEnable {
            return Err(ProbeError::UnsupportedTransport);
        }
        self.check_full_flow_plan_set(vector_plans)?;
        self.check_table_sink_window(table_sink)?;
        self.check_pba_sink_window(pba_sink)?;
        let qwords = (self.plan.vector_count as usize).div_ceil(64);
        if pre_out.len() != qwords || post_out.len() != qwords {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.execute_masked_enable(config_sink)?;
        for plan in vector_plans {
            let proof = mint_proof(plan.vector)?;
            self.program_and_unmask_entry_verified_pba_full_flow(
                plan, proof, table_sink, pba_sink, pre_out, post_out,
            )?;
        }
        self.execute_function_mask_clear_full_flow(config_sink, pba_sink, post_out)
    }

    /// CF8-bound variant of
    /// [`execute_idt_bound_enable_full_flow`](Self::execute_idt_bound_enable_full_flow):
    /// the same whole IDT-bound bring-up composition, but
    /// the config sink is not caller-supplied. One real
    /// CF8/CFC backend is built from the held ownership
    /// proof's own function identity — as
    /// [`execute_masked_enable_cf8`](Self::execute_masked_enable_cf8)
    /// and
    /// [`execute_function_mask_clear_cf8`](Self::execute_function_mask_clear_cf8)
    /// build theirs — and that single sink instance drives
    /// the masked enable, the function-mask clear, and the
    /// verified function-mask re-mask if the post-clear
    /// snapshot fails. This removes the generic
    /// composition's remaining caller guarantee (that
    /// `config_sink` addresses the owned function) for the
    /// platform backend: config-space identity is bound by
    /// construction for the whole composition, exactly as
    /// the table/PBA sink windows already are.
    ///
    /// Staging and failure semantics are the generic
    /// composition's, unchanged: a session that no longer
    /// awaits its masked enable is rejected before the sink
    /// is even built; the plan set, both sink windows, and
    /// both buffers are validated before anything is
    /// written or read and before `mint_proof` is called
    /// (building the sink performs no port I/O, so a
    /// validation failure still leaves the session
    /// untouched and the composition retryable); a masked
    /// enable failure quarantines the session; per-entry
    /// and clear-flow failures keep their fail-closed
    /// semantics, including quarantine with verified
    /// re-mask — escalating to
    /// [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`]
    /// when that re-mask cannot be verified — on a
    /// post-clear snapshot failure.
    ///
    /// In test and non-x86_64 builds the backend performs
    /// no port I/O, so a valid composition fails closed
    /// with [`ProbeError::ConfigAccessFailed`] at the
    /// masked enable's first live re-read and quarantines
    /// the session, with no proof minted and no table or
    /// PBA access issued. Not hardware/QEMU-verified.
    pub fn execute_idt_bound_enable_full_flow_cf8<B, P>(
        &mut self,
        table_sink: &mut MsixWindowSink<B>,
        pba_sink: &mut MsixPbaWindowSink<P>,
        vector_plans: &[MsixVectorPlan],
        mint_proof: impl FnMut(u8) -> Result<MsixIdtVectorProof<'idt>, ProbeError>,
        pre_out: &mut [u64],
        post_out: &mut [u64],
    ) -> Result<
        (
            MsixFunctionMaskClearReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    >
    where
        B: MsixWriteBackend,
        P: MsixPbaReadBackend,
    {
        if self.phase != MsixSessionPhase::AwaitingMaskedEnable {
            return Err(ProbeError::UnsupportedTransport);
        }
        // SAFETY: as `execute_masked_enable_cf8` — the held
        // ownership proof asserted every guarantee
        // `PciCf8ConfigSink::new` requires for this exact
        // function, and it is held for the whole session,
        // so it covers the enable, the clear, and any
        // re-mask this composition may issue.
        let mut config_sink = unsafe { PciCf8ConfigSink::new(&self.proof.function) }?;
        self.execute_idt_bound_enable_full_flow(
            &mut config_sink,
            table_sink,
            pba_sink,
            vector_plans,
            mint_proof,
            pre_out,
            post_out,
        )
    }

    /// Masked-only counterpart of
    /// [`execute_idt_bound_enable_full_flow`](Self::execute_idt_bound_enable_full_flow):
    /// the whole bring-up for a function whose entries are
    /// programmed but must not deliver yet (polling first,
    /// handlers installed later through a fresh session
    /// policy), in one call — masked enable, then
    /// [`program_masked_entry_verified`](Self::program_masked_entry_verified)
    /// for every entry, then
    /// [`execute_function_mask_clear_full_flow`](Self::execute_function_mask_clear_full_flow).
    /// No IDT proof is minted or needed and no entry is
    /// unmasked here; a caller wanting any entry to deliver
    /// drives the IDT-bound or mixed composition, or the
    /// per-entry operations, instead. `out` is the clear
    /// flow's PBA snapshot buffer (exactly the PBA qword
    /// count); on
    /// success it holds the post-clear snapshot. There is
    /// deliberately no per-entry PBA gate: a masked entry's
    /// pending bit is normal device behaviour and cannot
    /// deliver, so the whole-PBA gate at the clear — the
    /// one point where a stale pending bit could matter —
    /// is the only pending check this composition needs.
    ///
    /// Fail-closed staging, mirroring the IDT-bound
    /// composition:
    ///
    /// 1. Before anything is written or read: the session
    ///    must still await its masked enable, the plan set
    ///    must cover every entry exactly once at its planned
    ///    address with a device vector, both sinks must be
    ///    this function's own table/PBA windows, and `out`
    ///    must be exactly the PBA qword count. A failure
    ///    here leaves the session untouched and the
    ///    composition retryable.
    /// 2. The masked enable through `config_sink` (the
    ///    caller must guarantee it addresses the owned
    ///    function, as
    ///    [`execute_masked_enable`](Self::execute_masked_enable));
    ///    a failure quarantines the session, as there.
    /// 3. Each entry's verified masked programming in slice
    ///    order. A failure stops the composition before the
    ///    clear is attempted: the function stays enabled
    ///    with the Function Mask set, entries already
    ///    completed stay accounted masked, the failing entry
    ///    stays masked and unaccounted (its masked-first
    ///    sequence and exact read-back gate guarantee no
    ///    unmask was ever issued), and later entries are
    ///    untouched. The session stays in programming (not
    ///    quarantined), so the caller can finish manually —
    ///    retry the entry, account the rest masked, then
    ///    clear — but the composition itself is not
    ///    re-runnable, as the enable is spent.
    /// 4. The full clear flow. Its failures keep their
    ///    semantics: a pending PBA at the gate leaves a
    ///    complete session whose clear can be retried once
    ///    quiet, while an executor or post-clear snapshot
    ///    failure quarantines (with a verified function-mask
    ///    re-mask in the snapshot case, escalating to
    ///    [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`]
    ///    if that re-mask cannot be verified). A nonzero
    ///    post-clear pending count is evidence, not an
    ///    error: masked entries pend normally and still
    ///    cannot deliver.
    ///
    /// On success every entry is accounted masked
    /// (`idt_bound_entry_count` 0 in the returned clear
    /// receipt) and the Function Mask is verified clear, so
    /// the function is enabled with a fully programmed,
    /// fully masked table. Returns the clear flow's
    /// `(clear, pre-clear PBA, post-clear PBA)` receipts;
    /// the per-entry masked read-back receipts are validated
    /// inside each entry flow and dropped.
    pub fn execute_masked_enable_full_flow<S, B, P>(
        &mut self,
        config_sink: &mut S,
        table_sink: &mut MsixWindowSink<B>,
        pba_sink: &mut MsixPbaWindowSink<P>,
        vector_plans: &[MsixVectorPlan],
        out: &mut [u64],
    ) -> Result<
        (
            MsixFunctionMaskClearReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    >
    where
        S: MsixConfigSink,
        B: MsixWriteBackend,
        P: MsixPbaReadBackend,
    {
        if self.phase != MsixSessionPhase::AwaitingMaskedEnable {
            return Err(ProbeError::UnsupportedTransport);
        }
        self.check_full_flow_plan_set(vector_plans)?;
        self.check_table_sink_window(table_sink)?;
        self.check_pba_sink_window(pba_sink)?;
        let qwords = (self.plan.vector_count as usize).div_ceil(64);
        if out.len() != qwords {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.execute_masked_enable(config_sink)?;
        for plan in vector_plans {
            self.program_masked_entry_verified(plan, table_sink)?;
        }
        self.execute_function_mask_clear_full_flow(config_sink, pba_sink, out)
    }

    /// CF8-bound variant of
    /// [`execute_masked_enable_full_flow`](Self::execute_masked_enable_full_flow):
    /// the same masked-only bring-up composition, but the
    /// config sink is not caller-supplied. One real CF8/CFC
    /// backend is built from the held ownership proof's own
    /// function identity — as
    /// [`execute_idt_bound_enable_full_flow_cf8`](Self::execute_idt_bound_enable_full_flow_cf8)
    /// builds its — and that single sink instance drives
    /// the masked enable, the function-mask clear, and the
    /// verified function-mask re-mask if the post-clear
    /// snapshot fails. This removes the generic
    /// composition's remaining caller guarantee (that
    /// `config_sink` addresses the owned function) for the
    /// platform backend: config-space identity is bound by
    /// construction for the whole composition, exactly as
    /// the table/PBA sink windows already are. No IDT proof
    /// is involved on either variant.
    ///
    /// Staging and failure semantics are the generic
    /// composition's, unchanged: a session that no longer
    /// awaits its masked enable is rejected before the sink
    /// is even built; the plan set, both sink windows, and
    /// the snapshot buffer are validated before anything is
    /// written or read (building the sink performs no port
    /// I/O, so a validation failure still leaves the
    /// session untouched and the composition retryable); a
    /// masked enable failure quarantines the session;
    /// per-entry and clear-flow failures keep their
    /// fail-closed semantics, including quarantine with
    /// verified re-mask — escalating to
    /// [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`]
    /// when that re-mask cannot be verified — on a
    /// post-clear snapshot failure.
    ///
    /// In test and non-x86_64 builds the backend performs
    /// no port I/O, so a valid composition fails closed
    /// with [`ProbeError::ConfigAccessFailed`] at the
    /// masked enable's first live re-read and quarantines
    /// the session, with no table or PBA access issued.
    /// Not hardware/QEMU-verified.
    pub fn execute_masked_enable_full_flow_cf8<B, P>(
        &mut self,
        table_sink: &mut MsixWindowSink<B>,
        pba_sink: &mut MsixPbaWindowSink<P>,
        vector_plans: &[MsixVectorPlan],
        out: &mut [u64],
    ) -> Result<
        (
            MsixFunctionMaskClearReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    >
    where
        B: MsixWriteBackend,
        P: MsixPbaReadBackend,
    {
        if self.phase != MsixSessionPhase::AwaitingMaskedEnable {
            return Err(ProbeError::UnsupportedTransport);
        }
        // SAFETY: as `execute_masked_enable_cf8` — the held
        // ownership proof asserted every guarantee
        // `PciCf8ConfigSink::new` requires for this exact
        // function, and it is held for the whole session,
        // so it covers the enable, the clear, and any
        // re-mask this composition may issue.
        let mut config_sink = unsafe { PciCf8ConfigSink::new(&self.proof.function) }?;
        self.execute_masked_enable_full_flow(
            &mut config_sink,
            table_sink,
            pba_sink,
            vector_plans,
            out,
        )
    }

    /// Mixed counterpart of
    /// [`execute_idt_bound_enable_full_flow`](Self::execute_idt_bound_enable_full_flow)
    /// and
    /// [`execute_masked_enable_full_flow`](Self::execute_masked_enable_full_flow):
    /// the whole bring-up for a function where only some
    /// entries will deliver yet (one live queue vector, the
    /// rest programmed but masked), in one call — masked
    /// enable, then each entry's verified flow for its
    /// requested [`MsixEntryTarget`], then
    /// [`execute_function_mask_clear_full_flow`](Self::execute_function_mask_clear_full_flow).
    /// `targets` is parallel to `vector_plans`: a
    /// [`MsixEntryTarget::Masked`] entry goes through
    /// [`program_masked_entry_verified`](Self::program_masked_entry_verified)
    /// (no IDT proof minted for it, no unmask, no per-entry
    /// PBA gate — a masked entry's pending bit cannot
    /// deliver), and a [`MsixEntryTarget::IdtBound`] entry
    /// goes through
    /// [`program_and_unmask_entry_verified_pba_full_flow`](Self::program_and_unmask_entry_verified_pba_full_flow)
    /// with a proof minted by `mint_proof` for that plan's
    /// vector, in slice order. Entries are processed in
    /// slice order, so masked and IDT-bound work interleaves
    /// exactly as the caller listed it. `pre_out`/`post_out`
    /// are the IDT-bound entries' PBA snapshot buffers,
    /// reused per such entry; the clear flow then reuses
    /// `post_out`, so on success it holds the post-clear
    /// snapshot.
    ///
    /// The target set must be genuinely mixed — at least one
    /// entry of each kind. An all-masked or all-IDT-bound
    /// request is rejected before anything is written: those
    /// bring-ups already have their own compositions, with
    /// simpler signatures (no proof minting, or no target
    /// list), and silently accepting a degenerate target set
    /// here would leave two ways to ask for the same
    /// sequence with different failure surfaces.
    ///
    /// Fail-closed staging, mirroring the compositions it
    /// sits between:
    ///
    /// 1. Before anything is written or read and before
    ///    `mint_proof` is ever called: the session must still
    ///    await its masked enable, the plan set must cover
    ///    every entry exactly once at its planned address
    ///    with a device vector, `targets` must be parallel to
    ///    it and genuinely mixed, both sinks must be this
    ///    function's own table/PBA windows, and both buffers
    ///    must be exactly the PBA qword count. A failure here
    ///    leaves the session untouched and the composition
    ///    retryable.
    /// 2. The masked enable through `config_sink` (the caller
    ///    must guarantee it addresses the owned function, as
    ///    [`execute_masked_enable`](Self::execute_masked_enable));
    ///    a failure quarantines the session, as there.
    /// 3. Each entry's flow in slice order. A proof minting
    ///    failure, a proof for the wrong vector, or a
    ///    per-entry failure stops the composition before the
    ///    clear is attempted: the function stays enabled with
    ///    the Function Mask set, entries already completed
    ///    stay accounted with their requested disposition,
    ///    the failing entry keeps its flow's
    ///    masked/unaccounted semantics, and later entries are
    ///    untouched. The session stays in programming (not
    ///    quarantined), so the caller can finish manually —
    ///    retry the entry, account the rest masked, then
    ///    clear — but the composition itself is not
    ///    re-runnable, as the enable is spent. The one
    ///    exception is an unverified post-unmask re-mask
    ///    ([`ProbeError::MsixRemaskVerificationFailed`]),
    ///    which quarantines the session: that entry may still
    ///    be unmasked while unaccounted.
    /// 4. The full clear flow. Its failures keep their
    ///    semantics: a pending PBA at the gate leaves a
    ///    complete session whose clear can be retried once
    ///    quiet, while an executor or post-clear snapshot
    ///    failure quarantines (with a verified function-mask
    ///    re-mask in the snapshot case, escalating to
    ///    [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`]
    ///    if that re-mask cannot be verified). A nonzero
    ///    post-clear pending count is evidence, not an
    ///    error: IDT-bound entries may legitimately pend and
    ///    deliver, and masked entries pend normally and still
    ///    cannot.
    ///
    /// On success every entry is accounted with its
    /// requested disposition (both counts nonzero in the
    /// returned clear receipt) and the Function Mask is
    /// verified clear. Returns the clear flow's `(clear,
    /// pre-clear PBA, post-clear PBA)` receipts; the
    /// per-entry read-back/PBA receipts are validated inside
    /// each entry flow and dropped.
    pub fn execute_mixed_enable_full_flow<S, B, P>(
        &mut self,
        config_sink: &mut S,
        table_sink: &mut MsixWindowSink<B>,
        pba_sink: &mut MsixPbaWindowSink<P>,
        vector_plans: &[MsixVectorPlan],
        targets: &[MsixEntryTarget],
        mut mint_proof: impl FnMut(u8) -> Result<MsixIdtVectorProof<'idt>, ProbeError>,
        pre_out: &mut [u64],
        post_out: &mut [u64],
    ) -> Result<
        (
            MsixFunctionMaskClearReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    >
    where
        S: MsixConfigSink,
        B: MsixWriteBackend,
        P: MsixPbaReadBackend,
    {
        if self.phase != MsixSessionPhase::AwaitingMaskedEnable {
            return Err(ProbeError::UnsupportedTransport);
        }
        self.check_full_flow_plan_set(vector_plans)?;
        if targets.len() != vector_plans.len()
            || !targets.contains(&MsixEntryTarget::Masked)
            || !targets.contains(&MsixEntryTarget::IdtBound)
        {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.check_table_sink_window(table_sink)?;
        self.check_pba_sink_window(pba_sink)?;
        let qwords = (self.plan.vector_count as usize).div_ceil(64);
        if pre_out.len() != qwords || post_out.len() != qwords {
            return Err(ProbeError::MmioPlanRejected);
        }
        self.execute_masked_enable(config_sink)?;
        for (plan, target) in vector_plans.iter().zip(targets) {
            match target {
                MsixEntryTarget::Masked => {
                    self.program_masked_entry_verified(plan, table_sink)?;
                }
                MsixEntryTarget::IdtBound => {
                    let proof = mint_proof(plan.vector)?;
                    self.program_and_unmask_entry_verified_pba_full_flow(
                        plan, proof, table_sink, pba_sink, pre_out, post_out,
                    )?;
                }
            }
        }
        self.execute_function_mask_clear_full_flow(config_sink, pba_sink, post_out)
    }

    /// CF8-bound variant of
    /// [`execute_mixed_enable_full_flow`](Self::execute_mixed_enable_full_flow):
    /// the same mixed bring-up composition, but the config
    /// sink is not caller-supplied. One real CF8/CFC backend
    /// is built from the held ownership proof's own function
    /// identity — as
    /// [`execute_idt_bound_enable_full_flow_cf8`](Self::execute_idt_bound_enable_full_flow_cf8)
    /// and
    /// [`execute_masked_enable_full_flow_cf8`](Self::execute_masked_enable_full_flow_cf8)
    /// build theirs — and that single sink instance drives
    /// the masked enable, the function-mask clear, and the
    /// verified function-mask re-mask if the post-clear
    /// snapshot fails. This removes the generic
    /// composition's remaining caller guarantee (that
    /// `config_sink` addresses the owned function) for the
    /// platform backend: config-space identity is bound by
    /// construction for the whole composition, exactly as
    /// the table/PBA sink windows already are.
    ///
    /// Staging and failure semantics are the generic
    /// composition's, unchanged: a session that no longer
    /// awaits its masked enable is rejected before the sink
    /// is even built; the plan set, the parallel genuinely
    /// mixed target set, both sink windows, and both buffers
    /// are validated before anything is written or read and
    /// before `mint_proof` is called (building the sink
    /// performs no port I/O, so a validation failure still
    /// leaves the session untouched and the composition
    /// retryable); a masked enable failure quarantines the
    /// session; per-entry and clear-flow failures keep their
    /// fail-closed semantics, including quarantine with
    /// verified re-mask — escalating to
    /// [`ProbeError::MsixFunctionMaskRemaskVerificationFailed`]
    /// when that re-mask cannot be verified — on a
    /// post-clear snapshot failure.
    ///
    /// In test and non-x86_64 builds the backend performs
    /// no port I/O, so a valid composition fails closed
    /// with [`ProbeError::ConfigAccessFailed`] at the
    /// masked enable's first live re-read and quarantines
    /// the session, with no proof minted and no table or
    /// PBA access issued. Not hardware/QEMU-verified.
    pub fn execute_mixed_enable_full_flow_cf8<B, P>(
        &mut self,
        table_sink: &mut MsixWindowSink<B>,
        pba_sink: &mut MsixPbaWindowSink<P>,
        vector_plans: &[MsixVectorPlan],
        targets: &[MsixEntryTarget],
        mint_proof: impl FnMut(u8) -> Result<MsixIdtVectorProof<'idt>, ProbeError>,
        pre_out: &mut [u64],
        post_out: &mut [u64],
    ) -> Result<
        (
            MsixFunctionMaskClearReceipt,
            MsixPbaReadbackReceipt,
            MsixPbaReadbackReceipt,
        ),
        ProbeError,
    >
    where
        B: MsixWriteBackend,
        P: MsixPbaReadBackend,
    {
        if self.phase != MsixSessionPhase::AwaitingMaskedEnable {
            return Err(ProbeError::UnsupportedTransport);
        }
        // SAFETY: as `execute_masked_enable_cf8` — the held
        // ownership proof asserted every guarantee
        // `PciCf8ConfigSink::new` requires for this exact
        // function, and it is held for the whole session,
        // so it covers the enable, the clear, and any
        // re-mask this composition may issue.
        let mut config_sink = unsafe { PciCf8ConfigSink::new(&self.proof.function) }?;
        self.execute_mixed_enable_full_flow(
            &mut config_sink,
            table_sink,
            pba_sink,
            vector_plans,
            targets,
            mint_proof,
            pre_out,
            post_out,
        )
    }
}

/// Inputs `prepare` needs from the platform: the function's
/// 256-byte config-space snapshot and its sized BAR lengths
/// (0 = unimplemented/unassigned/unsized, upper half of a
/// 64-bit BAR always 0).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VirtioProbeInputs {
    pub config: [u8; 256],
    pub bar_sizes: [u64; 6],
}

impl From<PciError> for ProbeError {
    fn from(value: PciError) -> Self {
        match value {
            PciError::NotVirtio => Self::NotVirtio,
            PciError::InvalidBar | PciError::AddressOverflow => Self::InvalidBar,
            PciError::UnsupportedTransport
            | PciError::MissingCommonCapability
            | PciError::MissingNotifyCapability
            | PciError::InvalidCapabilityList
            | PciError::DuplicateCapability
            | PciError::InvalidConfigOffset => Self::UnsupportedTransport,
            PciError::InvalidQueueCount => Self::CapacityExceeded,
        }
    }
}

/// Pure admission/translation layer between bounded PCI enumeration and the
/// validated modern VirtIO PCI transport. It performs no MMIO writes; the
/// platform-specific register-access layer owns that step.
pub struct VirtioPciProbe;

impl VirtioPciProbe {
    pub const fn classify(function: &PciFunction) -> Result<VirtioDeviceKind, ProbeError> {
        if function.vendor_id != VIRTIO_VENDOR_ID {
            return Err(ProbeError::NotVirtio);
        }
        Ok(match function.device_id {
            0x1041 => VirtioDeviceKind::Network,
            0x1042 => VirtioDeviceKind::Block,
            _ => VirtioDeviceKind::Unknown,
        })
    }

    /// Prepare a transport from the device's own capability list.
    ///
    /// `config` is the caller's 256-byte config-space snapshot for
    /// `function`; `bar_sizes` are the platform-sized BAR lengths
    /// (0 = unassigned/unsized). Common/notify/device/ISR windows
    /// are resolved from the BAR index and offset each capability
    /// actually names — there is no BAR0/BAR1 assumption — and any
    /// missing capability, snapshot/function mismatch, overlapping
    /// or wrapping BAR window, or region (VirtIO or MSI-X
    /// table/PBA) that does not fit an assigned memory BAR
    /// fails closed.
    pub fn prepare(
        function: PciFunction,
        config: &[u8],
        bar_sizes: [u64; 6],
        features: VirtioFeatures,
        queue_limit: u16,
    ) -> Result<(VirtioDeviceKind, VirtioPciTransport), ProbeError> {
        let kind = Self::classify(&function)?;
        if function.header_type != 0
            || function.bar0 != function.bars[0]
            || function.bar1 != function.bars[1]
        {
            return Err(ProbeError::InvalidBar);
        }
        // The snapshot must describe this exact function: same
        // device and the same BAR registers enumeration decoded,
        // otherwise capability offsets would be applied to the
        // wrong windows.
        if config.len() < 256
            || u16::from_le_bytes([config[0x02], config[0x03]]) != function.device_id
            || (0..6).any(|index| {
                let at = 0x10 + 4 * index;
                u32::from_le_bytes([config[at], config[at + 1], config[at + 2], config[at + 3]])
                    != function.bars[index]
            })
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        // Capability regions enter BAR resolution only through the
        // validated plan, never as a bare parse result.
        let regions = VirtioPciCapabilityPlan::parse(config)
            .map_err(ProbeError::from)?
            .regions();
        // Validate the BAR windows themselves, not only the regions
        // resolved inside them: overlapping or address-wrapping BAR
        // windows make decode ambiguous even when the resolved
        // regions happen to be disjoint. collect_inputs enforces
        // this while sizing; the pure path must not admit what the
        // platform path rejects.
        Self::validate_bar_windows(&function, &bar_sizes)?;
        // MSI-X table/PBA windows get the same BAR resolution as
        // the VirtIO regions: the parser proved BIR range,
        // non-wrapping extents, and same-BAR disjointness, but
        // only this layer knows whether each BIR names an
        // assigned memory BAR (not I/O, reserved, a 64-bit BAR's
        // upper slot, or an absent/zero-size BAR) and whether
        // offset+length fits that BAR's sized length. The device
        // must not be admitted with interrupt windows that would
        // fault or alias when programmed, even though this
        // transport does not program MSI-X yet. Resolved windows
        // cannot alias the VirtIO regions: same-BAR disjointness
        // is the parser's proof, and validate_bar_windows has
        // already rejected overlapping assigned BAR windows.
        let (msix_table, msix_pba) = match regions.msix {
            Some(msix) => (
                Some(Self::resolve_region(&function, msix.table, &bar_sizes)?),
                Some(Self::resolve_region(&function, msix.pba, &bar_sizes)?),
            ),
            None => (None, None),
        };
        let caps = VirtioPciCapabilities {
            common_cfg: Self::resolve_region(&function, regions.common, &bar_sizes)?,
            notify_cfg: Self::resolve_region(&function, regions.notify.region, &bar_sizes)?,
            device_cfg: regions
                .device
                .map(|region| Self::resolve_region(&function, region, &bar_sizes))
                .transpose()?,
            isr_cfg: regions
                .isr
                .map(|region| Self::resolve_region(&function, region, &bar_sizes))
                .transpose()?,
            msix_table,
            msix_pba,
            notify_off_multiplier: regions.notify.notify_off_multiplier,
            is_modern: true,
        };
        let transport = VirtioPciTransport::new(function_id(function), caps, features, queue_limit)
            .map_err(ProbeError::from)?;
        Ok((kind, transport))
    }

    /// Platform caller for `prepare`: read the 256-byte config
    /// snapshot for `function` through `config_space`, size every
    /// BAR with the standard write-all-ones probe, and validate
    /// the resulting windows. Decode (command bits 0/1) is
    /// disabled while BARs are probed; every BAR and the command
    /// register are restored to their original values and the
    /// restore is read-back verified, on success and on failure.
    /// Fails closed on a snapshot that does not match the
    /// enumerated function, non-contiguous sizing masks, and
    /// assigned BAR windows that are misaligned, wrap, or overlap
    /// another BAR in the same address space.
    pub fn collect_inputs<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
    ) -> Result<VirtioProbeInputs, ProbeError> {
        Self::classify(function)?;
        if function.header_type != 0
            || function.device >= 32
            || function.function >= 8
            || function.bar0 != function.bars[0]
            || function.bar1 != function.bars[1]
        {
            return Err(ProbeError::InvalidBar);
        }
        let mut config = [0u8; 256];
        for index in 0..64 {
            let value = config_space
                .read32(
                    function.bus,
                    function.device,
                    function.function,
                    (index * 4) as u8,
                )
                .map_err(|_| ProbeError::ConfigAccessFailed)?;
            config[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        // The snapshot must be this exact function before any BAR
        // is touched; sizing a different function than the one
        // whose capabilities will be parsed would be unsound.
        if u16::from_le_bytes([config[0x00], config[0x01]]) != function.vendor_id
            || u16::from_le_bytes([config[0x02], config[0x03]]) != function.device_id
            || config[0x0e] & 0x7f != 0
            || (0..6).any(|index| {
                let at = 0x10 + 4 * index;
                u32::from_le_bytes([config[at], config[at + 1], config[at + 2], config[at + 3]])
                    != function.bars[index]
            })
        {
            return Err(ProbeError::UnsupportedTransport);
        }
        let command = u16::from_le_bytes([config[0x04], config[0x05]]);
        // Disable I/O + memory decode while BARs hold all-ones so
        // the device cannot claim transactions at the probe mask.
        // Only the command half is written (status half zero) so
        // write-1-to-clear status bits are never cleared.
        Self::write_command(config_space, function, command & !0x3)?;
        let sized = Self::size_bars(config_space, function)
            .and_then(|sizes| Self::validate_bar_windows(function, &sizes).map(|()| sizes));
        let restored = Self::write_command(config_space, function, command);
        match (sized, restored) {
            (Ok(bar_sizes), Ok(())) => Ok(VirtioProbeInputs { config, bar_sizes }),
            (Err(error), Ok(())) => Err(error),
            // A failed command restore leaves decode state unknown:
            // report that over any sizing result.
            (_, Err(error)) => Err(error),
        }
    }

    /// Collect the snapshot + BAR sizes from the platform config
    /// space and prepare the transport in one call.
    pub fn prepare_from_config_space<C: ConfigSpace>(
        config_space: &mut C,
        function: PciFunction,
        features: VirtioFeatures,
        queue_limit: u16,
    ) -> Result<(VirtioDeviceKind, VirtioPciTransport), ProbeError> {
        let inputs = Self::collect_inputs(config_space, &function)?;
        Self::prepare(
            function,
            &inputs.config,
            inputs.bar_sizes,
            features,
            queue_limit,
        )
    }

    /// Plan MMIO mappings for a prepared transport's resolved config
    /// windows, allocating virtual extents sequentially from
    /// `virtual_base` (which must lie inside the kernel MMIO region;
    /// `KERNEL_MMIO_BASE` for the first function, then each plan
    /// set's `next_virtual_base`). Fails closed on I/O-space windows
    /// and on any extent the bounded MMIO region cannot hold. This
    /// installs nothing and touches no device register.
    pub fn mmio_mapping_plans(
        caps: &VirtioPciCapabilities,
        virtual_base: u64,
    ) -> Result<VirtioMmioPlans, ProbeError> {
        caps.validate().map_err(ProbeError::from)?;
        let windows = [
            Some(caps.common_cfg),
            Some(caps.notify_cfg),
            caps.device_cfg,
            caps.isr_cfg,
            caps.msix_table,
            caps.msix_pba,
        ];
        let mut plans: [Option<MmioMappingPlan>; 6] = [None; 6];
        let mut next = virtual_base;
        for (index, window) in windows.into_iter().enumerate() {
            let Some(window) = window else { continue };
            if window.is_io {
                return Err(ProbeError::MmioPlanRejected);
            }
            // Slots at or past `count` are never passed to the plan
            // constructor; the zero plan is only array initialization.
            let mut existing = [MmioMappingPlan {
                virtual_start: 0,
                physical_start: 0,
                page_count: 0,
                window_offset: 0,
                window_length: 0,
            }; 6];
            let mut count = 0;
            for plan in plans.iter().flatten() {
                existing[count] = *plan;
                count += 1;
            }
            let plan = MmioMappingPlan::new(window.base, window.size, next, &existing[..count])
                .map_err(|_| ProbeError::MmioPlanRejected)?;
            next = plan.virtual_end();
            plans[index] = Some(plan);
        }
        Ok(VirtioMmioPlans {
            common: plans[0].ok_or(ProbeError::MmioPlanRejected)?,
            notify: plans[1].ok_or(ProbeError::MmioPlanRejected)?,
            device: plans[2],
            isr: plans[3],
            msix_table: plans[4],
            msix_pba: plans[5],
        })
    }

    fn write_command<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
        command: u16,
    ) -> Result<(), ProbeError> {
        config_space
            .write32(
                function.bus,
                function.device,
                function.function,
                0x04,
                command as u32,
            )
            .map_err(|_| ProbeError::ConfigAccessFailed)?;
        let readback = config_space
            .read32(function.bus, function.device, function.function, 0x04)
            .map_err(|_| ProbeError::ConfigAccessFailed)?;
        if readback as u16 != command {
            return Err(ProbeError::ConfigAccessFailed);
        }
        Ok(())
    }

    fn size_bars<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
    ) -> Result<[u64; 6], ProbeError> {
        let mut sizes = [0u64; 6];
        let mut index = 0;
        while index < 6 {
            let (size, width) = Self::size_one_bar(config_space, function, index)?;
            sizes[index] = size;
            index += width;
        }
        Ok(sizes)
    }

    /// Size BAR `index`, returning its length and slot width
    /// (2 for a 64-bit BAR, whose upper slot is probed and
    /// restored with it). The original value(s) are always
    /// restored and read-back verified before returning.
    fn size_one_bar<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
        index: usize,
    ) -> Result<(u64, usize), ProbeError> {
        let offset = (0x10 + 4 * index) as u8;
        let original = function.bars[index];
        let probed = (|| {
            config_space
                .write32(
                    function.bus,
                    function.device,
                    function.function,
                    offset,
                    u32::MAX,
                )
                .map_err(|_| ProbeError::ConfigAccessFailed)?;
            let mask_low = config_space
                .read32(function.bus, function.device, function.function, offset)
                .map_err(|_| ProbeError::ConfigAccessFailed)?;
            if mask_low == 0 {
                return Ok((0, 1));
            }
            if mask_low & 1 != 0 {
                // I/O BAR: address bits are 31:2.
                if mask_low & !0x3 == 0 {
                    return Err(ProbeError::InvalidBar);
                }
                let mask = (mask_low & !0x3) as u64 | 0xffff_ffff_0000_0000;
                return Ok((Self::decode_bar_size(mask, true)?, 1));
            }
            match (mask_low >> 1) & 0x3 {
                0 => {
                    if mask_low & !0xf == 0 {
                        return Err(ProbeError::InvalidBar);
                    }
                    let mask = (mask_low & !0xf) as u64 | 0xffff_ffff_0000_0000;
                    Ok((Self::decode_bar_size(mask, false)?, 1))
                }
                2 => {
                    if index + 1 >= 6 {
                        return Err(ProbeError::InvalidBar);
                    }
                    let upper_offset = offset + 4;
                    config_space
                        .write32(
                            function.bus,
                            function.device,
                            function.function,
                            upper_offset,
                            u32::MAX,
                        )
                        .map_err(|_| ProbeError::ConfigAccessFailed)?;
                    let mask_high = config_space
                        .read32(
                            function.bus,
                            function.device,
                            function.function,
                            upper_offset,
                        )
                        .map_err(|_| ProbeError::ConfigAccessFailed);
                    // Restore the upper half even if its mask read
                    // failed; the low half is restored by the caller
                    // path below either way.
                    let restored = Self::restore_bar(
                        config_space,
                        function,
                        upper_offset,
                        function.bars[index + 1],
                    );
                    let mask_high = mask_high?;
                    restored?;
                    let mask = ((mask_high as u64) << 32) | (mask_low & !0xf) as u64;
                    Ok((Self::decode_bar_size(mask, false)?, 2))
                }
                // Reserved BAR types cannot be sized; leave size 0
                // so capability resolution rejects them if named.
                _ => Ok((0, 1)),
            }
        })();
        let restored = Self::restore_bar(config_space, function, offset, original);
        match (probed, restored) {
            (Ok(result), Ok(())) => Ok(result),
            (Err(error), Ok(())) => Err(error),
            (_, Err(error)) => Err(error),
        }
    }

    fn restore_bar<C: ConfigSpace>(
        config_space: &mut C,
        function: &PciFunction,
        offset: u8,
        original: u32,
    ) -> Result<(), ProbeError> {
        config_space
            .write32(
                function.bus,
                function.device,
                function.function,
                offset,
                original,
            )
            .map_err(|_| ProbeError::ConfigAccessFailed)?;
        let readback = config_space
            .read32(function.bus, function.device, function.function, offset)
            .map_err(|_| ProbeError::ConfigAccessFailed)?;
        if readback != original {
            return Err(ProbeError::InvalidBar);
        }
        Ok(())
    }

    /// Decode a write-all-ones BAR mask (flag bits already
    /// cleared, upper bits all-ones for a 32-bit BAR) into a
    /// length. Pure and fail-closed: a zero mask is an
    /// unimplemented BAR (length 0); any other mask must be a
    /// contiguous run of high bits giving a power-of-two length
    /// of at least 16 bytes (memory) or 4 bytes (I/O).
    pub fn decode_bar_size(mask: u64, is_io: bool) -> Result<u64, ProbeError> {
        if mask == 0 {
            return Ok(0);
        }
        let size = (!mask).wrapping_add(1);
        let minimum = if is_io { 4 } else { 16 };
        if size < minimum || !size.is_power_of_two() || mask != !(size - 1) {
            return Err(ProbeError::InvalidBar);
        }
        Ok(size)
    }

    /// Validate sized BAR windows against each other: assigned
    /// BARs must be power-of-two sized, base-aligned, and
    /// non-wrapping, and no two assigned BARs in the same
    /// address space (memory vs I/O) may overlap. The sizes
    /// themselves must be ones BAR sizing could have produced
    /// (`decode_bar_size`): zero, or a power of two of at least
    /// 16 bytes (memory) / 4 bytes (I/O) — and exactly zero for
    /// reserved BAR types and for the upper slot of a 64-bit
    /// BAR, which sizing never sizes. `prepare` takes sizes
    /// from its caller, so without this the pure path would
    /// admit size tables `collect_inputs` can never return.
    /// Unassigned BARs (base 0) are left for capability
    /// resolution to reject if a capability names them; an
    /// assigned base with a zero sized length is inconsistent
    /// and fails here.
    pub fn validate_bar_windows(
        function: &PciFunction,
        bar_sizes: &[u64; 6],
    ) -> Result<(), ProbeError> {
        // (is_io, start, end) for assigned BARs seen so far.
        let mut windows = [(false, 0u64, 0u64); 6];
        let mut count = 0;
        let mut index = 0;
        while index < 6 {
            let raw = function.bars[index];
            let size = bar_sizes[index];
            let is_io = raw & 1 != 0;
            let is_64bit = is_64bit_memory_bar(raw);
            if !is_io && !is_64bit && (raw >> 1) & 0x3 != 0 {
                // Reserved type: sizing leaves its length at 0.
                if size != 0 {
                    return Err(ProbeError::InvalidBar);
                }
                index += 1;
                continue;
            }
            if is_64bit {
                // The walk jumps over the upper slot below, so its
                // (always-zero) sized length is checked here, at
                // the BAR that owns it.
                if index + 1 >= 6 || bar_sizes[index + 1] != 0 {
                    return Err(ProbeError::InvalidBar);
                }
            }
            let minimum = if is_io { 4 } else { 16 };
            if size != 0 && (size < minimum || !size.is_power_of_two()) {
                return Err(ProbeError::InvalidBar);
            }
            let base = if is_io {
                (raw & !0x3) as u64
            } else if is_64bit {
                if index + 1 >= 6 {
                    return Err(ProbeError::InvalidBar);
                }
                ((function.bars[index + 1] as u64) << 32) | (raw & !0xf) as u64
            } else {
                (raw & !0xf) as u64
            };
            if base != 0 {
                if size == 0 || !size.is_power_of_two() || base & (size - 1) != 0 {
                    return Err(ProbeError::InvalidBar);
                }
                let end = base.checked_add(size).ok_or(ProbeError::InvalidBar)?;
                for &(other_io, other_start, other_end) in &windows[..count] {
                    if other_io == is_io && base < other_end && other_start < end {
                        return Err(ProbeError::InvalidBar);
                    }
                }
                windows[count] = (is_io, base, end);
                count += 1;
            }
            index += if is_64bit { 2 } else { 1 };
        }
        Ok(())
    }

    /// Resolve one capability region to an absolute window inside
    /// the BAR it names. Fails closed on: BAR index past BAR5, a
    /// region naming the upper half of a 64-bit BAR, I/O or
    /// reserved BAR types, an unassigned/unsized, sub-16-byte, or
    /// non-power-of-two BAR, a BAR base misaligned to its size, and a region that
    /// overflows or extends past the end of its BAR. A genuine
    /// 64-bit memory BAR is decoded with its upper half.
    pub fn resolve_region(
        function: &PciFunction,
        region: VirtioCapRegion,
        bar_sizes: &[u64; 6],
    ) -> Result<Bar, ProbeError> {
        let index = region.bar as usize;
        if index >= function.bars.len() || region.length == 0 {
            return Err(ProbeError::InvalidBar);
        }
        // The slot after a 64-bit BAR holds its upper address bits,
        // not an independent BAR a capability may point into.
        if index > 0 && is_64bit_memory_bar(function.bars[index - 1]) {
            return Err(ProbeError::InvalidBar);
        }
        let raw = function.bars[index];
        // Modern VirtIO capability structures live in memory BARs.
        if raw & 1 != 0 {
            return Err(ProbeError::InvalidBar);
        }
        let base = match (raw >> 1) & 0x3 {
            0 => (raw & !0xf) as u64,
            2 if index + 1 < function.bars.len() => {
                ((function.bars[index + 1] as u64) << 32) | (raw & !0xf) as u64
            }
            // 1/3 reserved; 2 in BAR5 has no upper half.
            _ => return Err(ProbeError::InvalidBar),
        };
        let bar_size = bar_sizes[index];
        // Memory BARs are at least 16 bytes (see decode_bar_size);
        // a smaller supplied size cannot come from real sizing.
        if base == 0 || bar_size < 16 || !bar_size.is_power_of_two() || base & (bar_size - 1) != 0 {
            return Err(ProbeError::InvalidBar);
        }
        let region_end = (region.offset as u64)
            .checked_add(region.length as u64)
            .ok_or(ProbeError::InvalidBar)?;
        if region_end > bar_size {
            return Err(ProbeError::InvalidBar);
        }
        let bar = Bar {
            base: base
                .checked_add(region.offset as u64)
                .ok_or(ProbeError::InvalidBar)?,
            size: region.length as u64,
            is_io: false,
            prefetchable: raw & 0x8 != 0,
        };
        bar.validate().map_err(|_| ProbeError::InvalidBar)?;
        Ok(bar)
    }
}

const fn is_64bit_memory_bar(raw: u32) -> bool {
    raw & 1 == 0 && (raw >> 1) & 0x3 == 2
}

const fn function_id(function: PciFunction) -> PciId {
    PciId {
        vendor: function.vendor_id,
        device: function.device_id,
        class: function.class_code,
        subclass: function.subclass,
        prog_if: function.prog_if,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::virtio_pci::{
        PCI_CAP_ID_VENDOR, VIRTIO_PCI_CAP_COMMON_CFG, VIRTIO_PCI_CAP_DEVICE_CFG,
        VIRTIO_PCI_CAP_ISR_CFG, VIRTIO_PCI_CAP_NOTIFY_CFG,
    };

    #[test]
    fn pci_cf8_address_encoding_and_validation() {
        // Enable + bus 3, device 5, function 2, register 0x62:
        // dword-aligned to 0x60, data lane at CFC+2.
        assert_eq!(pci_cf8_address(3, 5, 2, 0x62), Some(0x8003_2A60));
        assert_eq!(pci_cfc_port16(0x62), 0xCFE);
        assert_eq!(pci_cf8_address(0, 0, 0, 0), Some(0x8000_0000));
        assert_eq!(pci_cfc_port16(0), 0xCFC);
        assert_eq!(pci_cf8_address(255, 31, 7, 254), Some(0x80FF_FFFC));
        // Out-of-range device/function, odd offset, and extended
        // config space (>= 256) are all unreachable, fail closed.
        assert_eq!(pci_cf8_address(0, 32, 0, 0), None);
        assert_eq!(pci_cf8_address(0, 0, 8, 0), None);
        assert_eq!(pci_cf8_address(0, 0, 0, 1), None);
        assert_eq!(pci_cf8_address(0, 0, 0, 256), None);
    }

    #[test]
    fn pci_cf8_sink_rejects_bad_function_and_offsets_without_io() {
        let mut bad = network_function();
        bad.device = 32;
        assert!(matches!(
            unsafe { PciCf8ConfigSink::new(&bad) },
            Err(ProbeError::ConfigAccessFailed)
        ));
        let mut sink = unsafe { PciCf8ConfigSink::new(&network_function()) }.unwrap();
        // Odd/extended offsets fail before any port access; in
        // test builds even a valid offset performs no I/O and
        // reports ConfigAccessFailed rather than faking a value.
        assert_eq!(sink.read_config16(1), Err(ProbeError::ConfigAccessFailed));
        assert_eq!(sink.read_config16(256), Err(ProbeError::ConfigAccessFailed));
        assert_eq!(
            sink.read_config16(0x62),
            Err(ProbeError::ConfigAccessFailed)
        );
    }

    /// Common/notify in BAR2, device/ISR in prefetchable BAR4;
    /// BAR0/BAR1 unassigned, proving no fixed-BAR assumption.
    const fn network_function() -> PciFunction {
        PciFunction {
            bus: 0,
            device: 5,
            function: 0,
            vendor_id: VIRTIO_VENDOR_ID,
            device_id: 0x1041,
            class_code: 0x02,
            subclass: 0,
            prog_if: 0,
            header_type: 0,
            multifunction: false,
            bar0: 0,
            bar1: 0,
            bars: [0, 0, 0x4000, 0, 0x6008, 0],
        }
    }

    const BAR_SIZES: [u64; 6] = [0, 0, 0x2000, 0, 0x1000, 0];

    fn put_cap(
        config: &mut [u8; 256],
        at: usize,
        next: u8,
        cap_len: u8,
        cfg_type: u8,
        bar: u8,
        offset: u32,
        length: u32,
    ) {
        config[at] = PCI_CAP_ID_VENDOR;
        config[at + 1] = next;
        config[at + 2] = cap_len;
        config[at + 3] = cfg_type;
        config[at + 4] = bar;
        config[at + 8..at + 12].copy_from_slice(&offset.to_le_bytes());
        config[at + 12..at + 16].copy_from_slice(&length.to_le_bytes());
    }

    fn config_for(function: &PciFunction) -> [u8; 256] {
        let mut config = [0u8; 256];
        config[0x00..0x02].copy_from_slice(&function.vendor_id.to_le_bytes());
        config[0x02..0x04].copy_from_slice(&function.device_id.to_le_bytes());
        config[0x06..0x08].copy_from_slice(&(1u16 << 4).to_le_bytes());
        for (index, bar) in function.bars.iter().enumerate() {
            config[0x10 + 4 * index..0x14 + 4 * index].copy_from_slice(&bar.to_le_bytes());
        }
        config[0x34] = 0x40;
        put_cap(
            &mut config,
            0x40,
            0x50,
            16,
            VIRTIO_PCI_CAP_COMMON_CFG,
            2,
            0x40,
            56,
        );
        put_cap(
            &mut config,
            0x50,
            0x64,
            20,
            VIRTIO_PCI_CAP_NOTIFY_CFG,
            2,
            0x1000,
            0x100,
        );
        config[0x50 + 16..0x50 + 20].copy_from_slice(&4u32.to_le_bytes());
        put_cap(
            &mut config,
            0x64,
            0x74,
            16,
            VIRTIO_PCI_CAP_DEVICE_CFG,
            4,
            0x20,
            0x40,
        );
        put_cap(
            &mut config,
            0x74,
            0,
            16,
            VIRTIO_PCI_CAP_ISR_CFG,
            4,
            0x100,
            1,
        );
        config
    }

    fn prepare(
        function: PciFunction,
        config: &[u8],
    ) -> Result<(VirtioDeviceKind, VirtioPciTransport), ProbeError> {
        VirtioPciProbe::prepare(function, config, BAR_SIZES, VirtioFeatures::VERSION_1, 4)
    }

    #[test]
    fn classifies_supported_virtio_devices() {
        assert_eq!(
            VirtioPciProbe::classify(&network_function()),
            Ok(VirtioDeviceKind::Network)
        );
        let block = PciFunction {
            device_id: 0x1042,
            ..network_function()
        };
        assert_eq!(
            VirtioPciProbe::classify(&block),
            Ok(VirtioDeviceKind::Block)
        );
    }

    #[test]
    fn rejects_non_virtio_before_transport_creation() {
        let non_virtio = PciFunction {
            vendor_id: 0x1234,
            ..network_function()
        };
        assert_eq!(
            VirtioPciProbe::classify(&non_virtio),
            Err(ProbeError::NotVirtio)
        );
    }

    #[test]
    fn resolves_regions_from_capabilities_not_bar0_bar1() {
        let function = network_function();
        let (kind, mut transport) = prepare(function, &config_for(&function)).unwrap();
        assert_eq!(kind, VirtioDeviceKind::Network);
        assert_eq!(transport.caps.common_cfg.base, 0x4040);
        assert_eq!(transport.caps.common_cfg.size, 56);
        assert_eq!(transport.caps.notify_cfg.base, 0x5000);
        assert_eq!(transport.caps.notify_off_multiplier, 4);
        assert_eq!(transport.caps.device_cfg.unwrap().base, 0x6020);
        assert!(transport.caps.device_cfg.unwrap().prefetchable);
        assert_eq!(transport.caps.isr_cfg.unwrap().base, 0x6100);
        transport.negotiate(VirtioFeatures::VERSION_1).unwrap();
        transport.configure_queue_count(2).unwrap();
        transport.ready().unwrap();
    }

    #[test]
    fn resolves_64bit_bar_with_upper_half() {
        let mut function = network_function();
        // BAR2 = 64-bit memory BAR at 0x1_0000_4000, BAR3 = upper.
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let (_, transport) = prepare(function, &config_for(&function)).unwrap();
        assert_eq!(transport.caps.common_cfg.base, 0x1_0000_4040);
        assert_eq!(transport.caps.notify_cfg.base, 0x1_0000_5000);
    }

    #[test]
    fn rejects_missing_capabilities() {
        let function = network_function();
        // No capability list at all.
        let mut config = config_for(&function);
        config[0x34] = 0;
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
        // Common only: notify missing.
        let mut config = config_for(&function);
        config[0x40 + 1] = 0;
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
        // Short snapshot.
        assert_eq!(
            prepare(function, &config_for(&function)[..128]),
            Err(ProbeError::UnsupportedTransport)
        );
    }

    #[test]
    fn rejects_invalid_bar_index_and_offset() {
        let function = network_function();
        // Capability names BAR6, which does not exist.
        let mut config = config_for(&function);
        config[0x40 + 4] = 6;
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
        // Direct resolution also fails closed on a bad index.
        assert_eq!(
            VirtioPciProbe::resolve_region(
                &function,
                VirtioCapRegion {
                    bar: 6,
                    offset: 0,
                    length: 56
                },
                &BAR_SIZES
            ),
            Err(ProbeError::InvalidBar)
        );
        // Notify offset past the end of BAR2 (size 0x2000).
        let mut config = config_for(&function);
        config[0x50 + 8..0x50 + 12].copy_from_slice(&0x2000u32.to_le_bytes());
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // Region length extending past its BAR (ISR in BAR4).
        let mut config = config_for(&function);
        config[0x74 + 12..0x74 + 16].copy_from_slice(&0xf01u32.to_le_bytes());
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // Unaligned common offset (parser alignment rule).
        let mut config = config_for(&function);
        config[0x40 + 8..0x40 + 12].copy_from_slice(&0x42u32.to_le_bytes());
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
    }

    #[test]
    fn rejects_io_reserved_unassigned_and_upper_half_bars() {
        // I/O BAR named by the common capability.
        let mut function = network_function();
        function.bars[2] = 0x4001;
        assert_eq!(
            prepare(function, &config_for(&function)),
            Err(ProbeError::InvalidBar)
        );
        // Reserved BAR type.
        let mut function = network_function();
        function.bars[2] = 0x4002;
        assert_eq!(
            prepare(function, &config_for(&function)),
            Err(ProbeError::InvalidBar)
        );
        // Unassigned BAR (base 0) and unsized BAR.
        let mut function = network_function();
        function.bars[2] = 0;
        assert_eq!(
            prepare(function, &config_for(&function)),
            Err(ProbeError::InvalidBar)
        );
        let function = network_function();
        assert_eq!(
            VirtioPciProbe::prepare(
                function,
                &config_for(&function),
                [0; 6],
                VirtioFeatures::VERSION_1,
                4,
            ),
            Err(ProbeError::InvalidBar)
        );
        // Notify pointing into BAR3, the upper half of 64-bit BAR2.
        let mut function = network_function();
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let mut config = config_for(&function);
        config[0x50 + 4] = 3;
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // 64-bit BAR in BAR5 has no upper half.
        let mut function = network_function();
        function.bars[2] = 0;
        function.bars[5] = 0x6004;
        let mut config = config_for(&function);
        config[0x40 + 4] = 5;
        config[0x50 + 4] = 5;
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
    }

    #[test]
    fn rejects_snapshot_function_mismatch() {
        let function = network_function();
        // Snapshot BARs differ from enumeration (stale snapshot).
        let mut config = config_for(&function);
        config[0x18..0x1c].copy_from_slice(&0x9000u32.to_le_bytes());
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
        // Snapshot is for a different device.
        let mut config = config_for(&function);
        config[0x02..0x04].copy_from_slice(&0x1042u16.to_le_bytes());
        assert_eq!(
            prepare(function, &config),
            Err(ProbeError::UnsupportedTransport)
        );
    }

    /// Fake config space with real BAR sizing semantics: writing
    /// all-ones to a BAR reads back its mask; any other write is
    /// stored verbatim so a missing restore is observable.
    struct FakeConfigSpace {
        config: [u8; 256],
        masks: [u32; 6],
        fail_write_offset: Option<u8>,
        write_count: usize,
        bar_write_with_decode_enabled: bool,
    }

    impl FakeConfigSpace {
        fn new(function: &PciFunction) -> Self {
            let mut config = config_for(function);
            // Command: memory decode + bus mastering enabled.
            config[0x04..0x06].copy_from_slice(&0x0006u16.to_le_bytes());
            Self {
                config,
                // BAR2: 0x2000 bytes, BAR4: 0x1000 prefetchable.
                masks: [0, 0, 0xffff_e000, 0, 0xffff_f008, 0],
                fail_write_offset: None,
                write_count: 0,
                bar_write_with_decode_enabled: false,
            }
        }

        fn dword(&self, offset: u8) -> u32 {
            let at = offset as usize;
            u32::from_le_bytes([
                self.config[at],
                self.config[at + 1],
                self.config[at + 2],
                self.config[at + 3],
            ])
        }
    }

    impl ConfigSpace for FakeConfigSpace {
        fn read32(
            &mut self,
            _bus: u8,
            _device: u8,
            _function: u8,
            offset: u8,
        ) -> Result<u32, super::super::pci::PciError> {
            Ok(self.dword(offset))
        }

        fn write32(
            &mut self,
            _bus: u8,
            _device: u8,
            _function: u8,
            offset: u8,
            value: u32,
        ) -> Result<(), super::super::pci::PciError> {
            if self.fail_write_offset == Some(offset) {
                return Err(super::super::pci::PciError::ConfigWriteFailed);
            }
            self.write_count += 1;
            let stored = if (0x10..0x28).contains(&offset) {
                if self.dword(0x04) & 0x3 != 0 {
                    self.bar_write_with_decode_enabled = true;
                }
                if value == u32::MAX {
                    self.masks[(offset - 0x10) as usize / 4]
                } else {
                    value
                }
            } else if offset == 0x04 {
                // Only the command half is writable here.
                (self.dword(0x04) & 0xffff_0000) | (value & 0xffff)
            } else {
                value
            };
            let at = offset as usize;
            self.config[at..at + 4].copy_from_slice(&stored.to_le_bytes());
            Ok(())
        }
    }

    #[test]
    fn collect_inputs_sizes_bars_and_restores_config() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        let inputs = VirtioPciProbe::collect_inputs(&mut space, &function).unwrap();
        assert_eq!(inputs.bar_sizes, BAR_SIZES);
        assert_eq!(inputs.config[0x34], 0x40);
        // BARs and command restored, decode was off while probing.
        assert_eq!(space.dword(0x18), 0x4000);
        assert_eq!(space.dword(0x20), 0x6008);
        assert_eq!(space.dword(0x04) as u16, 0x0006);
        assert!(!space.bar_write_with_decode_enabled);
    }

    #[test]
    fn prepare_from_config_space_resolves_capability_windows() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        let (kind, transport) = VirtioPciProbe::prepare_from_config_space(
            &mut space,
            function,
            VirtioFeatures::VERSION_1,
            4,
        )
        .unwrap();
        assert_eq!(kind, VirtioDeviceKind::Network);
        assert_eq!(transport.caps.common_cfg.base, 0x4040);
        assert_eq!(transport.caps.notify_cfg.base, 0x5000);
        assert_eq!(transport.caps.device_cfg.unwrap().base, 0x6020);
        assert_eq!(transport.caps.isr_cfg.unwrap().base, 0x6100);
    }

    #[test]
    fn collect_inputs_sizes_64bit_bar_with_upper_half() {
        let mut function = network_function();
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let mut space = FakeConfigSpace::new(&function);
        space.masks[2] = 0xffff_e004;
        space.masks[3] = u32::MAX;
        let inputs = VirtioPciProbe::collect_inputs(&mut space, &function).unwrap();
        assert_eq!(inputs.bar_sizes[2], 0x2000);
        assert_eq!(inputs.bar_sizes[3], 0);
        assert_eq!(space.dword(0x18), 0x4004);
        assert_eq!(space.dword(0x1c), 0x1);
    }

    #[test]
    fn collect_inputs_rejects_noncontiguous_mask_and_restores() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        // Hole in the mask: not a power-of-two window.
        space.masks[2] = 0xff00_e000;
        assert_eq!(
            VirtioPciProbe::collect_inputs(&mut space, &function),
            Err(ProbeError::InvalidBar)
        );
        assert_eq!(space.dword(0x18), 0x4000);
        assert_eq!(space.dword(0x04) as u16, 0x0006);
    }

    #[test]
    fn collect_inputs_rejects_overlapping_bar_windows() {
        let mut function = network_function();
        // BAR4 window [0x5000, 0x6000) overlaps BAR2 [0x4000, 0x6000).
        function.bars[4] = 0x5008;
        let mut space = FakeConfigSpace::new(&function);
        assert_eq!(
            VirtioPciProbe::collect_inputs(&mut space, &function),
            Err(ProbeError::InvalidBar)
        );
        assert_eq!(space.dword(0x20), 0x5008);
        assert_eq!(space.dword(0x04) as u16, 0x0006);
    }

    #[test]
    fn collect_inputs_write_failure_restores_prior_bars_and_command() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        // BAR4 sizing write fails after BAR2 was already probed.
        space.fail_write_offset = Some(0x20);
        assert_eq!(
            VirtioPciProbe::collect_inputs(&mut space, &function),
            Err(ProbeError::ConfigAccessFailed)
        );
        assert_eq!(space.dword(0x18), 0x4000);
        assert_eq!(space.dword(0x20), 0x6008);
        assert_eq!(space.dword(0x04) as u16, 0x0006);
    }

    #[test]
    fn collect_inputs_snapshot_mismatch_touches_no_bars() {
        let function = network_function();
        let mut space = FakeConfigSpace::new(&function);
        space.config[0x02..0x04].copy_from_slice(&0x1042u16.to_le_bytes());
        assert_eq!(
            VirtioPciProbe::collect_inputs(&mut space, &function),
            Err(ProbeError::UnsupportedTransport)
        );
        assert_eq!(space.write_count, 0);
    }

    #[test]
    fn decode_bar_size_is_fail_closed() {
        assert_eq!(VirtioPciProbe::decode_bar_size(0, false), Ok(0));
        assert_eq!(
            VirtioPciProbe::decode_bar_size(0xffff_ffff_ffff_f000, false),
            Ok(0x1000)
        );
        assert_eq!(
            VirtioPciProbe::decode_bar_size(0xffff_ffff_ffff_ff00, true),
            Ok(0x100)
        );
        // Non-contiguous mask and sub-minimum memory window.
        assert_eq!(
            VirtioPciProbe::decode_bar_size(0xffff_ffff_ff00_e000, false),
            Err(ProbeError::InvalidBar)
        );
        assert_eq!(
            VirtioPciProbe::decode_bar_size(0xffff_ffff_ffff_fff8, false),
            Err(ProbeError::InvalidBar)
        );
    }

    #[test]
    fn prepare_rejects_overlapping_and_wrapping_bar_windows() {
        // BAR4 window [0x5000, 0x6000) overlaps BAR2 [0x4000,
        // 0x6000), while the resolved regions themselves stay
        // disjoint (device/ISR moved to BAR4+0x800/0x900). BAR
        // decode is ambiguous even when today's regions do not
        // collide; collect_inputs already rejects this, so the
        // pure prepare path must not admit it either.
        let mut function = network_function();
        function.bars[4] = 0x5008;
        let mut config = config_for(&function);
        config[0x64 + 8..0x64 + 12].copy_from_slice(&0x800u32.to_le_bytes());
        config[0x74 + 8..0x74 + 12].copy_from_slice(&0x900u32.to_le_bytes());
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // A 64-bit BAR2 whose window wraps the top of the address
        // space (base 0xffff_ffff_ffff_e000, size 0x2000): the
        // resolved common/notify windows near its start do not
        // themselves wrap, but the BAR window does.
        let mut function = network_function();
        function.bars[2] = 0xffff_e004;
        function.bars[3] = 0xffff_ffff;
        let config = config_for(&function);
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
    }

    #[test]
    fn prepare_rejects_bar_sizes_sizing_could_never_produce() {
        // Nonzero size in the upper slot of a 64-bit BAR: sizing
        // leaves it 0, and the window walk jumps over the slot, so
        // this must be checked at the 64-bit BAR itself.
        let mut function = network_function();
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let mut sizes = BAR_SIZES;
        sizes[3] = 0x1000;
        assert_eq!(
            VirtioPciProbe::prepare(
                function,
                &config_for(&function),
                sizes,
                VirtioFeatures::VERSION_1,
                4,
            ),
            Err(ProbeError::InvalidBar)
        );
        // Sub-minimum memory BAR (8 bytes; sizing enforces >= 16)
        // actually named by the device/ISR capabilities.
        let function = network_function();
        let mut config = config_for(&function);
        config[0x64 + 8..0x64 + 12].copy_from_slice(&0u32.to_le_bytes());
        config[0x64 + 12..0x64 + 16].copy_from_slice(&4u32.to_le_bytes());
        config[0x74 + 8..0x74 + 12].copy_from_slice(&4u32.to_le_bytes());
        let mut sizes = BAR_SIZES;
        sizes[4] = 8;
        assert_eq!(
            VirtioPciProbe::prepare(function, &config, sizes, VirtioFeatures::VERSION_1, 4),
            Err(ProbeError::InvalidBar)
        );
        // Direct resolution must not admit it either.
        assert_eq!(
            VirtioPciProbe::resolve_region(
                &function,
                VirtioCapRegion {
                    bar: 4,
                    offset: 4,
                    length: 1
                },
                &sizes
            ),
            Err(ProbeError::InvalidBar)
        );
        // Reserved BAR type carrying a size (sizing leaves it 0),
        // a non-power-of-two size on an unassigned BAR, and a
        // sub-minimum I/O BAR (2 bytes; sizing enforces >= 4) are
        // likewise impossible sizing outputs.
        for (bar0, size) in [(0x1002, 0x1000), (0, 3), (0x1001, 2)] {
            let mut function = network_function();
            function.bar0 = bar0;
            function.bars[0] = bar0;
            let mut sizes = BAR_SIZES;
            sizes[0] = size;
            assert_eq!(
                VirtioPciProbe::prepare(
                    function,
                    &config_for(&function),
                    sizes,
                    VirtioFeatures::VERSION_1,
                    4,
                ),
                Err(ProbeError::InvalidBar),
                "bar0={bar0:#x} size={size:#x}"
            );
        }
    }

    /// Append an MSI-X capability (4 vectors: 64-byte table,
    /// 8-byte PBA) after the ISR capability in the fixture.
    /// `table`/`pba` are raw offset|BIR dwords.
    fn with_msix(config: &mut [u8; 256], table: u32, pba: u32) {
        config[0x74 + 1] = 0x84;
        config[0x84] = 0x11; // PCI_CAP_ID_MSIX
        config[0x85] = 0;
        config[0x86..0x88].copy_from_slice(&3u16.to_le_bytes());
        config[0x88..0x8c].copy_from_slice(&table.to_le_bytes());
        config[0x8c..0x90].copy_from_slice(&pba.to_le_bytes());
    }

    #[test]
    fn msix_windows_must_fit_a_real_memory_bar() {
        let function = network_function();
        // Valid, exact-fit boundaries: table ends exactly at the
        // end of BAR2 (0x1fc0 + 64 = 0x2000), PBA ends exactly at
        // the end of BAR4 (0xff8 + 8 = 0x1000, BIR 4).
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        assert!(prepare(function, &config).is_ok());
        // Table extending past its BAR, and PBA starting at the
        // very end of its BAR: the parser proves disjointness but
        // only the probe layer owns sized BAR lengths.
        for (table, pba) in [(0x1fc8 | 2, 0x1900 | 2), (0x1800 | 2, 0x2000 | 2)] {
            let mut config = config_for(&function);
            with_msix(&mut config, table, pba);
            assert_eq!(
                prepare(function, &config),
                Err(ProbeError::InvalidBar),
                "table {table:#x} pba {pba:#x}"
            );
        }
        // BIR naming an absent BAR (BAR1 unassigned, size 0).
        let mut config = config_for(&function);
        with_msix(&mut config, 1, 0x1900 | 2); // offset 0, BIR 1
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        // BIR naming an I/O BAR: MSI-X structures are MMIO only,
        // even when the I/O window is assigned and sized.
        let mut function = network_function();
        function.bar0 = 0x1001;
        function.bars[0] = 0x1001;
        let mut config = config_for(&function);
        with_msix(&mut config, 0x0, 0x1900 | 2);
        let mut sizes = BAR_SIZES;
        sizes[0] = 0x100;
        assert_eq!(
            VirtioPciProbe::prepare(function, &config, sizes, VirtioFeatures::VERSION_1, 4),
            Err(ProbeError::InvalidBar)
        );
        // BIR naming a reserved-type BAR, and the upper slot of a
        // 64-bit BAR, are likewise not memory BARs.
        let mut function = network_function();
        function.bar0 = 0x1002;
        function.bars[0] = 0x1002;
        let mut config = config_for(&function);
        with_msix(&mut config, 0x0, 0x1900 | 2);
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
        let mut function = network_function();
        function.bars[2] = 0x4004;
        function.bars[3] = 0x1;
        let mut config = config_for(&function);
        with_msix(&mut config, 3, 0x1900 | 2); // offset 0, BIR 3
        assert_eq!(prepare(function, &config), Err(ProbeError::InvalidBar));
    }

    #[test]
    fn rejects_unbounded_queue_configuration() {
        let function = network_function();
        let result = VirtioPciProbe::prepare(
            function,
            &config_for(&function),
            BAR_SIZES,
            VirtioFeatures::VERSION_1,
            0,
        );
        assert_eq!(result, Err(ProbeError::CapacityExceeded));
    }

    #[test]
    fn mmio_plans_cover_resolved_windows_sequentially() {
        use crate::memory::kernel_map::{KERNEL_MMIO_BASE, KERNEL_MMIO_SIZE};
        use crate::memory::kernel_page_table_build::{
            KERNEL_PAGE_SIZE, KernelMapping, validate_kernel_mapping,
        };
        use crate::memory::paging::PageFlags;

        let function = network_function();
        let (_, transport) = prepare(function, &config_for(&function)).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();

        // Common: BAR2+0x40, 56 bytes -> page 0x4000, offset preserved.
        assert_eq!(plans.common.virtual_start, KERNEL_MMIO_BASE);
        assert_eq!(plans.common.physical_start, 0x4000);
        assert_eq!(plans.common.window_offset, 0x40);
        assert_eq!(plans.common.window_length, 56);
        // Notify: BAR2+0x1000 on the next virtual page.
        assert_eq!(
            plans.notify.virtual_start,
            KERNEL_MMIO_BASE + KERNEL_PAGE_SIZE
        );
        assert_eq!(plans.notify.physical_start, 0x5000);
        // Device and ISR share BAR4's page 0x6000 at disjoint virtual
        // addresses with identical device flags (no cacheability alias).
        let device = plans.device.unwrap();
        let isr = plans.isr.unwrap();
        assert_eq!(device.physical_start, 0x6000);
        assert_eq!(isr.physical_start, 0x6000);
        assert_eq!(device.window_offset, 0x20);
        assert_eq!(isr.window_offset, 0x100);
        assert_eq!(plans.next_virtual_base(), isr.virtual_end());
        assert!(plans.next_virtual_base() <= KERNEL_MMIO_BASE + KERNEL_MMIO_SIZE);

        // Every planned mapping passes builder validation and carries
        // the uncacheable, non-executable device policy.
        let mut mappings = [KernelMapping {
            virtual_start: 0,
            physical_start: 0,
            page_count: 0,
            flags: PageFlags::empty(),
        }; 6];
        assert_eq!(plans.kernel_mappings(&mut mappings), 4);
        for mapping in &mappings[..4] {
            assert_eq!(validate_kernel_mapping(&mapping), Ok(()));
            assert!(mapping.flags.contains(PageFlags::CACHE_DISABLE));
            assert!(mapping.flags.contains(PageFlags::NO_EXECUTE));
            assert!(!mapping.flags.contains(PageFlags::USER));
            assert!(!mapping.flags.contains(PageFlags::GLOBAL));
        }
        // Notify window addressing is bounds-checked against the
        // advertised region length, not the mapped page.
        assert_eq!(
            plans.notify.window_address(0),
            Some(plans.notify.virtual_start)
        );
        assert_eq!(plans.notify.window_address(0x100), None);
    }

    #[test]
    fn mmio_plans_include_msix_table_and_pba() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        use crate::memory::kernel_page_table_build::{
            KERNEL_PAGE_SIZE, KernelMapping, validate_kernel_mapping,
        };
        use crate::memory::paging::PageFlags;

        // Same valid MSI-X fixture as msix_windows_must_fit_a_real_
        // memory_bar: table at BAR2+0x1fc0 (64 bytes), PBA at
        // BAR4+0xff8 (8 bytes). BAR2 base is 0x4000, BAR4 base 0x6000
        // in this fixture.
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        let (_, transport) = prepare(function, &config).unwrap();
        assert_eq!(transport.caps.msix_table.unwrap().base, 0x4000 + 0x1fc0);
        assert_eq!(transport.caps.msix_table.unwrap().size, 64);
        assert_eq!(transport.caps.msix_pba.unwrap().base, 0x6000 + 0xff8);
        assert_eq!(transport.caps.msix_pba.unwrap().size, 8);

        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();
        let table = plans.msix_table.expect("MSI-X table plan");
        let pba = plans.msix_pba.expect("MSI-X PBA plan");
        // Allocated after common/notify/device/ISR, sequentially,
        // page-rounded with window offsets preserved.
        assert_eq!(table.virtual_start, plans.isr.unwrap().virtual_end());
        assert_eq!(table.physical_start, 0x5000);
        assert_eq!(table.window_offset, 0xfc0);
        assert_eq!(table.window_length, 64);
        assert_eq!(pba.virtual_start, table.virtual_end());
        assert_eq!(pba.physical_start, 0x6000);
        assert_eq!(pba.window_offset, 0xff8);
        assert_eq!(pba.window_length, 8);
        assert_eq!(plans.next_virtual_base(), pba.virtual_end());
        assert_eq!(
            plans.next_virtual_base(),
            KERNEL_MMIO_BASE + 6 * KERNEL_PAGE_SIZE
        );

        let mut mappings = [KernelMapping {
            virtual_start: 0,
            physical_start: 0,
            page_count: 0,
            flags: PageFlags::empty(),
        }; 6];
        assert_eq!(plans.kernel_mappings(&mut mappings), 6);
        for mapping in mappings {
            assert_eq!(validate_kernel_mapping(&mapping), Ok(()));
            assert!(mapping.flags.contains(PageFlags::CACHE_DISABLE));
            assert!(mapping.flags.contains(PageFlags::NO_EXECUTE));
            assert!(!mapping.flags.contains(PageFlags::USER));
        }
        // Without an MSI-X capability both plans stay absent.
        let (_, plain) = prepare(function, &config_for(&function)).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&plain.caps, KERNEL_MMIO_BASE).unwrap();
        assert_eq!(plans.msix_table, None);
        assert_eq!(plans.msix_pba, None);
    }

    #[test]
    fn msix_vector_plan_masks_first_and_validates_bounds() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4); // 4-entry table
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();

        let plan = MsixVectorPlan::new(&plans, 3, 0x40, 2).unwrap();
        let table = plans.msix_table.unwrap();
        assert_eq!(plan.entry_virtual, table.window_address(48).unwrap());
        assert_eq!(plan.message_address(), 0xFEE0_2000);
        assert_eq!(plan.message_data(), 0x40);
        // Mask first, entry left masked; unmask is separate.
        assert_eq!(plan.masked_writes()[0], (12, 1));
        assert_eq!(plan.masked_writes()[3], (8, 0x40));
        assert_eq!(plan.unmask_write(), (12, 0));

        // Entry past the 4-entry table, exception/spurious vectors,
        // and non-xAPIC destinations fail closed.
        assert_eq!(
            MsixVectorPlan::new(&plans, 4, 0x40, 2),
            Err(ProbeError::CapacityExceeded)
        );
        for vector in [0u8, 31, 255] {
            assert_eq!(
                MsixVectorPlan::new(&plans, 0, vector, 2),
                Err(ProbeError::UnsupportedTransport)
            );
        }
        assert_eq!(
            MsixVectorPlan::new(&plans, 0, 0x40, 256),
            Err(ProbeError::UnsupportedTransport)
        );

        // No MSI-X capability: no vector plan.
        let (_, plain) = prepare(function, &config_for(&function)).unwrap();
        let plain_plans =
            VirtioPciProbe::mmio_mapping_plans(&plain.caps, KERNEL_MMIO_BASE).unwrap();
        assert_eq!(
            MsixVectorPlan::new(&plain_plans, 0, 0x40, 2),
            Err(ProbeError::UnsupportedTransport)
        );
    }

    #[test]
    fn mmio_plans_fail_closed_outside_region_and_for_io_windows() {
        use crate::memory::kernel_map::{KERNEL_HEAP_BASE, KERNEL_MMIO_BASE, KERNEL_MMIO_SIZE};
        use crate::memory::kernel_page_table_build::KERNEL_PAGE_SIZE;

        let function = network_function();
        let (_, transport) = prepare(function, &config_for(&function)).unwrap();
        // Virtual base in the heap region: device windows get exactly
        // one home, the MMIO region.
        assert_eq!(
            VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_HEAP_BASE),
            Err(ProbeError::MmioPlanRejected)
        );
        // Base so near the region end that later windows spill past it.
        let near_end = KERNEL_MMIO_BASE + KERNEL_MMIO_SIZE - KERNEL_PAGE_SIZE;
        assert_eq!(
            VirtioPciProbe::mmio_mapping_plans(&transport.caps, near_end),
            Err(ProbeError::MmioPlanRejected)
        );
        // An I/O-space window is not MMIO and must not be planned as one.
        let mut caps = transport.caps;
        caps.notify_cfg.is_io = true;
        assert_eq!(
            VirtioPciProbe::mmio_mapping_plans(&caps, KERNEL_MMIO_BASE),
            Err(ProbeError::MmioPlanRejected)
        );
    }

    #[test]
    fn msix_masked_write_executor_orders_bounds_and_stops_on_error() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        #[derive(Default)]
        struct Recording {
            writes: [(u64, u32); 4],
            count: usize,
            fail_at: Option<usize>,
        }
        impl MmioWrite32 for Recording {
            fn write32(&mut self, a: u64, v: u32) -> Result<(), ProbeError> {
                if self.fail_at == Some(self.count) {
                    return Err(ProbeError::ConfigAccessFailed);
                }
                self.writes[self.count] = (a, v);
                self.count += 1;
                Ok(())
            }
        }
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();

        // Mask first, address/data after, never unmasked.
        let mut rec = Recording::default();
        plan.execute_masked_writes(&plans, &mut rec).unwrap();
        assert_eq!(rec.count, 4);
        assert_eq!(rec.writes[0], (plan.entry_virtual + 12, 1));
        assert_eq!(rec.writes[1], (plan.entry_virtual, 0xFEE0_3000));
        assert_eq!(rec.writes[3], (plan.entry_virtual + 8, 0x41));
        assert!(
            rec.writes
                .iter()
                .all(|&(_, v)| v != 0 || rec.writes[2].1 == 0)
        );
        assert_ne!(rec.writes[0].1, 0); // mask bit set, not unmask

        // Writer failure on the data write stops the sequence; the
        // entry was masked first, so it cannot fire half-programmed.
        let mut failing = Recording {
            fail_at: Some(3),
            ..Default::default()
        };
        assert_eq!(
            plan.execute_masked_writes(&plans, &mut failing),
            Err(ProbeError::ConfigAccessFailed)
        );
        assert_eq!(failing.count, 3);

        // Hand-tampered entry address fails closed, nothing written.
        let tampered = MsixVectorPlan {
            entry_virtual: plan.entry_virtual + 16,
            ..plan
        };
        let mut rec2 = Recording::default();
        assert_eq!(
            tampered.execute_masked_writes(&plans, &mut rec2),
            Err(ProbeError::MmioPlanRejected)
        );
        assert_eq!(rec2.count, 0);

        // Plans without MSI-X reject before any write.
        let (_, plain) = prepare(function, &config_for(&function)).unwrap();
        let plain_plans =
            VirtioPciProbe::mmio_mapping_plans(&plain.caps, KERNEL_MMIO_BASE).unwrap();
        let mut rec3 = Recording::default();
        assert_eq!(
            plan.execute_masked_writes(&plain_plans, &mut rec3),
            Err(ProbeError::UnsupportedTransport)
        );
        assert_eq!(rec3.count, 0);
    }

    #[test]
    fn msix_window_sink_validates_bounds_alignment_and_never_unmasks() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        // Fake in-memory backend standing in for the volatile one:
        // a 4-entry (64-byte) table as 16 dwords. No real MMIO.
        #[derive(Default)]
        struct FakeTable {
            dwords: [u32; 16],
            writes: usize,
        }
        impl MsixWriteBackend for FakeTable {
            fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = value;
                self.writes += 1;
                Ok(())
            }
        }
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();
        let table = plans.msix_table.unwrap();
        let mut sink = MsixWindowSink::new(table, FakeTable::default()).unwrap();
        assert_eq!(sink.window_base(), table.window_address(0).unwrap());
        assert_eq!(sink.window_length(), 64);
        let base = sink.window_base();

        // The masked executor drives the sink end to end: entry 1
        // ends masked with address/data programmed, rest untouched.
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        plan.execute_masked_writes(&plans, &mut sink).unwrap();
        assert_eq!(sink.backend().writes, 4);
        assert_eq!(sink.backend().dwords[4], 0xFEE0_3000);
        assert_eq!(sink.backend().dwords[5], 0);
        assert_eq!(sink.backend().dwords[6], 0x41);
        assert_eq!(sink.backend().dwords[7], 1); // masked, never unmasked
        assert!(sink.backend().dwords[..4].iter().all(|&d| d == 0));

        // Out-of-window, wrapping and misaligned writes fail closed
        // before the backend sees them.
        for address in [base - 4, base + 64, base + 4096, base + 2, base + 62] {
            assert_eq!(
                sink.write32(address, 1),
                Err(ProbeError::MmioPlanRejected),
                "address {address:#x}"
            );
        }
        // Unmask (0) and reserved-bit vector-control writes are
        // rejected; the entry stays masked.
        for value in [0u32, 2, 3, u32::MAX] {
            assert_eq!(
                sink.write32(base + 16 + 12, value),
                Err(ProbeError::MmioPlanRejected)
            );
        }
        assert_eq!(sink.backend().writes, 4);
        assert_eq!(sink.backend().dwords[7], 1);
        // Re-masking is the one vector-control write allowed.
        sink.write32(base + 12, 1).unwrap();
        assert_eq!(sink.backend().dwords[3], 1);
    }

    #[test]
    fn msix_window_sink_rejects_tampered_table_windows() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        struct NullBackend;
        impl MsixWriteBackend for NullBackend {
            fn write_table_dword(&mut self, _offset: u64, _value: u32) -> Result<(), ProbeError> {
                Ok(())
            }
        }
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();
        let table = plans.msix_table.unwrap();
        assert!(MsixWindowSink::new(table, NullBackend).is_ok());

        // Not whole entries, empty, overflowing the mapped extent,
        // misaligned, or an inflated page count: public fields are
        // not trusted. (A shifted-but-otherwise-valid plan is a
        // valid window for some table; binding the sink to *this*
        // function's table is the activation proof's job, since it
        // is built from `plans.msix_table`.)
        for tampered in [
            MmioMappingPlan {
                window_length: 24,
                ..table
            },
            MmioMappingPlan {
                window_length: 0,
                ..table
            },
            MmioMappingPlan {
                window_length: 128,
                ..table
            },
            MmioMappingPlan {
                virtual_start: table.virtual_start + 8,
                ..table
            },
            MmioMappingPlan {
                page_count: table.page_count + 1,
                ..table
            },
            MmioMappingPlan {
                window_offset: table.window_offset + 4,
                ..table
            },
        ] {
            assert_eq!(
                MsixWindowSink::new(tampered, NullBackend).map(|_| ()),
                Err(ProbeError::MmioPlanRejected)
            );
        }

        // No MSI-X capability: no activation proof can be formed.
        // (The unsafe constructor only validates here and returns
        // Err; no sink is built and no MMIO is touched.)
        let (_, plain) = prepare(function, &config_for(&function)).unwrap();
        let plain_plans =
            VirtioPciProbe::mmio_mapping_plans(&plain.caps, KERNEL_MMIO_BASE).unwrap();
        // SAFETY: returns Err before any proof exists; nothing is
        // dereferenced and no mapping is claimed live.
        let proof =
            unsafe { MsixTableActivationProof::assume_installed_and_activated(&plain_plans) };
        assert_eq!(proof.map(|_| ()), Err(ProbeError::UnsupportedTransport));
    }

    #[test]
    fn msix_unmask_requires_idt_proof_and_mask_still_works() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        // Fake 4-entry table backend that opted into unmasking;
        // records the unmask offset. No real MMIO, no real IDT load.
        #[derive(Default)]
        struct FakeTable {
            dwords: [u32; 16],
            writes: usize,
            unmask_offset: Option<u64>,
        }
        impl MsixWriteBackend for FakeTable {
            fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = value;
                self.writes += 1;
                Ok(())
            }
            fn write_table_unmask(
                &mut self,
                offset: u64,
                _token: MsixUnmaskToken,
            ) -> Result<(), ProbeError> {
                if offset % 16 != 12 {
                    return Err(ProbeError::MmioPlanRejected);
                }
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = 0;
                self.writes += 1;
                self.unmask_offset = Some(offset);
                Ok(())
            }
        }
        // Backend that never opted into unmasking: default-deny.
        #[derive(Default)]
        struct MaskOnlyBackend {
            writes: usize,
        }
        impl MsixWriteBackend for MaskOnlyBackend {
            fn write_table_dword(&mut self, _offset: u64, _value: u32) -> Result<(), ProbeError> {
                self.writes += 1;
                Ok(())
            }
        }

        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();
        let table = plans.msix_table.unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        let mut sink = MsixWindowSink::new(table, FakeTable::default()).unwrap();
        let base = sink.window_base();
        plan.execute_masked_writes(&plans, &mut sink).unwrap();
        assert_eq!(sink.backend().dwords[7], 1); // entry 1 masked
        assert_eq!(sink.backend().writes, 4);

        // Without proof there is no unmask path: the generic sink
        // write of vector control = 0 is refused, nothing written.
        assert_eq!(
            sink.write32(base + 16 + 12, 0),
            Err(ProbeError::MmioPlanRejected)
        );
        assert_eq!(sink.backend().writes, 4);
        assert_eq!(sink.backend().dwords[7], 1);

        // No handler installed: no proof can be minted, even via
        // the unsafe constructor. Exception/spurious vectors are
        // refused even with a handler present.
        // SAFETY: test IDT is never loaded and no unmask plan is
        // built from these failing calls; presence/range checks
        // are what is exercised.
        let mut idt = Idt::new();
        let missing = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) };
        assert_eq!(missing.map(|_| ()), Err(ProbeError::UnsupportedTransport));
        assert!(idt.set_handler(31, 0xffff_8000_0000_1000, 0x08));
        assert!(idt.set_handler(255, 0xffff_8000_0000_1000, 0x08));
        for vector in [31u8, 255] {
            // SAFETY: as above; the range check must reject these.
            let refused = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) };
            assert_eq!(refused.map(|_| ()), Err(ProbeError::UnsupportedTransport));
        }

        // Proof for a different vector does not bind to this plan.
        assert!(idt.set_handler(0x42, 0xffff_8000_0000_1000, 0x08));
        // SAFETY: as above; this proof is consumed by the failing
        // plan construction and never reaches a sink.
        let wrong = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x42) }.unwrap();
        assert_eq!(wrong.vector(), 0x42);
        assert_eq!(
            MsixUnmaskPlan::new(&plan, &plans, wrong).map(|_| ()),
            Err(ProbeError::MmioPlanRejected)
        );
        assert_eq!(sink.backend().writes, 4);
        assert_eq!(sink.backend().dwords[7], 1);

        // Tampered entry address fails closed even with the right
        // proof.
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        let tampered = MsixVectorPlan {
            entry_virtual: plan.entry_virtual + 16,
            ..plan
        };
        // SAFETY: as above; consumed by the failing construction.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        assert_eq!(
            MsixUnmaskPlan::new(&tampered, &plans, proof).map(|_| ()),
            Err(ProbeError::MmioPlanRejected)
        );
        assert_eq!(sink.backend().writes, 4);

        // A backend that did not opt in refuses the gated unmask;
        // masked programming through it still works.
        let mut mask_only = MsixWindowSink::new(table, MaskOnlyBackend::default()).unwrap();
        plan.execute_masked_writes(&plans, &mut mask_only).unwrap();
        // SAFETY: as above; the default-deny backend must reject.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let unmask = MsixUnmaskPlan::new(&plan, &plans, proof).unwrap();
        assert_eq!(
            unmask.execute(&mut mask_only),
            Err(ProbeError::MmioPlanRejected)
        );
        assert_eq!(mask_only.backend().writes, 4); // masked writes only

        // A sink for a different table window rejects the plan.
        let other_plans =
            VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE + 0x10_0000)
                .unwrap();
        let mut other_sink =
            MsixWindowSink::new(other_plans.msix_table.unwrap(), FakeTable::default()).unwrap();
        // SAFETY: as above; the foreign sink must reject it.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let unmask = MsixUnmaskPlan::new(&plan, &plans, proof).unwrap();
        assert_eq!(
            unmask.execute(&mut other_sink),
            Err(ProbeError::MmioPlanRejected)
        );
        assert_eq!(other_sink.backend().writes, 0);

        // Correct proof + plan + sink: exactly one unmask write,
        // at entry 1's vector-control dword.
        // SAFETY: as above; the fake backend stands in for MMIO
        // and no interrupt can be delivered by this test.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let unmask = MsixUnmaskPlan::new(&plan, &plans, proof).unwrap();
        assert_eq!(unmask.entry_index(), 1);
        assert_eq!(unmask.vector(), 0x41);
        assert_eq!(unmask.entry_virtual(), plan.entry_virtual);
        unmask.execute(&mut sink).unwrap();
        assert_eq!(sink.backend().writes, 5);
        assert_eq!(sink.backend().unmask_offset, Some(16 + 12));
        assert_eq!(sink.backend().dwords[7], 0); // unmasked
        assert_eq!(sink.backend().dwords[6], 0x41); // data untouched

        // Masking again through the ordinary path still works.
        sink.write32(base + 16 + 12, 1).unwrap();
        assert_eq!(sink.backend().dwords[7], 1);
    }

    #[test]
    fn msix_config_enable_plan_keeps_function_mask_and_cross_checks_table() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4); // cap at 0x84, 4 vectors
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();

        // Snapshot as firmware left it: disabled, function unmasked.
        // The plan enables with the function mask set and preserves
        // the advertised table-size bits; it offers no mask clear.
        let plan = MsixConfigEnablePlan::new(&config, 0x84, &plans).unwrap();
        assert_eq!(plan.capability_offset(), 0x84);
        assert_eq!(plan.message_control_offset(), 0x86);
        assert_eq!(plan.vector_count(), 4);
        assert!(!plan.initial_enabled());
        assert!(!plan.initial_function_masked());
        assert_eq!(plan.masked_enable_write(), (0x86, 0xc003));

        // Already enabled+masked and enabled-but-unmasked snapshots
        // plan the same write (the latter re-masks: safe direction),
        // with the initial bits reported faithfully.
        for (control, enabled, masked) in [(0xc003u16, true, true), (0x8003, true, false)] {
            let mut config = config;
            config[0x86..0x88].copy_from_slice(&control.to_le_bytes());
            let plan = MsixConfigEnablePlan::new(&config, 0x84, &plans).unwrap();
            assert_eq!(plan.initial_enabled(), enabled);
            assert_eq!(plan.initial_function_masked(), masked);
            assert_eq!(plan.masked_enable_write(), (0x86, 0xc003));
        }

        // No MSI-X plans: nothing to enable against.
        let (_, plain) = prepare(function, &config_for(&function)).unwrap();
        let plain_plans =
            VirtioPciProbe::mmio_mapping_plans(&plain.caps, KERNEL_MMIO_BASE).unwrap();
        assert_eq!(
            MsixConfigEnablePlan::new(&config, 0x84, &plain_plans),
            Err(ProbeError::UnsupportedTransport)
        );
    }

    #[test]
    fn msix_config_enable_plan_rejects_malformed_capability_and_mismatch() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4); // cap at 0x84, 4 vectors
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();

        // Misaligned, in-header, and past-the-snapshot offsets, a
        // truncated snapshot, and a non-MSI-X capability ID.
        for offset in [0x82u16, 0x3c, 0xf8] {
            assert_eq!(
                MsixConfigEnablePlan::new(&config, offset, &plans),
                Err(ProbeError::UnsupportedTransport),
                "offset {offset:#x}"
            );
        }
        assert_eq!(
            MsixConfigEnablePlan::new(&config[..128], 0x84, &plans),
            Err(ProbeError::UnsupportedTransport)
        );
        let mut wrong_id = config;
        wrong_id[0x84] = 0x05; // MSI, not MSI-X
        assert_eq!(
            MsixConfigEnablePlan::new(&wrong_id, 0x84, &plans),
            Err(ProbeError::UnsupportedTransport)
        );

        // Next pointer misaligned, into the header area, or back
        // inside this 12-byte structure.
        for next in [0x42u8, 0x38, 0x88] {
            let mut bad = config;
            bad[0x85] = next;
            assert_eq!(
                MsixConfigEnablePlan::new(&bad, 0x84, &plans),
                Err(ProbeError::UnsupportedTransport),
                "next {next:#x}"
            );
        }

        // Reserved Message Control bits 13:11, alone and combined.
        for control in [0x0803u16, 0x1003, 0x2003, 0x3803] {
            let mut bad = config;
            bad[0x86..0x88].copy_from_slice(&control.to_le_bytes());
            assert_eq!(
                MsixConfigEnablePlan::new(&bad, 0x84, &plans),
                Err(ProbeError::UnsupportedTransport),
                "control {control:#x}"
            );
        }

        // Table size disagreeing with the planned windows: 8
        // advertised vectors against the 4-entry table plan, and
        // a tampered PBA window length against 4 vectors.
        let mut bigger = config;
        bigger[0x86..0x88].copy_from_slice(&7u16.to_le_bytes());
        assert_eq!(
            MsixConfigEnablePlan::new(&bigger, 0x84, &plans),
            Err(ProbeError::MmioPlanRejected)
        );
        let mut tampered = plans;
        tampered.msix_pba.as_mut().unwrap().window_length = 16;
        assert_eq!(
            MsixConfigEnablePlan::new(&config, 0x84, &tampered),
            Err(ProbeError::MmioPlanRejected)
        );
    }

    /// Fake 16-bit config sink over just the MSI-X header/control
    /// dwords at 0x84/0x86, recording every access so tests can
    /// prove exactly what the executor read and wrote.
    #[derive(Default)]
    struct FakeMsixConfig {
        header: u16,
        control: u16,
        reads: [(u16, u16); 8],
        read_count: usize,
        writes: [(u16, u16); 4],
        write_count: usize,
        fail_read_at: Option<usize>,
        fail_write: bool,
        /// When set, a write lands as this value instead of the
        /// value written (device ignoring/corrupting the write).
        write_lands_as: Option<u16>,
    }

    impl FakeMsixConfig {
        fn new(control: u16) -> Self {
            Self {
                header: 0x0011, // cap ID 0x11, next pointer 0
                control,
                ..Self::default()
            }
        }
    }

    impl MsixConfigSink for FakeMsixConfig {
        fn read_config16(&mut self, offset: u16) -> Result<u16, ProbeError> {
            if self.fail_read_at == Some(self.read_count) {
                self.read_count += 1;
                return Err(ProbeError::ConfigAccessFailed);
            }
            let value = match offset {
                0x84 => self.header,
                0x86 => self.control,
                _ => return Err(ProbeError::ConfigAccessFailed),
            };
            self.reads[self.read_count] = (offset, value);
            self.read_count += 1;
            Ok(value)
        }

        fn write_config16(
            &mut self,
            offset: u16,
            value: u16,
            _token: MsixConfigWriteToken,
        ) -> Result<(), ProbeError> {
            if self.fail_write {
                return Err(ProbeError::ConfigAccessFailed);
            }
            self.writes[self.write_count] = (offset, value);
            self.write_count += 1;
            if offset == 0x86 {
                self.control = self.write_lands_as.unwrap_or(value);
            }
            Ok(())
        }
    }

    fn msix_config_plan() -> MsixConfigEnablePlan {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4); // cap at 0x84, 4 vectors
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();
        MsixConfigEnablePlan::new(&config, 0x84, &plans).unwrap()
    }

    #[test]
    fn msix_config_executor_writes_only_masked_enable_and_verifies_readback() {
        let plan = msix_config_plan();
        // Disabled+unmasked, enabled+unmasked (firmware left it
        // live: the write must re-mask), and already
        // masked-enabled (idempotent) all execute identically:
        // live header+control re-read, exactly one 16-bit write
        // of the planned value, read-back verified.
        for live in [0x0003u16, 0x8003, 0xc003, 0x4003] {
            let mut sink = FakeMsixConfig::new(live);
            let receipt = plan.execute_masked_enable(&mut sink).unwrap();
            assert_eq!(receipt.capability_offset(), 0x84);
            assert_eq!(receipt.vector_count(), 4);
            assert_eq!(receipt.live_message_control(), live);
            assert_eq!(receipt.readback_message_control(), 0xc003);
            assert!(receipt.enabled());
            assert!(receipt.function_masked());
            assert_eq!(sink.write_count, 1);
            assert_eq!(sink.writes[0], (0x86, 0xc003));
            assert_eq!(sink.control, 0xc003);
            assert_eq!(sink.read_count, 3);
            assert_eq!(sink.reads[0], (0x84, 0x0011));
            assert_eq!(sink.reads[1], (0x86, live));
            assert_eq!(sink.reads[2], (0x86, 0xc003));
        }
    }

    #[test]
    fn msix_config_executor_rejects_live_mismatch_before_any_write() {
        let plan = msix_config_plan();
        // Capability vanished/changed ID, bad next pointers,
        // reserved bits appeared, or the advertised table size
        // changed since the snapshot: nothing is written.
        for header in [0x0005u16, 0x4211, 0x3811, 0x8811] {
            let mut sink = FakeMsixConfig::new(0x0003);
            sink.header = header;
            assert!(matches!(
                plan.execute_masked_enable(&mut sink),
                Err(ProbeError::UnsupportedTransport)
            ));
            assert_eq!(sink.write_count, 0, "header {header:#x}");
        }
        for control in [0x0803u16, 0x3803, 0x0007, 0xc007, 0x0000] {
            let mut sink = FakeMsixConfig::new(control);
            assert!(matches!(
                plan.execute_masked_enable(&mut sink),
                Err(ProbeError::UnsupportedTransport)
            ));
            assert_eq!(sink.write_count, 0, "control {control:#x}");
            assert_eq!(sink.control, control);
        }
    }

    #[test]
    fn msix_config_executor_fails_closed_on_readback_mismatch_and_sink_errors() {
        let plan = msix_config_plan();
        // Write lands wrong: mask clear, enable clear, size or
        // reserved bits changed. Each is a verification failure,
        // never a receipt, and no second (mask-clearing or
        // corrective) write is attempted.
        for lands in [0x8003u16, 0x4003, 0xc007, 0xc803, 0x0003] {
            let mut sink = FakeMsixConfig::new(0x0003);
            sink.write_lands_as = Some(lands);
            assert!(matches!(
                plan.execute_masked_enable(&mut sink),
                Err(ProbeError::MsixConfigVerificationFailed)
            ));
            assert_eq!(sink.write_count, 1, "lands {lands:#x}");
            assert_eq!(sink.writes[0], (0x86, 0xc003));
        }
        // Sink errors propagate: header read, control re-read,
        // the write itself, and the read-back read. Pre-write
        // failures write nothing.
        for fail_at in [0usize, 1] {
            let mut sink = FakeMsixConfig::new(0x0003);
            sink.fail_read_at = Some(fail_at);
            assert!(matches!(
                plan.execute_masked_enable(&mut sink),
                Err(ProbeError::ConfigAccessFailed)
            ));
            assert_eq!(sink.write_count, 0);
        }
        let mut sink = FakeMsixConfig::new(0x0003);
        sink.fail_write = true;
        assert!(matches!(
            plan.execute_masked_enable(&mut sink),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(sink.control, 0x0003);
        let mut sink = FakeMsixConfig::new(0x0003);
        sink.fail_read_at = Some(2); // read-back read
        assert!(matches!(
            plan.execute_masked_enable(&mut sink),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(sink.write_count, 1);

        // Default-deny: a sink that does not opt into writing
        // can never be written through, even by the executor.
        struct ReadOnlyMsixConfig(FakeMsixConfig);
        impl MsixConfigSink for ReadOnlyMsixConfig {
            fn read_config16(&mut self, offset: u16) -> Result<u16, ProbeError> {
                self.0.read_config16(offset)
            }
        }
        let mut sink = ReadOnlyMsixConfig(FakeMsixConfig::new(0x0003));
        assert!(matches!(
            plan.execute_masked_enable(&mut sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(sink.0.control, 0x0003);
    }

    /// Probe fixture for the caller path: MSI-X function (cap at
    /// 0x84, 4 vectors), its snapshot, and its MMIO plans.
    fn msix_probe_fixture() -> (PciFunction, [u8; 256], VirtioMmioPlans) {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();
        (function, config, plans)
    }

    #[test]
    fn msix_probe_enable_path_binds_proof_and_executes_masked_enable() {
        let (function, config, plans) = msix_probe_fixture();
        // SAFETY: test fixture; the fake sink below performs no
        // hardware access, so the exclusivity assertion is
        // vacuous here.
        let proof =
            unsafe { PciFunctionOwnershipProof::assume_exclusive_ownership(&function) }.unwrap();
        assert!(proof.matches(&function));
        let path =
            MsixMaskedEnablePath::from_probe(proof, &function, &config, BAR_SIZES, &plans).unwrap();
        assert_eq!(path.function(), function);
        // Capability offset came from the validated parse, not
        // from the caller.
        assert_eq!(path.plan().capability_offset(), 0x84);
        assert_eq!(path.plan().vector_count(), 4);
        assert_eq!(path.plan().masked_enable_write(), (0x86, 0xc003));

        let mut sink = FakeMsixConfig::new(0x0003);
        let receipt = path.execute_masked_enable(&mut sink).unwrap();
        assert!(receipt.enabled());
        assert!(receipt.function_masked());
        assert_eq!(receipt.readback_message_control(), 0xc003);
        assert_eq!(sink.write_count, 1);
        assert_eq!(sink.writes[0], (0x86, 0xc003));
    }

    #[test]
    fn msix_probe_enable_path_rejects_mismatched_proof_snapshot_and_plans() {
        let (function, config, plans) = msix_probe_fixture();
        let proof_for = |f: &PciFunction| {
            // SAFETY: as above, no hardware access in tests.
            unsafe { PciFunctionOwnershipProof::assume_exclusive_ownership(f) }.unwrap()
        };

        // Proof minted for a different function (other slot, and
        // same slot but a different device ID) cannot be spent
        // on this one.
        let mut other = function;
        other.device = 6;
        assert!(matches!(
            MsixMaskedEnablePath::from_probe(
                proof_for(&other),
                &function,
                &config,
                BAR_SIZES,
                &plans
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        let mut swapped = function;
        swapped.device_id = 0x1042;
        assert!(matches!(
            MsixMaskedEnablePath::from_probe(
                proof_for(&swapped),
                &function,
                &config,
                BAR_SIZES,
                &plans
            ),
            Err(ProbeError::UnsupportedTransport)
        ));

        // Snapshot of a different device, and a snapshot whose
        // BARs no longer match enumeration.
        let mut wrong_device = config;
        wrong_device[0x02..0x04].copy_from_slice(&0x1042u16.to_le_bytes());
        assert!(matches!(
            MsixMaskedEnablePath::from_probe(
                proof_for(&function),
                &function,
                &wrong_device,
                BAR_SIZES,
                &plans
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        let mut wrong_bar = config;
        wrong_bar[0x18..0x1c].copy_from_slice(&0x9000u32.to_le_bytes());
        assert!(matches!(
            MsixMaskedEnablePath::from_probe(
                proof_for(&function),
                &function,
                &wrong_bar,
                BAR_SIZES,
                &plans
            ),
            Err(ProbeError::UnsupportedTransport)
        ));

        // No MSI-X capability in the snapshot: nothing to enable.
        let plain_config = config_for(&function);
        assert!(matches!(
            MsixMaskedEnablePath::from_probe(
                proof_for(&function),
                &function,
                &plain_config,
                BAR_SIZES,
                &plans
            ),
            Err(ProbeError::UnsupportedTransport)
        ));

        // Unsized BARs: the table/PBA windows cannot resolve
        // inside this function's BARs.
        assert!(matches!(
            MsixMaskedEnablePath::from_probe(
                proof_for(&function),
                &function,
                &config,
                [0; 6],
                &plans
            ),
            Err(ProbeError::InvalidBar)
        ));

        // Same-sized plans pointing at a different physical
        // window (another function's table) are rejected, as
        // are plans with no MSI-X windows at all.
        let mut foreign = plans;
        foreign.msix_table.as_mut().unwrap().physical_start += 0x1000;
        assert!(matches!(
            MsixMaskedEnablePath::from_probe(
                proof_for(&function),
                &function,
                &config,
                BAR_SIZES,
                &foreign
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        let mut no_msix = plans;
        no_msix.msix_table = None;
        no_msix.msix_pba = None;
        assert!(matches!(
            MsixMaskedEnablePath::from_probe(
                proof_for(&function),
                &function,
                &config,
                BAR_SIZES,
                &no_msix
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
    }

    #[test]
    fn ownership_proof_rejects_absent_and_unaddressable_functions() {
        let function = network_function();
        // SAFETY: minting is rejected before any proof exists
        // for each case below; nothing is accessed.
        for bad in [
            PciFunction {
                vendor_id: 0xffff,
                ..function
            },
            PciFunction {
                vendor_id: 0,
                ..function
            },
            PciFunction {
                device: 32,
                ..function
            },
            PciFunction {
                function: 8,
                ..function
            },
            PciFunction {
                header_type: 1,
                ..function
            },
        ] {
            assert!(matches!(
                unsafe { PciFunctionOwnershipProof::assume_exclusive_ownership(&bad) },
                Err(ProbeError::UnsupportedTransport)
            ));
        }
    }

    #[test]
    fn msix_probe_enable_path_cf8_fails_closed_without_hardware() {
        let (function, config, plans) = msix_probe_fixture();
        // SAFETY: test build — the CF8 backend performs no port
        // I/O under `cfg(test)`, so no hardware is touched.
        let proof =
            unsafe { PciFunctionOwnershipProof::assume_exclusive_ownership(&function) }.unwrap();
        let path =
            MsixMaskedEnablePath::from_probe(proof, &function, &config, BAR_SIZES, &plans).unwrap();
        // The wired CF8 path reaches the gated executor, whose
        // first live re-read fails closed in a test build: no
        // receipt, no fabricated enable.
        assert!(matches!(
            path.execute_masked_enable_cf8(),
            Err(ProbeError::ConfigAccessFailed)
        ));
    }

    /// Fake 4-entry MSI-X table backend that opted into
    /// unmasking; records writes. No real MMIO.
    #[derive(Default)]
    struct FakeMsixTable {
        dwords: [u32; 16],
        writes: usize,
        unmask_offset: Option<u64>,
    }

    impl MsixWriteBackend for FakeMsixTable {
        fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
            let index = usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
            *self
                .dwords
                .get_mut(index)
                .ok_or(ProbeError::MmioPlanRejected)? = value;
            self.writes += 1;
            Ok(())
        }

        fn read_table_dword(&mut self, offset: u64) -> Result<u32, ProbeError> {
            let index = usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
            self.dwords
                .get(index)
                .copied()
                .ok_or(ProbeError::MmioPlanRejected)
        }

        fn write_table_unmask(
            &mut self,
            offset: u64,
            _token: MsixUnmaskToken,
        ) -> Result<(), ProbeError> {
            if offset % 16 != 12 {
                return Err(ProbeError::MmioPlanRejected);
            }
            let index = usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
            *self
                .dwords
                .get_mut(index)
                .ok_or(ProbeError::MmioPlanRejected)? = 0;
            self.writes += 1;
            self.unmask_offset = Some(offset);
            Ok(())
        }
    }

    /// Fake table whose post-unmask re-mask never verifies:
    /// the mask write after the unmask is silently dropped
    /// and vector control keeps reading back unmasked (0),
    /// except the first vector-control read after the unmask
    /// returns `first_unmask_readback` (0 models a verified
    /// unmask whose later step fails; a reserved-bit value
    /// models the unmask read-back itself failing). No real
    /// MMIO.
    struct RemaskUnverifiedTable {
        dwords: [u32; 16],
        unmask_issued: bool,
        first_unmask_readback: u32,
        vc_reads_after_unmask: usize,
    }

    impl RemaskUnverifiedTable {
        fn new(first_unmask_readback: u32) -> Self {
            Self {
                dwords: [0; 16],
                unmask_issued: false,
                first_unmask_readback,
                vc_reads_after_unmask: 0,
            }
        }
    }

    impl MsixWriteBackend for RemaskUnverifiedTable {
        fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
            // The post-unmask re-mask write is dropped: the
            // entry stays unmasked device-side.
            if self.unmask_issued && offset % 16 == 12 && value == 1 {
                return Ok(());
            }
            let index = usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
            *self
                .dwords
                .get_mut(index)
                .ok_or(ProbeError::MmioPlanRejected)? = value;
            Ok(())
        }

        fn read_table_dword(&mut self, offset: u64) -> Result<u32, ProbeError> {
            let index = usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
            let value = *self.dwords.get(index).ok_or(ProbeError::MmioPlanRejected)?;
            if offset % 16 == 12 && self.unmask_issued {
                self.vc_reads_after_unmask += 1;
                return Ok(if self.vc_reads_after_unmask == 1 {
                    self.first_unmask_readback
                } else {
                    0
                });
            }
            Ok(value)
        }

        fn write_table_unmask(
            &mut self,
            offset: u64,
            _token: MsixUnmaskToken,
        ) -> Result<(), ProbeError> {
            if offset % 16 != 12 {
                return Err(ProbeError::MmioPlanRejected);
            }
            let index = usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
            *self
                .dwords
                .get_mut(index)
                .ok_or(ProbeError::MmioPlanRejected)? = 0;
            self.unmask_issued = true;
            Ok(())
        }
    }

    fn msix_plans_and_config_plan() -> (VirtioMmioPlans, MsixConfigEnablePlan) {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4); // cap at 0x84, 4 vectors
        let (_, transport) = prepare(function, &config).unwrap();
        let plans = VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE).unwrap();
        let plan = MsixConfigEnablePlan::new(&config, 0x84, &plans).unwrap();
        (plans, plan)
    }

    fn msix_enable_receipt(plan: &MsixConfigEnablePlan) -> MsixConfigEnableReceipt {
        plan.execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap()
    }

    /// All-masked clear plan for the 4-vector fixture.
    fn msix_clear_plan(
        plans: &VirtioMmioPlans,
        config_plan: &MsixConfigEnablePlan,
    ) -> MsixFunctionMaskClearPlan<'static> {
        let mut sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let dispositions = [0u16, 1, 2, 3]
            .map(|index| MsixEntryDisposition::Masked(sink.mask_entry(index).unwrap()));
        let proof = MsixAllEntriesProof::new(msix_enable_receipt(config_plan), plans, dispositions)
            .unwrap();
        MsixFunctionMaskClearPlan::new(proof)
    }

    #[test]
    fn msix_function_mask_clear_requires_all_entries_proof_and_enable_receipt() {
        let (plans, config_plan) = msix_plans_and_config_plan();
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let receipt = config_plan.execute_masked_enable(&mut config_sink).unwrap();
        assert_eq!(config_sink.control, 0xc003); // enabled, function masked

        // Account every entry: 0/2/3 masked through the table
        // sink, 1 programmed masked-first then unmasked behind
        // its IDT proof. No entry is left to a bare claim.
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Entry past the 4-entry table cannot be masked or
        // receipted; nothing is written.
        assert_eq!(
            table_sink.mask_entry(4).map(|_| ()),
            Err(ProbeError::MmioPlanRejected)
        );
        assert_eq!(table_sink.backend().writes, 0);
        let masked0 = table_sink.mask_entry(0).unwrap();
        assert_eq!(masked0.entry_index(), 0);
        assert_eq!(masked0.entry_virtual(), table_sink.window_base());
        let masked2 = table_sink.mask_entry(2).unwrap();
        let masked3 = table_sink.mask_entry(3).unwrap();
        let vector_plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        vector_plan
            .execute_masked_writes(&plans, &mut table_sink)
            .unwrap();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        // SAFETY: test IDT is never loaded; the fake table
        // backend stands in for MMIO and no interrupt can be
        // delivered by this test.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let bound1 = MsixUnmaskPlan::new(&vector_plan, &plans, proof)
            .unwrap()
            .execute_with_receipt(&mut table_sink)
            .unwrap();
        assert_eq!(bound1.entry_index(), 1);
        assert_eq!(bound1.vector(), 0x41);
        assert_eq!(bound1.entry_virtual(), vector_plan.entry_virtual);
        // Masked entries read masked, bound entry unmasked.
        assert_eq!(table_sink.backend().dwords[3], 1);
        assert_eq!(table_sink.backend().dwords[7], 0);
        assert_eq!(table_sink.backend().dwords[11], 1);
        assert_eq!(table_sink.backend().dwords[15], 1);

        // Dispositions in any order, each entry exactly once.
        let proof = MsixAllEntriesProof::new(
            receipt,
            &plans,
            [
                MsixEntryDisposition::Masked(masked2),
                MsixEntryDisposition::IdtBound(bound1),
                MsixEntryDisposition::Masked(masked3),
                MsixEntryDisposition::Masked(masked0),
            ],
        )
        .unwrap();
        assert_eq!(proof.capability_offset(), 0x84);
        assert_eq!(proof.vector_count(), 4);
        assert_eq!(proof.masked_entry_count(), 3);
        assert_eq!(proof.idt_bound_entry_count(), 1);

        let clear = MsixFunctionMaskClearPlan::new(proof);
        assert_eq!(clear.message_control_offset(), 0x86);
        assert_eq!(clear.function_mask_clear_write(), (0x86, 0x8003));
        let receipt = clear.execute(&mut config_sink).unwrap();
        assert_eq!(receipt.capability_offset(), 0x84);
        assert_eq!(receipt.vector_count(), 4);
        assert_eq!(receipt.masked_entry_count(), 3);
        assert_eq!(receipt.idt_bound_entry_count(), 1);
        assert_eq!(receipt.live_message_control(), 0xc003);
        assert_eq!(receipt.readback_message_control(), 0x8003);
        assert!(receipt.enabled());
        assert!(!receipt.function_masked());
        // Exactly two config writes across the whole sequence:
        // masked enable, then the gated clear.
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(config_sink.writes[0], (0x86, 0xc003));
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
        assert_eq!(config_sink.control, 0x8003);
        assert_eq!(config_sink.read_count, 6);
    }

    #[test]
    fn msix_all_entries_proof_rejects_incomplete_duplicate_and_foreign_entries() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        let (plans, config_plan) = msix_plans_and_config_plan();
        let mut sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut masked =
            |index: u16| MsixEntryDisposition::<'static>::Masked(sink.mask_entry(index).unwrap());

        // Missing entry 3: the unaccounted entry could be a
        // stale firmware vector, so the proof fails closed.
        assert!(matches!(
            MsixAllEntriesProof::new(
                msix_enable_receipt(&config_plan),
                &plans,
                [masked(0), masked(1), masked(2)],
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // No dispositions at all.
        assert!(matches!(
            MsixAllEntriesProof::new(
                msix_enable_receipt(&config_plan),
                &plans,
                core::iter::empty(),
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Duplicate entry 0, entry 3 never accounted.
        assert!(matches!(
            MsixAllEntriesProof::new(
                msix_enable_receipt(&config_plan),
                &plans,
                [masked(0), masked(0), masked(1), masked(2)],
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Extra fifth disposition past the proven table size.
        assert!(matches!(
            MsixAllEntriesProof::new(
                msix_enable_receipt(&config_plan),
                &plans,
                [masked(0), masked(1), masked(2), masked(3), masked(0)],
            ),
            Err(ProbeError::MmioPlanRejected)
        ));

        // Receipts minted through another function's table sink
        // do not account for this table's entries.
        let function = network_function();
        let mut config = config_for(&function);
        with_msix(&mut config, 0x1fc0 | 2, 0xff8 | 4);
        let (_, transport) = prepare(function, &config).unwrap();
        let other_plans =
            VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE + 0x10_0000)
                .unwrap();
        let mut other_sink =
            MsixWindowSink::new(other_plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let foreign = [0u16, 1, 2, 3].map(|index| {
            MsixEntryDisposition::<'static>::Masked(other_sink.mask_entry(index).unwrap())
        });
        assert!(matches!(
            MsixAllEntriesProof::new(msix_enable_receipt(&config_plan), &plans, foreign),
            Err(ProbeError::MmioPlanRejected)
        ));

        // Plans without MSI-X, and a tampered table window,
        // cannot carry a proof even with a valid receipt.
        let (_, plain) = prepare(function, &config_for(&function)).unwrap();
        let plain_plans =
            VirtioPciProbe::mmio_mapping_plans(&plain.caps, KERNEL_MMIO_BASE).unwrap();
        assert!(matches!(
            MsixAllEntriesProof::new(
                msix_enable_receipt(&config_plan),
                &plain_plans,
                core::iter::empty(),
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        let mut tampered = plans;
        tampered.msix_table.as_mut().unwrap().window_length = 128;
        assert!(matches!(
            MsixAllEntriesProof::new(
                msix_enable_receipt(&config_plan),
                &tampered,
                [masked(0), masked(1), masked(2), masked(3)],
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
    }

    #[test]
    fn msix_function_mask_clear_executor_fails_closed() {
        let (plans, config_plan) = msix_plans_and_config_plan();

        // Live Message Control is anything but the verified
        // masked-enable value — already unmasked, disabled,
        // reserved bits, or resized since the enable: nothing
        // is written on this proof.
        for live in [0x8003u16, 0x4003, 0x0003, 0xc803, 0xc007, 0xc000] {
            let mut sink = FakeMsixConfig::new(live);
            assert!(matches!(
                msix_clear_plan(&plans, &config_plan).execute(&mut sink),
                Err(ProbeError::UnsupportedTransport)
            ));
            assert_eq!(sink.write_count, 0, "live {live:#x}");
            assert_eq!(sink.control, live);
        }
        // Capability vanished/changed ID or bad next pointer.
        for header in [0x0005u16, 0x4211, 0x8811] {
            let mut sink = FakeMsixConfig::new(0xc003);
            sink.header = header;
            assert!(matches!(
                msix_clear_plan(&plans, &config_plan).execute(&mut sink),
                Err(ProbeError::UnsupportedTransport)
            ));
            assert_eq!(sink.write_count, 0, "header {header:#x}");
        }
        // Write lands wrong: mask stays set, enable drops, size
        // or reserved bits change. Verification failure, never
        // a receipt, and no corrective second write.
        for lands in [0xc003u16, 0x0003, 0x4003, 0x8007, 0x8803] {
            let mut sink = FakeMsixConfig::new(0xc003);
            sink.write_lands_as = Some(lands);
            assert!(matches!(
                msix_clear_plan(&plans, &config_plan).execute(&mut sink),
                Err(ProbeError::MsixConfigVerificationFailed)
            ));
            assert_eq!(sink.write_count, 1, "lands {lands:#x}");
            assert_eq!(sink.writes[0], (0x86, 0x8003));
        }
        // Sink errors propagate; pre-write failures write
        // nothing.
        for fail_at in [0usize, 1] {
            let mut sink = FakeMsixConfig::new(0xc003);
            sink.fail_read_at = Some(fail_at);
            assert!(matches!(
                msix_clear_plan(&plans, &config_plan).execute(&mut sink),
                Err(ProbeError::ConfigAccessFailed)
            ));
            assert_eq!(sink.write_count, 0);
        }
        let mut sink = FakeMsixConfig::new(0xc003);
        sink.fail_write = true;
        assert!(matches!(
            msix_clear_plan(&plans, &config_plan).execute(&mut sink),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(sink.control, 0xc003);
        let mut sink = FakeMsixConfig::new(0xc003);
        sink.fail_read_at = Some(2); // read-back read
        assert!(matches!(
            msix_clear_plan(&plans, &config_plan).execute(&mut sink),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(sink.write_count, 1);

        // Default-deny: a sink that does not opt into writing
        // can never be written through, even by this executor.
        struct ReadOnlyMsixConfig(FakeMsixConfig);
        impl MsixConfigSink for ReadOnlyMsixConfig {
            fn read_config16(&mut self, offset: u16) -> Result<u16, ProbeError> {
                self.0.read_config16(offset)
            }
        }
        let mut sink = ReadOnlyMsixConfig(FakeMsixConfig::new(0xc003));
        assert!(matches!(
            msix_clear_plan(&plans, &config_plan).execute(&mut sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(sink.0.control, 0xc003);

        // All-masked proof clears cleanly: no bound entries, so
        // nothing can deliver after the clear either.
        let clear = msix_clear_plan(&plans, &config_plan);
        assert_eq!(clear.vector_count(), 4);
        assert_eq!(clear.masked_entry_count(), 4);
        assert_eq!(clear.idt_bound_entry_count(), 0);
        let mut sink = FakeMsixConfig::new(0xc003);
        let receipt = clear.execute(&mut sink).unwrap();
        assert_eq!(receipt.masked_entry_count(), 4);
        assert_eq!(receipt.idt_bound_entry_count(), 0);
        assert!(receipt.enabled());
        assert!(!receipt.function_masked());
        assert_eq!(sink.writes[0], (0x86, 0x8003));
        assert_eq!(sink.control, 0x8003);
    }

    /// Session fixture: ownership proof bound to the probe
    /// fixture. SAFETY: test fixture; fake sinks perform no
    /// hardware access, so the exclusivity assertion is
    /// vacuous here.
    fn msix_session<'idt>(
        function: &PciFunction,
        config: &[u8],
        plans: &VirtioMmioPlans,
    ) -> MsixEntryProgrammingSession<'static, 'idt> {
        let proof =
            unsafe { PciFunctionOwnershipProof::assume_exclusive_ownership(function) }.unwrap();
        MsixEntryProgrammingSession::from_probe(proof, function, config, BAR_SIZES, plans).unwrap()
    }

    #[test]
    fn msix_session_binds_enable_programming_and_clear_under_one_proof() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        let mut session = msix_session(&function, &config, &plans);
        assert_eq!(session.function(), function);
        assert_eq!(session.vector_count(), 4);
        assert!(!session.masked_enable_verified());
        assert_eq!(session.remaining_entry_count(), 4);

        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Entry programming before the masked enable is
        // rejected with nothing written.
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(table_sink.backend().writes, 0);

        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        assert!(session.masked_enable_verified());
        assert_eq!(
            session.enable_receipt().unwrap().readback_message_control(),
            0xc003
        );
        // A second enable attempt through the same session is
        // rejected; the proof yields one attempt.
        assert!(matches!(
            session.execute_masked_enable(&mut config_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(config_sink.write_count, 1);

        // Account every entry through the session: 0 masked,
        // 1 programmed masked-first then unmasked behind its
        // IDT proof, 2 programmed but left masked, 3 masked.
        session.mask_entry(0, &mut table_sink).unwrap();
        let bound_plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // SAFETY: test IDT is never loaded; the fake table
        // backend stands in for MMIO.
        let idt_proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        session
            .program_and_unmask_entry(&bound_plan, idt_proof, &mut table_sink)
            .unwrap();
        let masked_plan = MsixVectorPlan::new(&plans, 2, 0x42, 3).unwrap();
        session
            .program_masked_entry(&masked_plan, &mut table_sink)
            .unwrap();
        session.mask_entry(3, &mut table_sink).unwrap();
        assert!(session.is_complete());
        assert_eq!(session.masked_entry_count(), 3);
        assert_eq!(session.idt_bound_entry_count(), 1);
        assert_eq!(session.remaining_entry_count(), 0);
        // Bound entry: address/data programmed, unmasked.
        // Programmed-masked entry: address/data, still masked.
        assert_eq!(table_sink.backend().dwords[4], bound_plan.message_address());
        assert_eq!(table_sink.backend().dwords[6], 0x41);
        assert_eq!(table_sink.backend().dwords[7], 0);
        assert_eq!(
            table_sink.backend().dwords[8],
            masked_plan.message_address()
        );
        assert_eq!(table_sink.backend().dwords[11], 1);
        assert_eq!(table_sink.backend().dwords[3], 1);
        assert_eq!(table_sink.backend().dwords[15], 1);

        // The clear drives the all-entries proof the session
        // accounted; exactly two config writes in total.
        let receipt = session
            .execute_function_mask_clear(&mut config_sink)
            .unwrap();
        assert!(session.function_mask_cleared());
        assert_eq!(receipt.masked_entry_count(), 3);
        assert_eq!(receipt.idt_bound_entry_count(), 1);
        assert_eq!(receipt.live_message_control(), 0xc003);
        assert_eq!(receipt.readback_message_control(), 0x8003);
        assert!(receipt.enabled());
        assert!(!receipt.function_masked());
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(config_sink.writes[0], (0x86, 0xc003));
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));

        // After the clear, no entry or config operation is
        // accepted through this session.
        let writes = table_sink.backend().writes;
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(table_sink.backend().writes, writes);
        assert!(matches!(
            session.execute_function_mask_clear(&mut config_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(config_sink.write_count, 2);
    }

    #[test]
    fn msix_session_premature_clear_and_duplicate_entries_fail_closed() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session::<'static>(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        // Entry 3 unaccounted: the clear is unreachable,
        // writes nothing, and the session stays usable.
        assert!(!session.is_complete());
        assert!(matches!(
            session.execute_function_mask_clear(&mut config_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        // Duplicate and out-of-range entries are rejected
        // before any write.
        let writes = table_sink.backend().writes;
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert!(matches!(
            session.mask_entry(4, &mut table_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(table_sink.backend().writes, writes);
        assert_eq!(session.accounted_entry_count(), 3);
        // Finish accounting; the same session now clears.
        session.mask_entry(3, &mut table_sink).unwrap();
        let receipt = session
            .execute_function_mask_clear(&mut config_sink)
            .unwrap();
        assert_eq!(receipt.masked_entry_count(), 4);
        assert_eq!(receipt.idt_bound_entry_count(), 0);
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
    }

    #[test]
    fn msix_session_rejects_foreign_sink_and_wrong_vector_proof() {
        use crate::memory::kernel_map::KERNEL_MMIO_BASE;
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        assert!(idt.set_handler(0x42, 0xffff_8000_0000_1000, 0x08));
        // A proof minted for another function cannot open a
        // session for this one.
        let mut other = function;
        other.device = 6;
        // SAFETY: test fixture, no hardware access.
        let foreign_proof =
            unsafe { PciFunctionOwnershipProof::assume_exclusive_ownership(&other) }.unwrap();
        assert!(matches!(
            MsixEntryProgrammingSession::<'_, 'static>::from_probe(
                foreign_proof,
                &function,
                &config,
                BAR_SIZES,
                &plans
            ),
            Err(ProbeError::UnsupportedTransport)
        ));

        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        // Same-sized table sink at another function's window:
        // rejected before any write.
        let (_, transport) = prepare(function, &config).unwrap();
        let other_plans =
            VirtioPciProbe::mmio_mapping_plans(&transport.caps, KERNEL_MMIO_BASE + 0x10_0000)
                .unwrap();
        let mut foreign_sink =
            MsixWindowSink::new(other_plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        assert!(matches!(
            session.mask_entry(0, &mut foreign_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(foreign_sink.backend().writes, 0);
        assert_eq!(session.accounted_entry_count(), 0);

        // IDT proof for a different vector than the plan's:
        // rejected before the masked programming sequence.
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let vector_plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // SAFETY: test IDT is never loaded; fake backend.
        let wrong_proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x42) }.unwrap();
        assert!(matches!(
            session.program_and_unmask_entry(&vector_plan, wrong_proof, &mut table_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(session.accounted_entry_count(), 0);
        // The correct proof then programs and binds the entry.
        // SAFETY: as above.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        session
            .program_and_unmask_entry(&vector_plan, proof, &mut table_sink)
            .unwrap();
        assert_eq!(session.idt_bound_entry_count(), 1);
        assert_eq!(table_sink.backend().dwords[7], 0);
    }

    #[test]
    fn msix_session_cf8_paths_fail_closed_without_hardware() {
        let (function, config, plans) = msix_probe_fixture();
        // Masked enable over CF8: test builds perform no port
        // I/O, so the first live re-read fails closed and the
        // session is quarantined — no entry programming.
        let mut session = msix_session::<'static>(&function, &config, &plans);
        assert!(matches!(
            session.execute_masked_enable_cf8(),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert!(!session.masked_enable_verified());
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(table_sink.backend().writes, 0);

        // Function-mask clear over CF8 on a complete session:
        // same fail-closed first re-read, no clear claimed,
        // session quarantined afterwards.
        let mut session = msix_session::<'static>(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        assert!(session.is_complete());
        assert!(matches!(
            session.execute_function_mask_clear_cf8(),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert!(!session.function_mask_cleared());
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
    }

    #[test]
    fn msix_session_default_deny_unmask_leaves_entry_masked_and_retryable() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        // Backend that never opted into unmasking.
        #[derive(Default)]
        struct MaskOnlyTable {
            dwords: [u32; 16],
        }
        impl MsixWriteBackend for MaskOnlyTable {
            fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = value;
                Ok(())
            }
        }
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), MaskOnlyTable::default()).unwrap();
        let vector_plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // SAFETY: test IDT is never loaded; fake backend.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        assert!(matches!(
            session.program_and_unmask_entry(&vector_plan, proof, &mut table_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Programmed masked-first, still masked, unaccounted:
        // it can now be accounted as masked instead.
        assert_eq!(
            table_sink.backend().dwords[4],
            vector_plan.message_address()
        );
        assert_eq!(table_sink.backend().dwords[7], 1);
        assert_eq!(session.accounted_entry_count(), 0);
        session.mask_entry(1, &mut table_sink).unwrap();
        assert_eq!(session.masked_entry_count(), 1);
        assert_eq!(session.idt_bound_entry_count(), 0);
    }

    #[test]
    fn msix_session_verified_programming_requires_exact_readback() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session::<'static>(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let plan = MsixVectorPlan::new(&plans, 2, 0x42, 3).unwrap();
        let readback = session
            .program_masked_entry_verified(&plan, &mut table_sink)
            .unwrap();
        assert_eq!(readback.entry_index(), 2);
        assert_eq!(readback.vector(), 0x42);
        assert_eq!(readback.entry_virtual(), plan.entry_virtual);
        assert_eq!(session.masked_entry_count(), 1);
        // Table holds exactly the masked program.
        assert_eq!(table_sink.backend().dwords[8], plan.message_address());
        assert_eq!(table_sink.backend().dwords[9], 0);
        assert_eq!(table_sink.backend().dwords[10], 0x42);
        assert_eq!(table_sink.backend().dwords[11], 1);
        // A plan for another window cannot verify through
        // this sink, even with a matching entry index.
        let foreign = MsixVectorPlan {
            entry_virtual: plan.entry_virtual + 0x1_0000,
            ..plan
        };
        assert!(matches!(
            table_sink.verify_masked_entry(&foreign),
            Err(ProbeError::MmioPlanRejected)
        ));
    }

    #[test]
    fn msix_session_readback_mismatch_and_default_deny_leave_entry_unaccounted() {
        let (function, config, plans) = msix_probe_fixture();
        // Backend whose reads lie about message data: the
        // programmed entry must not be accounted.
        #[derive(Default)]
        struct LyingTable {
            dwords: [u32; 16],
        }
        impl MsixWriteBackend for LyingTable {
            fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = value;
                Ok(())
            }
            fn read_table_dword(&mut self, offset: u64) -> Result<u32, ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                let value = *self.dwords.get(index).ok_or(ProbeError::MmioPlanRejected)?;
                // Message-data dword reads back wrong.
                Ok(if offset % 16 == 8 { value ^ 0xff } else { value })
            }
        }
        let mut session = msix_session::<'static>(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut lying_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), LyingTable::default()).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        assert!(matches!(
            session.program_masked_entry_verified(&plan, &mut lying_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(session.accounted_entry_count(), 0);
        // Entry was programmed masked-first and stays masked.
        assert_eq!(lying_sink.backend().dwords[7], 1);

        // Default-deny backend (no read opt-in): verified
        // programming fails closed, entry unaccounted, then
        // the explicit unverified path can still account it.
        #[derive(Default)]
        struct WriteOnlyTable {
            dwords: [u32; 16],
        }
        impl MsixWriteBackend for WriteOnlyTable {
            fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = value;
                Ok(())
            }
        }
        let mut write_only_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), WriteOnlyTable::default()).unwrap();
        assert!(matches!(
            session.program_masked_entry_verified(&plan, &mut write_only_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(session.accounted_entry_count(), 0);
        session
            .program_masked_entry(&plan, &mut write_only_sink)
            .unwrap();
        assert_eq!(session.masked_entry_count(), 1);
    }

    #[test]
    fn msix_session_verified_unmask_requires_masked_and_unmasked_readback() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // SAFETY: test IDT is never loaded; fake backend.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let readback = session
            .program_and_unmask_entry_verified(&plan, proof, &mut table_sink)
            .unwrap();
        assert_eq!(readback.entry_index(), 1);
        assert_eq!(session.idt_bound_entry_count(), 1);
        // Programmed exactly, vector control read back unmasked.
        assert_eq!(table_sink.backend().dwords[4], plan.message_address());
        assert_eq!(table_sink.backend().dwords[6], 0x41);
        assert_eq!(table_sink.backend().dwords[7], 0);
    }

    #[test]
    fn msix_session_verified_unmask_readback_failure_remasks_and_stays_unaccounted() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        // Backend opted into unmasking, but vector control
        // always reads back masked: the unmask cannot be
        // verified, so the entry must be re-masked and stay
        // unaccounted.
        #[derive(Default)]
        struct StuckMaskTable {
            dwords: [u32; 16],
        }
        impl MsixWriteBackend for StuckMaskTable {
            fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = value;
                Ok(())
            }
            fn read_table_dword(&mut self, offset: u64) -> Result<u32, ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                let value = *self.dwords.get(index).ok_or(ProbeError::MmioPlanRejected)?;
                Ok(if offset % 16 == 12 { 1 } else { value })
            }
            fn write_table_unmask(
                &mut self,
                offset: u64,
                _token: MsixUnmaskToken,
            ) -> Result<(), ProbeError> {
                if offset % 16 != 12 {
                    return Err(ProbeError::MmioPlanRejected);
                }
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = 0;
                Ok(())
            }
        }
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), StuckMaskTable::default()).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // SAFETY: test IDT is never loaded; fake backend.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        assert!(matches!(
            session.program_and_unmask_entry_verified(&plan, proof, &mut table_sink),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(session.accounted_entry_count(), 0);
        // Re-masked after the failed verification.
        assert_eq!(table_sink.backend().dwords[7], 1);
        session.mask_entry(1, &mut table_sink).unwrap();
        assert_eq!(session.masked_entry_count(), 1);
    }

    #[test]
    fn msix_remask_entry_verified_requires_exact_masked_readback() {
        let (_, _, plans) = msix_probe_fixture();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Verified re-mask: mask write lands and vector
        // control reads back exactly 1.
        let receipt = table_sink
            .remask_entry_verified(plan.entry_virtual, plan.entry_index)
            .unwrap();
        assert_eq!(receipt.entry_virtual(), plan.entry_virtual);
        assert_eq!(receipt.entry_index(), 1);
        assert_eq!(table_sink.backend().dwords[7], 1);
        // A foreign entry address is rejected before any
        // write, even with a matching entry index.
        let writes_before = table_sink.backend().writes;
        assert!(matches!(
            table_sink.remask_entry_verified(plan.entry_virtual + 0x1_0000, plan.entry_index),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(table_sink.backend().writes, writes_before);
        // Vector control reading back reserved bits (3: mask
        // bit plus a reserved bit) is not a verified re-mask.
        #[derive(Default)]
        struct ReservedReadbackTable {
            dwords: [u32; 16],
        }
        impl MsixWriteBackend for ReservedReadbackTable {
            fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                *self
                    .dwords
                    .get_mut(index)
                    .ok_or(ProbeError::MmioPlanRejected)? = value;
                Ok(())
            }
            fn read_table_dword(&mut self, offset: u64) -> Result<u32, ProbeError> {
                let index =
                    usize::try_from(offset / 4).map_err(|_| ProbeError::MmioPlanRejected)?;
                let value = *self.dwords.get(index).ok_or(ProbeError::MmioPlanRejected)?;
                Ok(if offset % 16 == 12 { 3 } else { value })
            }
        }
        let mut reserved_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), ReservedReadbackTable::default())
                .unwrap();
        assert!(matches!(
            reserved_sink.remask_entry_verified(plan.entry_virtual, plan.entry_index),
            Err(ProbeError::MsixRemaskVerificationFailed)
        ));
    }

    #[test]
    fn msix_session_verified_unmask_unverified_remask_escalates_and_quarantines() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        // Unmask read-back reports a reserved bit (2), and
        // the re-mask write is dropped device-side so vector
        // control keeps reading unmasked: the original
        // read-back error must escalate, the entry stays
        // unaccounted, and the session quarantines rather
        // than letting the possibly-unmasked entry be
        // accounted masked or cleared over.
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), RemaskUnverifiedTable::new(2)).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // SAFETY: test IDT is never loaded; fake backend.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        assert!(matches!(
            session.program_and_unmask_entry_verified(&plan, proof, &mut table_sink),
            Err(ProbeError::MsixRemaskVerificationFailed)
        ));
        assert_eq!(session.accounted_entry_count(), 0);
        assert_eq!(table_sink.backend().dwords[7], 0);
        // Quarantined: no further entry operation proceeds.
        assert!(matches!(
            session.mask_entry(1, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(session.accounted_entry_count(), 0);
    }

    /// Fake 1-qword MSI-X PBA backend (4-vector fixture).
    /// No real MMIO.
    #[derive(Default)]
    struct FakeMsixPba {
        qword: u64,
        reads: usize,
    }

    impl MsixPbaReadBackend for FakeMsixPba {
        fn read_pba_qword(&mut self, offset: u64) -> Result<u64, ProbeError> {
            if offset != 0 {
                return Err(ProbeError::MmioPlanRejected);
            }
            self.reads += 1;
            Ok(self.qword)
        }
    }

    /// Fake PBA backend replaying a scripted result per read,
    /// so a test can model pending state changing (or reads
    /// starting to fail) between the pre- and post-clear
    /// snapshots of the full clear flow. No real MMIO.
    struct ScriptedMsixPba<const N: usize> {
        script: [Result<u64, ProbeError>; N],
        reads: usize,
    }

    impl<const N: usize> MsixPbaReadBackend for ScriptedMsixPba<N> {
        fn read_pba_qword(&mut self, offset: u64) -> Result<u64, ProbeError> {
            if offset != 0 {
                return Err(ProbeError::MmioPlanRejected);
            }
            let result = self
                .script
                .get(self.reads)
                .copied()
                .unwrap_or(Err(ProbeError::MmioPlanRejected));
            self.reads += 1;
            result
        }
    }

    #[test]
    fn msix_pba_snapshot_reads_pending_bits_and_counts_them() {
        let (_, _, plans) = msix_probe_fixture();
        // Entries 0 and 2 pending.
        let mut sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            FakeMsixPba {
                qword: 0b0101,
                reads: 0,
            },
        )
        .unwrap();
        assert_eq!(sink.vector_count(), 4);
        assert_eq!(sink.window_length(), 8);
        let mut out = [0u64; 1];
        let receipt = sink.read_pending_snapshot(&mut out).unwrap();
        assert_eq!(out, [0b0101]);
        assert_eq!(receipt.vector_count(), 4);
        assert_eq!(receipt.pending_count(), 2);
        assert!(sink.entry_pending(0).unwrap());
        assert!(!sink.entry_pending(1).unwrap());
        assert!(sink.entry_pending(2).unwrap());
        // Out-of-range entry and wrong-sized snapshot buffer
        // fail closed without reading the backend.
        let reads_before = sink.backend().reads;
        assert!(matches!(
            sink.entry_pending(4),
            Err(ProbeError::MmioPlanRejected)
        ));
        let mut wrong = [0u64; 2];
        assert!(matches!(
            sink.read_pending_snapshot(&mut wrong),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(sink.backend().reads, reads_before);
    }

    #[test]
    fn msix_pba_reserved_bits_default_deny_and_tampered_window_fail_closed() {
        let (_, _, plans) = msix_probe_fixture();
        // Reserved bit past the 4 vectors set: not a valid PBA
        // read-back for this window, snapshot and per-entry.
        let mut sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            FakeMsixPba {
                qword: 1 << 4,
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        assert!(matches!(
            sink.read_pending_snapshot(&mut out),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert!(matches!(
            sink.entry_pending(0),
            Err(ProbeError::MmioPlanRejected)
        ));

        // Default-deny backend (no read opt-in) can never
        // produce a snapshot receipt.
        struct NoReadPba;
        impl MsixPbaReadBackend for NoReadPba {}
        let mut sink = MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, NoReadPba).unwrap();
        assert!(matches!(
            sink.read_pending_snapshot(&mut out),
            Err(ProbeError::MmioPlanRejected)
        ));

        // Vector count the window cannot hold, and a tampered
        // window length, are rejected at construction.
        assert!(matches!(
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 65, FakeMsixPba::default()),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert!(matches!(
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 0, FakeMsixPba::default()),
            Err(ProbeError::MmioPlanRejected)
        ));
        let mut tampered = plans.msix_pba.unwrap();
        tampered.window_length = 16;
        assert!(matches!(
            MsixPbaWindowSink::new(tampered, 4, FakeMsixPba::default()),
            Err(ProbeError::MmioPlanRejected)
        ));
    }

    #[test]
    fn msix_session_pba_snapshot_bound_to_enable_and_own_window() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session::<'static>(&function, &config, &plans);
        let mut sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            FakeMsixPba {
                qword: 0b0010,
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        // Before the masked enable verifies, pending bits are
        // not meaningful: fail closed, backend unread.
        assert!(matches!(
            session.read_pending_snapshot(&mut sink, &mut out),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(sink.backend().reads, 0);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let receipt = session.read_pending_snapshot(&mut sink, &mut out).unwrap();
        assert_eq!(out, [0b0010]);
        assert_eq!(receipt.pending_count(), 1);
        // Same window but a vector count that is not this
        // session's: rejected before any read.
        let mut mismatched =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 64, FakeMsixPba::default()).unwrap();
        assert!(matches!(
            session.read_pending_snapshot(&mut mismatched, &mut out),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(mismatched.backend().reads, 0);
        // Snapshot is read-only accounting-wise.
        assert_eq!(session.accounted_entry_count(), 0);
    }

    #[test]
    fn msix_session_pba_gated_clear_refuses_pending_then_clears_when_quiet() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session::<'static>(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        assert!(session.is_complete());
        // Entry 1 pending: gated clear refuses, writes no
        // config, and does not quarantine the session.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            FakeMsixPba {
                qword: 0b0010,
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated(
                &mut config_sink,
                &mut pba_sink,
                &mut out
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(out, [0b0010]);
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(!session.function_mask_cleared());
        // A mismatched PBA sink is refused before any read or
        // config write, session still usable.
        let mut mismatched =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 64, FakeMsixPba::default()).unwrap();
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated(
                &mut config_sink,
                &mut mismatched,
                &mut out
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(mismatched.backend().reads, 0);
        assert_eq!(config_sink.write_count, 1);
        // Quiet PBA: the same session clears, both receipts
        // returned as evidence.
        let mut quiet = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            FakeMsixPba {
                qword: 0,
                reads: 0,
            },
        )
        .unwrap();
        let (clear, pba) = session
            .execute_function_mask_clear_pba_gated(&mut config_sink, &mut quiet, &mut out)
            .unwrap();
        assert!(session.function_mask_cleared());
        assert_eq!(pba.pending_count(), 0);
        assert_eq!(pba.vector_count(), 4);
        assert_eq!(clear.masked_entry_count(), 4);
        assert!(!clear.function_masked());
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
    }

    #[test]
    fn msix_session_full_clear_flow_gates_then_snapshots_after_clear() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session::<'static>(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        assert!(session.is_complete());
        // Script: entry 1 pending at the gate, quiet on the
        // retry's pre-clear snapshot, entry 2 pending in the
        // post-clear snapshot.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0b0010), Ok(0), Ok(0b0100), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        // Pending at the gate: nothing written, session not
        // quarantined, still complete and retryable.
        assert!(matches!(
            session.execute_function_mask_clear_full_flow(
                &mut config_sink,
                &mut pba_sink,
                &mut out
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(session.is_complete());
        assert!(!session.function_mask_cleared());
        // Quiet gate: verified clear, then the post-clear
        // snapshot is captured into `out`. The entry that
        // pended after the clear is returned as evidence, not
        // treated as a failure.
        let (clear, pre, post) = session
            .execute_function_mask_clear_full_flow(&mut config_sink, &mut pba_sink, &mut out)
            .unwrap();
        assert!(session.function_mask_cleared());
        assert_eq!(pre.pending_count(), 0);
        assert_eq!(post.pending_count(), 1);
        assert_eq!(post.vector_count(), 4);
        assert_eq!(out, [0b0100]);
        assert_eq!(clear.masked_entry_count(), 4);
        assert!(!clear.function_masked());
        assert_eq!(clear.readback_message_control(), 0x8003);
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(pba_sink.backend().reads, 3);
    }

    #[test]
    fn msix_session_full_clear_flow_post_snapshot_failure_remasks_and_quarantines() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session::<'static>(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        // Quiet at the gate, but the post-clear snapshot read
        // fails: the flow must fail closed with the original
        // error, re-mask the function mask, and quarantine
        // the session rather than claim a verified clear.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [
                    Ok(0),
                    Err(ProbeError::ConfigAccessFailed),
                    Ok(0),
                    Ok(0),
                ],
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        assert!(matches!(
            session.execute_function_mask_clear_full_flow(
                &mut config_sink,
                &mut pba_sink,
                &mut out
            ),
            Err(ProbeError::ConfigAccessFailed)
        ));
        // Clear write issued and verified, then the masked
        // value written back and read back: control is
        // masked again.
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
        assert_eq!(config_sink.writes[2], (0x86, 0xc003));
        assert_eq!(config_sink.write_count, 3);
        assert_eq!(config_sink.control, 0xc003);
        // Quarantined: no cleared claim, no further snapshot
        // or clear attempt through this session.
        assert!(!session.function_mask_cleared());
        assert!(!session.is_complete());
        assert!(matches!(
            session.read_pending_snapshot(&mut pba_sink, &mut out),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert!(matches!(
            session.execute_function_mask_clear(&mut config_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(config_sink.write_count, 3);
    }

    #[test]
    fn msix_session_full_clear_flow_remask_failure_escalates_and_quarantines() {
        let (function, config, plans) = msix_probe_fixture();
        // Config sink that refuses the third write overall
        // (masked enable, clear, then the re-mask): the
        // re-mask cannot land, so the function is left
        // unmasked-but-unverified, the session must stay
        // quarantined, and the unverified re-mask must
        // escalate past the snapshot error (reserved PBA
        // bit, MmioPlanRejected) instead of being swallowed
        // behind it.
        struct RemaskRefusingConfig(FakeMsixConfig);
        impl MsixConfigSink for RemaskRefusingConfig {
            fn read_config16(&mut self, offset: u16) -> Result<u16, ProbeError> {
                self.0.read_config16(offset)
            }
            fn write_config16(
                &mut self,
                offset: u16,
                value: u16,
                token: MsixConfigWriteToken,
            ) -> Result<(), ProbeError> {
                if self.0.write_count == 2 {
                    return Err(ProbeError::ConfigAccessFailed);
                }
                self.0.write_config16(offset, value, token)
            }
        }
        let mut session = msix_session::<'static>(&function, &config, &plans);
        let mut config_sink = RemaskRefusingConfig(FakeMsixConfig::new(0x0003));
        session.execute_masked_enable(&mut config_sink).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        // Reserved bit past the 4 vectors in the post-clear
        // snapshot: not a valid PBA read-back, so the flow
        // fails closed exactly like a read error.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0), Ok(1 << 4), Ok(0), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        assert!(matches!(
            session.execute_function_mask_clear_full_flow(
                &mut config_sink,
                &mut pba_sink,
                &mut out
            ),
            Err(ProbeError::MsixFunctionMaskRemaskVerificationFailed)
        ));
        // Re-mask was attempted (and refused): control still
        // reads cleared, no verified claim is made, and the
        // quarantined session permits nothing further.
        assert_eq!(config_sink.0.writes[1], (0x86, 0x8003));
        assert_eq!(config_sink.0.write_count, 2);
        assert_eq!(config_sink.0.control, 0x8003);
        assert!(!session.function_mask_cleared());
        assert!(matches!(
            session.read_pending_snapshot(&mut pba_sink, &mut out),
            Err(ProbeError::UnsupportedTransport)
        ));
    }

    #[test]
    fn msix_session_full_clear_flow_dropped_remask_write_escalates() {
        let (function, config, plans) = msix_probe_fixture();
        // Config sink that silently drops the third write
        // overall (masked enable, clear, then the re-mask):
        // the write reports success but Message Control still
        // reads cleared, so only the re-mask read-back can
        // catch it. The flow must escalate to the unverified
        // function-mask re-mask error, not return the
        // post-clear snapshot error as if the function were
        // proven masked again.
        struct RemaskDroppingConfig {
            inner: FakeMsixConfig,
            dropped_remask_writes: usize,
        }
        impl MsixConfigSink for RemaskDroppingConfig {
            fn read_config16(&mut self, offset: u16) -> Result<u16, ProbeError> {
                self.inner.read_config16(offset)
            }
            fn write_config16(
                &mut self,
                offset: u16,
                value: u16,
                token: MsixConfigWriteToken,
            ) -> Result<(), ProbeError> {
                if self.inner.write_count == 2 {
                    self.dropped_remask_writes += 1;
                    return Ok(());
                }
                self.inner.write_config16(offset, value, token)
            }
        }
        let mut session = msix_session::<'static>(&function, &config, &plans);
        let mut config_sink = RemaskDroppingConfig {
            inner: FakeMsixConfig::new(0x0003),
            dropped_remask_writes: 0,
        };
        session.execute_masked_enable(&mut config_sink).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        // Quiet at the gate, post-clear snapshot read fails:
        // the snapshot error (ConfigAccessFailed) must NOT
        // stand, because the re-mask read-back (still 0x8003,
        // Function Mask clear) does not verify.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0), Err(ProbeError::ConfigAccessFailed), Ok(0), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        assert!(matches!(
            session.execute_function_mask_clear_full_flow(
                &mut config_sink,
                &mut pba_sink,
                &mut out
            ),
            Err(ProbeError::MsixFunctionMaskRemaskVerificationFailed)
        ));
        assert_eq!(config_sink.dropped_remask_writes, 1);
        assert_eq!(config_sink.inner.writes[1], (0x86, 0x8003));
        assert_eq!(config_sink.inner.write_count, 2);
        assert_eq!(config_sink.inner.control, 0x8003);
        // Quarantined: no cleared claim and no further
        // operation through this session.
        assert!(!session.function_mask_cleared());
        assert!(matches!(
            session.read_pending_snapshot(&mut pba_sink, &mut out),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert!(matches!(
            session.execute_function_mask_clear(&mut config_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
    }

    #[test]
    fn msix_session_unmask_pba_full_flow_gates_own_pending_then_snapshots() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        // SAFETY: test IDT is never loaded; fake backends only.
        let proof = || unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // Script: entry 1 itself pending at the first gate;
        // on retry only entries 0 and 2 pending pre-unmask
        // (masked entries pend normally, must not block), and
        // entry 1 pending in the post-unmask snapshot.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0b0010), Ok(0b0101), Ok(0b0010), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        // Own pending bit set: unmask refused, entry left
        // programmed and masked, unaccounted, no unmask write
        // issued, session not quarantined.
        assert!(matches!(
            session.program_and_unmask_entry_verified_pba_full_flow(
                &plan,
                proof(),
                &mut table_sink,
                &mut pba_sink,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(pre_out, [0b0010]);
        assert_eq!(table_sink.backend().dwords[7], 1);
        assert_eq!(table_sink.backend().unmask_offset, None);
        assert_eq!(session.accounted_entry_count(), 0);
        // Retry with a fresh proof: other entries pending does
        // not block, the verified unmask lands, and the
        // post-unmask pending bit is returned as evidence,
        // not treated as a failure.
        let (readback, pre, post) = session
            .program_and_unmask_entry_verified_pba_full_flow(
                &plan,
                proof(),
                &mut table_sink,
                &mut pba_sink,
                &mut pre_out,
                &mut post_out,
            )
            .unwrap();
        assert_eq!(readback.entry_index(), 1);
        assert_eq!(pre.pending_count(), 2);
        assert_eq!(pre_out, [0b0101]);
        assert_eq!(post.pending_count(), 1);
        assert_eq!(post.vector_count(), 4);
        assert_eq!(post_out, [0b0010]);
        assert_eq!(session.idt_bound_entry_count(), 1);
        assert_eq!(table_sink.backend().dwords[4], plan.message_address());
        assert_eq!(table_sink.backend().dwords[6], 0x41);
        assert_eq!(table_sink.backend().dwords[7], 0);
        assert_eq!(pba_sink.backend().reads, 3);
    }

    #[test]
    fn msix_session_unmask_pba_full_flow_pre_snapshot_failure_stays_masked() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        // SAFETY: test IDT is never loaded; fake backends only.
        let proof = || unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // Pre-unmask snapshot read fails once, then quiet
        // pre/post snapshots on the retry.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Err(ProbeError::ConfigAccessFailed), Ok(0), Ok(0), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        assert!(matches!(
            session.program_and_unmask_entry_verified_pba_full_flow(
                &plan,
                proof(),
                &mut table_sink,
                &mut pba_sink,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::ConfigAccessFailed)
        ));
        // No unmask was issued on unverified pending state:
        // entry masked and unaccounted, retryable.
        assert_eq!(table_sink.backend().dwords[7], 1);
        assert_eq!(table_sink.backend().unmask_offset, None);
        assert_eq!(session.accounted_entry_count(), 0);
        let (_, pre, post) = session
            .program_and_unmask_entry_verified_pba_full_flow(
                &plan,
                proof(),
                &mut table_sink,
                &mut pba_sink,
                &mut pre_out,
                &mut post_out,
            )
            .unwrap();
        assert_eq!(pre.pending_count(), 0);
        assert_eq!(post.pending_count(), 0);
        assert_eq!(session.idt_bound_entry_count(), 1);
        assert_eq!(table_sink.backend().dwords[7], 0);
    }

    #[test]
    fn msix_session_unmask_pba_full_flow_post_snapshot_failure_remasks() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        // SAFETY: test IDT is never loaded; fake backends only.
        let proof = || unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // Quiet at the gate, but the post-unmask snapshot
        // reports a reserved bit past the 4 vectors: not a
        // valid PBA read-back, so the flow must fail closed,
        // re-mask the entry, and leave it unaccounted rather
        // than claim a verified IDT-bound entry.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0), Ok(1 << 4), Ok(0), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        assert!(matches!(
            session.program_and_unmask_entry_verified_pba_full_flow(
                &plan,
                proof(),
                &mut table_sink,
                &mut pba_sink,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Unmask was issued, then re-masked; no accounting,
        // and the session is not quarantined (the function
        // mask is still set), so the entry can be accounted
        // masked by explicit caller choice.
        assert!(table_sink.backend().unmask_offset.is_some());
        assert_eq!(table_sink.backend().dwords[7], 1);
        assert_eq!(session.accounted_entry_count(), 0);
        session.mask_entry(1, &mut table_sink).unwrap();
        assert_eq!(session.masked_entry_count(), 1);
        assert_eq!(session.idt_bound_entry_count(), 0);
    }

    #[test]
    fn msix_session_unmask_pba_full_flow_unverified_remask_escalates_and_quarantines() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        // The unmask itself verifies (first read-back 0), but
        // the re-mask after the failed post-unmask snapshot
        // is dropped device-side and vector control keeps
        // reading unmasked.
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), RemaskUnverifiedTable::new(0)).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // Quiet at the gate; post-unmask snapshot reports a
        // reserved bit past the 4 vectors, so it cannot be
        // captured and the flow must re-mask.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0), Ok(1 << 4)],
                reads: 0,
            },
        )
        .unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        // SAFETY: test IDT is never loaded; fake backends only.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        assert!(matches!(
            session.program_and_unmask_entry_verified_pba_full_flow(
                &plan,
                proof,
                &mut table_sink,
                &mut pba_sink,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MsixRemaskVerificationFailed)
        ));
        // Unaccounted and still unmasked device-side; the
        // session is quarantined, so the entry cannot be
        // accounted masked or programmed over.
        assert_eq!(session.accounted_entry_count(), 0);
        assert_eq!(table_sink.backend().dwords[7], 0);
        assert!(matches!(
            session.mask_entry(1, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(session.masked_entry_count(), 0);
        assert_eq!(session.idt_bound_entry_count(), 0);
    }

    #[test]
    fn msix_session_unmask_pba_full_flow_rejects_foreign_sink_before_writes() {
        let (function, config, plans) = msix_probe_fixture();
        let mut idt = Idt::new();
        assert!(idt.set_handler(0x41, 0xffff_8000_0000_1000, 0x08));
        // SAFETY: test IDT is never loaded; fake backends only.
        let proof = || unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x41) }.unwrap();
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let plan = MsixVectorPlan::new(&plans, 1, 0x41, 3).unwrap();
        // Same PBA window, wrong vector count: rejected before
        // any table write or PBA read.
        let mut mismatched =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 64, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        assert!(matches!(
            session.program_and_unmask_entry_verified_pba_full_flow(
                &plan,
                proof(),
                &mut table_sink,
                &mut mismatched,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(mismatched.backend().reads, 0);
        // Wrong-sized snapshot buffer with the correct sink:
        // likewise rejected before any write or read.
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut wrong = [0u64; 2];
        assert!(matches!(
            session.program_and_unmask_entry_verified_pba_full_flow(
                &plan,
                proof(),
                &mut table_sink,
                &mut pba_sink,
                &mut wrong,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert_eq!(session.accounted_entry_count(), 0);
    }

    /// IDT with handlers for the fixture's four vectors
    /// 0x41..=0x44, plus the matching per-entry plans in
    /// entry order.
    fn msix_idt_and_plans(plans: &VirtioMmioPlans) -> (Idt, [MsixVectorPlan; 4]) {
        let mut idt = Idt::new();
        for vector in 0x41..=0x44u8 {
            assert!(idt.set_handler(vector, 0xffff_8000_0000_1000, 0x08));
        }
        let vector_plans = [0u16, 1, 2, 3]
            .map(|index| MsixVectorPlan::new(plans, index, 0x41 + index as u8, 3).unwrap());
        (idt, vector_plans)
    }

    #[test]
    fn msix_session_idt_bound_enable_full_flow_composes_enable_entries_and_clear() {
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        // Any order is accepted; coverage is what matters.
        let shuffled = [
            vector_plans[2],
            vector_plans[0],
            vector_plans[3],
            vector_plans[1],
        ];
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        let mut minted = [0u8; 4];
        let mut minted_count = 0usize;
        let (clear, pre_clear, post_clear) = session
            .execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &shuffled,
                |vector| {
                    minted[minted_count] = vector;
                    minted_count += 1;
                    // SAFETY: test IDT is never loaded; fake
                    // backends only.
                    unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) }
                },
                &mut pre_out,
                &mut post_out,
            )
            .unwrap();
        // Proofs minted once per plan, in slice order.
        assert_eq!(minted, [0x43, 0x41, 0x44, 0x42]);
        // Exactly the masked enable then the clear, in order.
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(config_sink.writes[0], (0x86, 0xc003));
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
        assert_eq!(config_sink.control, 0x8003);
        // Every entry programmed and unmasked.
        for (index, plan) in vector_plans.iter().enumerate() {
            assert_eq!(
                table_sink.backend().dwords[index * 4],
                plan.message_address()
            );
            assert_eq!(
                table_sink.backend().dwords[index * 4 + 2],
                plan.message_data()
            );
            assert_eq!(table_sink.backend().dwords[index * 4 + 3], 0);
        }
        // Pre/post snapshot per entry plus the clear gate and
        // post-clear snapshot.
        assert_eq!(pba_sink.backend().reads, 10);
        assert_eq!(clear.masked_entry_count(), 0);
        assert_eq!(clear.idt_bound_entry_count(), 4);
        assert_eq!(clear.live_message_control(), 0xc003);
        assert_eq!(clear.readback_message_control(), 0x8003);
        assert_eq!(pre_clear.pending_count(), 0);
        assert_eq!(post_clear.pending_count(), 0);
        assert!(session.function_mask_cleared());
        assert_eq!(session.idt_bound_entry_count(), 4);
        assert_eq!(session.masked_entry_count(), 0);
        // The composition is spent: a second run is rejected
        // before any further write.
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &shuffled,
                |vector| unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(config_sink.write_count, 2);
    }

    #[test]
    fn msix_session_idt_bound_enable_full_flow_rejects_bad_inputs_before_enable() {
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        let calls = core::cell::Cell::new(0usize);
        let mut mint = |vector: u8| {
            calls.set(calls.get() + 1);
            // SAFETY: test IDT is never loaded; fake backends.
            unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) }
        };
        // Duplicate entry (3 missing): rejected with nothing
        // written or read and no proof minted.
        let duplicate = [
            vector_plans[0],
            vector_plans[1],
            vector_plans[2],
            vector_plans[2],
        ];
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &duplicate,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Short plan set: likewise.
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans[..3],
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Mismatched PBA sink and wrong-sized buffer with a
        // valid plan set: likewise, before the enable.
        let mut mismatched =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 64, FakeMsixPba::default()).unwrap();
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut mismatched,
                &vector_plans,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        let mut wrong = [0u64; 2];
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut mint,
                &mut wrong,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(config_sink.read_count, 0);
        assert_eq!(config_sink.write_count, 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert_eq!(mismatched.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert_eq!(session.accounted_entry_count(), 0);
        // The session is untouched: the corrected composition
        // still runs to completion.
        let (clear, _, _) = session
            .execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            )
            .unwrap();
        assert_eq!(calls.get(), 4);
        assert_eq!(clear.idt_bound_entry_count(), 4);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_idt_bound_enable_full_flow_entry_failure_leaves_manual_recovery() {
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Entry 0 quiet pre/post; entry 1's own pending bit
        // set at its gate, so its unmask is refused.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0), Ok(0), Ok(0b0010), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                // SAFETY: test IDT is never loaded; fakes only.
                |vector| unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Only the masked enable was written; the clear was
        // never attempted and the Function Mask stays set.
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(!session.function_mask_cleared());
        // Entry 0 accounted IDT-bound and unmasked; entry 1
        // programmed but masked and unaccounted; entries 2
        // and 3 untouched.
        assert_eq!(session.idt_bound_entry_count(), 1);
        assert_eq!(session.accounted_entry_count(), 1);
        assert_eq!(table_sink.backend().dwords[3], 0);
        assert_eq!(table_sink.backend().dwords[7], 1);
        assert_eq!(table_sink.backend().dwords[10], 0);
        assert_eq!(table_sink.backend().dwords[14], 0);
        // Manual recovery: account the rest masked, then the
        // ordinary clear succeeds on the same session.
        for index in [1u16, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        let clear = session
            .execute_function_mask_clear(&mut config_sink)
            .unwrap();
        assert_eq!(clear.idt_bound_entry_count(), 1);
        assert_eq!(clear.masked_entry_count(), 3);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_idt_bound_enable_full_flow_clear_gate_pending_retries_clear() {
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Quiet through every entry's pre/post snapshots (8
        // reads), then entry 0 pending at the clear gate; the
        // manual retry then sees a quiet gate and post-clear
        // snapshot.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [
                    Ok(0),
                    Ok(0),
                    Ok(0),
                    Ok(0),
                    Ok(0),
                    Ok(0),
                    Ok(0),
                    Ok(0),
                    Ok(0b0001),
                    Ok(0),
                    Ok(0),
                ],
                reads: 0,
            },
        )
        .unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                // SAFETY: test IDT is never loaded; fakes only.
                |vector| unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // All entries bound, but no clear write was issued.
        assert_eq!(session.idt_bound_entry_count(), 4);
        assert!(session.is_complete());
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(!session.function_mask_cleared());
        // Once quiet, the full clear flow retries on the same
        // complete session.
        let (clear, pre_clear, post_clear) = session
            .execute_function_mask_clear_full_flow(&mut config_sink, &mut pba_sink, &mut post_out)
            .unwrap();
        assert_eq!(clear.idt_bound_entry_count(), 4);
        assert_eq!(pre_clear.pending_count(), 0);
        assert_eq!(post_clear.pending_count(), 0);
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(config_sink.control, 0x8003);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_idt_bound_enable_full_flow_cf8_fails_closed_without_hardware() {
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        let calls = core::cell::Cell::new(0usize);
        // Valid composition over CF8: test builds perform no
        // port I/O, so the masked enable's first live re-read
        // fails closed before any proof is minted and before
        // any table or PBA access is issued.
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                |vector| {
                    calls.set(calls.get() + 1);
                    // SAFETY: test IDT is never loaded; fakes only.
                    unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) }
                },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert!(!session.function_mask_cleared());
        assert_eq!(session.accounted_entry_count(), 0);
        // The failed enable quarantines the session, as the
        // standalone CF8 masked enable does: no entry
        // programming and no composition retry through it.
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                // SAFETY: test IDT is never loaded; fakes only.
                |vector| unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
    }

    #[test]
    fn msix_session_idt_bound_enable_full_flow_cf8_rejects_bad_inputs_before_enable() {
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        let calls = core::cell::Cell::new(0usize);
        let mut mint = |vector: u8| {
            calls.set(calls.get() + 1);
            // SAFETY: test IDT is never loaded; fake backends.
            unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) }
        };
        // Duplicate entry (3 missing) and a wrong-sized
        // buffer: both rejected by the composition's
        // pre-enable validation, with nothing written or
        // read and no proof minted — building the CF8 sink
        // performs no port I/O.
        let duplicate = [
            vector_plans[0],
            vector_plans[1],
            vector_plans[2],
            vector_plans[2],
        ];
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &duplicate,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        let mut wrong = [0u64; 2];
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut mint,
                &mut wrong,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert_eq!(session.accounted_entry_count(), 0);
        // The session is untouched and the composition
        // retryable: the corrected call passes validation
        // and reaches the CF8 masked enable, which fails
        // closed without hardware.
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
    }

    #[test]
    fn msix_session_idt_bound_enable_full_flow_cf8_after_enable_leaves_session_usable() {
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        let calls = core::cell::Cell::new(0usize);
        // The composition is spent once the masked enable has
        // run: rejected on phase before any CF8 attempt, no
        // proof minted, nothing written or read, and the
        // programming session is not quarantined.
        assert!(matches!(
            session.execute_idt_bound_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                |vector| {
                    calls.set(calls.get() + 1);
                    // SAFETY: test IDT is never loaded; fakes only.
                    unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) }
                },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(session.masked_enable_verified());
        // Manual completion still works on the same session.
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        let clear = session
            .execute_function_mask_clear(&mut config_sink)
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 4);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_pba_gated_clear_cf8_gates_then_fails_closed_without_hardware() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        assert!(session.is_complete());
        // Entry 1 pending: the CF8-bound gated clear refuses
        // at the gate, before any config access, and does not
        // quarantine the session.
        let mut pending = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            FakeMsixPba {
                qword: 0b0010,
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated_cf8(&mut pending, &mut out),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(out, [0b0010]);
        assert_eq!(pending.backend().reads, 1);
        assert!(session.is_complete());
        assert!(!session.function_mask_cleared());
        // A mismatched PBA sink and a wrong-sized buffer are
        // refused before any read, session still usable.
        let mut mismatched =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 64, FakeMsixPba::default()).unwrap();
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated_cf8(&mut mismatched, &mut out),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(mismatched.backend().reads, 0);
        let mut quiet = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            FakeMsixPba {
                qword: 0,
                reads: 0,
            },
        )
        .unwrap();
        let mut wrong = [0u64; 2];
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated_cf8(&mut quiet, &mut wrong),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(quiet.backend().reads, 0);
        assert!(session.is_complete());
        // Quiet PBA: the gate passes and the clear executor's
        // first live re-read fails closed (test builds do no
        // port I/O), quarantining the session.
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated_cf8(&mut quiet, &mut out),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(out, [0]);
        assert_eq!(quiet.backend().reads, 1);
        assert!(!session.function_mask_cleared());
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated_cf8(&mut quiet, &mut out),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(quiet.backend().reads, 1);
    }

    #[test]
    fn msix_session_full_clear_flow_cf8_gates_then_fails_closed_without_hardware() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session(&function, &config, &plans);
        session
            .execute_masked_enable(&mut FakeMsixConfig::new(0x0003))
            .unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        assert!(session.is_complete());
        // Script: entry 1 pending at the gate, quiet on the
        // retry. The post-clear snapshot must never be
        // attempted here: the CF8 clear fails closed first.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0b0010), Ok(0), Ok(0b0100), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        // Pending at the gate: nothing attempted, session not
        // quarantined, still complete and retryable.
        assert!(matches!(
            session.execute_function_mask_clear_full_flow_cf8(&mut pba_sink, &mut out),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(out, [0b0010]);
        assert_eq!(pba_sink.backend().reads, 1);
        assert!(session.is_complete());
        assert!(!session.function_mask_cleared());
        // Quiet gate: the clear executor's first live re-read
        // fails closed (test builds do no port I/O) and
        // quarantines the session; only the pre-clear
        // snapshot was read, no post-clear snapshot and no
        // re-mask is claimed.
        assert!(matches!(
            session.execute_function_mask_clear_full_flow_cf8(&mut pba_sink, &mut out),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(out, [0]);
        assert_eq!(pba_sink.backend().reads, 2);
        assert!(!session.function_mask_cleared());
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert!(matches!(
            session.execute_function_mask_clear_full_flow_cf8(&mut pba_sink, &mut out),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(pba_sink.backend().reads, 2);
    }

    #[test]
    fn msix_session_clear_cf8_variants_premature_and_pre_enable_leave_session_usable() {
        let (function, config, plans) = msix_probe_fixture();
        let mut session = msix_session(&function, &config, &plans);
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut out = [0u64; 1];
        // Before the masked enable verifies, both CF8-bound
        // clear variants fail closed before any PBA read.
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated_cf8(&mut pba_sink, &mut out),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert!(matches!(
            session.execute_function_mask_clear_full_flow_cf8(&mut pba_sink, &mut out),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        // The session is untouched: enable and program
        // normally, then attempt both variants prematurely
        // (entry 3 unaccounted, PBA quiet).
        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        for index in [0u16, 1, 2] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        assert!(!session.is_complete());
        assert!(matches!(
            session.execute_function_mask_clear_pba_gated_cf8(&mut pba_sink, &mut out),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert!(matches!(
            session.execute_function_mask_clear_full_flow_cf8(&mut pba_sink, &mut out),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Each premature attempt read only its gate snapshot;
        // no clear was issued and the session stays usable.
        assert_eq!(pba_sink.backend().reads, 2);
        assert_eq!(out, [0]);
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(!session.function_mask_cleared());
        // Finish accounting; the same session now clears
        // through the generic path.
        session.mask_entry(3, &mut table_sink).unwrap();
        let clear = session
            .execute_function_mask_clear(&mut config_sink)
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 4);
        assert!(session.function_mask_cleared());
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
    }

    #[test]
    fn msix_session_masked_enable_full_flow_composes_enable_entries_and_clear() {
        let (function, config, plans) = msix_probe_fixture();
        let (_, vector_plans) = msix_idt_and_plans(&plans);
        // Any order is accepted; coverage is what matters.
        let shuffled = [
            vector_plans[2],
            vector_plans[0],
            vector_plans[3],
            vector_plans[1],
        ];
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Quiet at the clear gate; entries 0 and 2 pending in
        // the post-clear snapshot — masked entries pend
        // normally, so that is evidence, not an error.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0), Ok(0b0101)],
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        let (clear, pre_clear, post_clear) = session
            .execute_masked_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &shuffled,
                &mut out,
            )
            .unwrap();
        // Exactly the masked enable then the clear, in order.
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(config_sink.writes[0], (0x86, 0xc003));
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
        assert_eq!(config_sink.control, 0x8003);
        // Every entry programmed and still masked; nothing
        // was unmasked (no IDT proof exists in this flow).
        for (index, plan) in vector_plans.iter().enumerate() {
            assert_eq!(
                table_sink.backend().dwords[index * 4],
                plan.message_address()
            );
            assert_eq!(
                table_sink.backend().dwords[index * 4 + 2],
                plan.message_data()
            );
            assert_eq!(table_sink.backend().dwords[index * 4 + 3], 1);
        }
        assert_eq!(table_sink.backend().unmask_offset, None);
        // Only the clear gate and post-clear snapshots read
        // the PBA; there is no per-entry pending gate.
        assert_eq!(pba_sink.backend().reads, 2);
        assert_eq!(out, [0b0101]);
        assert_eq!(clear.masked_entry_count(), 4);
        assert_eq!(clear.idt_bound_entry_count(), 0);
        assert_eq!(clear.live_message_control(), 0xc003);
        assert_eq!(clear.readback_message_control(), 0x8003);
        assert_eq!(pre_clear.pending_count(), 0);
        assert_eq!(post_clear.pending_count(), 2);
        assert!(session.function_mask_cleared());
        assert_eq!(session.masked_entry_count(), 4);
        assert_eq!(session.idt_bound_entry_count(), 0);
        // The composition is spent: a second run is rejected
        // before any further write or read.
        assert!(matches!(
            session.execute_masked_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &shuffled,
                &mut out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(pba_sink.backend().reads, 2);
    }

    #[test]
    fn msix_session_masked_enable_full_flow_rejects_bad_inputs_before_enable() {
        let (function, config, plans) = msix_probe_fixture();
        let (_, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut out = [0u64; 1];
        // Duplicate entry (3 missing) and a short plan set:
        // rejected with nothing written or read.
        let duplicate = [
            vector_plans[0],
            vector_plans[1],
            vector_plans[2],
            vector_plans[2],
        ];
        for bad in [&duplicate[..], &vector_plans[..3]] {
            assert!(matches!(
                session.execute_masked_enable_full_flow(
                    &mut config_sink,
                    &mut table_sink,
                    &mut pba_sink,
                    bad,
                    &mut out,
                ),
                Err(ProbeError::MmioPlanRejected)
            ));
        }
        // Mismatched PBA sink and wrong-sized buffer with a
        // valid plan set: likewise, before the enable.
        let mut mismatched =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 64, FakeMsixPba::default()).unwrap();
        assert!(matches!(
            session.execute_masked_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut mismatched,
                &vector_plans,
                &mut out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        let mut wrong = [0u64; 2];
        assert!(matches!(
            session.execute_masked_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut wrong,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(config_sink.read_count, 0);
        assert_eq!(config_sink.write_count, 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert_eq!(mismatched.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert_eq!(session.accounted_entry_count(), 0);
        // The session is untouched: the corrected composition
        // still runs to completion.
        let (clear, _, _) = session
            .execute_masked_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut out,
            )
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 4);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_masked_enable_full_flow_entry_failure_leaves_manual_recovery() {
        // Table backend whose entry-1 message-data read-back
        // lies, so that entry's verified masked programming
        // fails after its masked-first writes. No real MMIO.
        struct LyingEntry1Table(FakeMsixTable);
        impl MsixWriteBackend for LyingEntry1Table {
            fn write_table_dword(&mut self, offset: u64, value: u32) -> Result<(), ProbeError> {
                self.0.write_table_dword(offset, value)
            }
            fn read_table_dword(&mut self, offset: u64) -> Result<u32, ProbeError> {
                let value = self.0.read_table_dword(offset)?;
                Ok(if offset == 16 + 8 { value ^ 1 } else { value })
            }
        }
        let (function, config, plans) = msix_probe_fixture();
        let (_, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink = MsixWindowSink::new(
            plans.msix_table.unwrap(),
            LyingEntry1Table(FakeMsixTable::default()),
        )
        .unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut out = [0u64; 1];
        assert!(matches!(
            session.execute_masked_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Only the masked enable was written; the clear was
        // never attempted, the Function Mask stays set, and
        // the PBA was never read.
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(!session.function_mask_cleared());
        assert_eq!(pba_sink.backend().reads, 0);
        // Entry 0 accounted masked; entry 1 programmed but
        // masked and unaccounted; entries 2 and 3 untouched.
        assert_eq!(session.masked_entry_count(), 1);
        assert_eq!(session.accounted_entry_count(), 1);
        assert_eq!(table_sink.backend().0.dwords[3], 1);
        assert_eq!(table_sink.backend().0.dwords[7], 1);
        assert_eq!(table_sink.backend().0.dwords[10], 0);
        assert_eq!(table_sink.backend().0.dwords[14], 0);
        // Manual recovery: account the rest masked, then the
        // ordinary clear succeeds on the same session.
        for index in [1u16, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        let clear = session
            .execute_function_mask_clear(&mut config_sink)
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 4);
        assert_eq!(clear.idt_bound_entry_count(), 0);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_masked_enable_full_flow_clear_gate_pending_retries_clear() {
        let (function, config, plans) = msix_probe_fixture();
        let (_, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Entry 0 pending at the clear gate; the manual retry
        // then sees a quiet gate and post-clear snapshot.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0b0001), Ok(0), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut out = [0u64; 1];
        assert!(matches!(
            session.execute_masked_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // All entries accounted masked, but no clear write
        // was issued and the session is not quarantined.
        assert_eq!(session.masked_entry_count(), 4);
        assert!(session.is_complete());
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(!session.function_mask_cleared());
        // Once quiet, the full clear flow retries on the same
        // complete session.
        let (clear, pre_clear, post_clear) = session
            .execute_function_mask_clear_full_flow(&mut config_sink, &mut pba_sink, &mut out)
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 4);
        assert_eq!(pre_clear.pending_count(), 0);
        assert_eq!(post_clear.pending_count(), 0);
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(config_sink.control, 0x8003);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_masked_enable_full_flow_cf8_fails_closed_without_hardware() {
        let (function, config, plans) = msix_probe_fixture();
        let (_, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut out = [0u64; 1];
        // Duplicate entry (3 missing) and a wrong-sized
        // buffer: both rejected by the composition's
        // pre-enable validation, with nothing written or
        // read — building the CF8 sink performs no port I/O.
        let duplicate = [
            vector_plans[0],
            vector_plans[1],
            vector_plans[2],
            vector_plans[2],
        ];
        assert!(matches!(
            session.execute_masked_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &duplicate,
                &mut out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        let mut wrong = [0u64; 2];
        assert!(matches!(
            session.execute_masked_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut wrong,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert_eq!(session.accounted_entry_count(), 0);
        // Valid composition over CF8: test builds perform no
        // port I/O, so the masked enable's first live re-read
        // fails closed before any table or PBA access.
        assert!(matches!(
            session.execute_masked_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut out,
            ),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert!(!session.function_mask_cleared());
        assert_eq!(session.accounted_entry_count(), 0);
        // The failed enable quarantines the session, as the
        // standalone CF8 masked enable does: no entry
        // programming and no composition retry through it.
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert!(matches!(
            session.execute_masked_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);

        // After a manual masked enable the composition is
        // spent: rejected on phase before any CF8 attempt,
        // nothing written or read, session not quarantined.
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        assert!(matches!(
            session.execute_masked_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &mut out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(session.masked_enable_verified());
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        let clear = session
            .execute_function_mask_clear(&mut config_sink)
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 4);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_mixed_enable_full_flow_composes_enable_entries_and_clear() {
        use MsixEntryTarget::{IdtBound, Masked};
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        // Any order is accepted; targets are parallel to the
        // plans: entries 2 and 1 deliver, 0 and 3 stay masked.
        let shuffled = [
            vector_plans[2],
            vector_plans[0],
            vector_plans[3],
            vector_plans[1],
        ];
        let targets = [IdtBound, Masked, Masked, IdtBound];
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        let mut minted = [0u8; 2];
        let mut minted_count = 0usize;
        let (clear, pre_clear, post_clear) = session
            .execute_mixed_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &shuffled,
                &targets,
                |vector| {
                    minted[minted_count] = vector;
                    minted_count += 1;
                    // SAFETY: test IDT is never loaded; fake
                    // backends only.
                    unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) }
                },
                &mut pre_out,
                &mut post_out,
            )
            .unwrap();
        // Proofs minted only for IDT-bound targets, in slice
        // order; masked targets mint nothing.
        assert_eq!(minted, [0x43, 0x42]);
        // Exactly the masked enable then the clear, in order.
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(config_sink.writes[0], (0x86, 0xc003));
        assert_eq!(config_sink.writes[1], (0x86, 0x8003));
        assert_eq!(config_sink.control, 0x8003);
        // Every entry programmed; only the IDT-bound entries
        // (1 and 2) unmasked, the masked ones (0 and 3) still
        // masked after the clear.
        for (index, plan) in vector_plans.iter().enumerate() {
            assert_eq!(
                table_sink.backend().dwords[index * 4],
                plan.message_address()
            );
            assert_eq!(
                table_sink.backend().dwords[index * 4 + 2],
                plan.message_data()
            );
            let expected_control = if index == 1 || index == 2 { 0 } else { 1 };
            assert_eq!(table_sink.backend().dwords[index * 4 + 3], expected_control);
        }
        // Pre/post snapshot per IDT-bound entry plus the clear
        // gate and post-clear snapshot; masked entries read
        // no PBA.
        assert_eq!(pba_sink.backend().reads, 6);
        assert_eq!(clear.masked_entry_count(), 2);
        assert_eq!(clear.idt_bound_entry_count(), 2);
        assert_eq!(clear.live_message_control(), 0xc003);
        assert_eq!(clear.readback_message_control(), 0x8003);
        assert_eq!(pre_clear.pending_count(), 0);
        assert_eq!(post_clear.pending_count(), 0);
        assert!(session.function_mask_cleared());
        assert_eq!(session.masked_entry_count(), 2);
        assert_eq!(session.idt_bound_entry_count(), 2);
        // The composition is spent: a second run is rejected
        // before any further write.
        assert!(matches!(
            session.execute_mixed_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &shuffled,
                &targets,
                |vector| unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(pba_sink.backend().reads, 6);
    }

    #[test]
    fn msix_session_mixed_enable_full_flow_rejects_bad_inputs_before_enable() {
        use MsixEntryTarget::{IdtBound, Masked};
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        let calls = core::cell::Cell::new(0usize);
        let mut mint = |vector: u8| {
            calls.set(calls.get() + 1);
            // SAFETY: test IDT is never loaded; fake backends.
            unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) }
        };
        // Target set not parallel to the plan set, and both
        // degenerate (non-mixed) target sets: rejected with
        // nothing written or read and no proof minted. The
        // degenerate bring-ups have their own compositions.
        for bad_targets in [
            &[IdtBound, Masked, Masked][..],
            &[Masked, Masked, Masked, Masked][..],
            &[IdtBound, IdtBound, IdtBound, IdtBound][..],
        ] {
            assert!(matches!(
                session.execute_mixed_enable_full_flow(
                    &mut config_sink,
                    &mut table_sink,
                    &mut pba_sink,
                    &vector_plans,
                    bad_targets,
                    &mut mint,
                    &mut pre_out,
                    &mut post_out,
                ),
                Err(ProbeError::MmioPlanRejected)
            ));
        }
        // Duplicate entry (3 missing) with a valid mixed
        // target set, and a wrong-sized buffer likewise.
        let duplicate = [
            vector_plans[0],
            vector_plans[1],
            vector_plans[2],
            vector_plans[2],
        ];
        let targets = [IdtBound, Masked, Masked, Masked];
        assert!(matches!(
            session.execute_mixed_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &duplicate,
                &targets,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        let mut wrong = [0u64; 2];
        assert!(matches!(
            session.execute_mixed_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &targets,
                &mut mint,
                &mut wrong,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(config_sink.read_count, 0);
        assert_eq!(config_sink.write_count, 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert_eq!(session.accounted_entry_count(), 0);
        // The session is untouched: the corrected composition
        // still runs to completion.
        let (clear, _, _) = session
            .execute_mixed_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &targets,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            )
            .unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(clear.masked_entry_count(), 3);
        assert_eq!(clear.idt_bound_entry_count(), 1);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_mixed_enable_full_flow_entry_failure_leaves_manual_recovery() {
        use MsixEntryTarget::{IdtBound, Masked};
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let targets = [Masked, IdtBound, Masked, IdtBound];
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Entry 1's own pending bit set at its pre-unmask
        // gate, so its unmask is refused; the manual recovery
        // below then sees quiet snapshots throughout (entry 1
        // retry pre/post, entry 3 pre/post, clear gate/post).
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0b0010), Ok(0), Ok(0), Ok(0), Ok(0), Ok(0), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        assert!(matches!(
            session.execute_mixed_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &targets,
                // SAFETY: test IDT is never loaded; fakes only.
                |vector| unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // Only the masked enable was written; the clear was
        // never attempted and the Function Mask stays set.
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(!session.function_mask_cleared());
        // Entry 0 accounted masked; entry 1 programmed but
        // masked and unaccounted; entries 2 and 3 untouched.
        assert_eq!(session.masked_entry_count(), 1);
        assert_eq!(session.idt_bound_entry_count(), 0);
        assert_eq!(session.accounted_entry_count(), 1);
        assert_eq!(table_sink.backend().dwords[3], 1);
        assert_eq!(table_sink.backend().dwords[7], 1);
        assert_eq!(table_sink.backend().dwords[10], 0);
        assert_eq!(table_sink.backend().dwords[14], 0);
        // Manual recovery to the same mixed end state: retry
        // entry 1's PBA full flow with a fresh proof, program
        // entry 2 masked, bind entry 3, then the full clear
        // flow succeeds on the same session.
        // SAFETY: test IDT is never loaded; fakes only.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x42) }.unwrap();
        session
            .program_and_unmask_entry_verified_pba_full_flow(
                &vector_plans[1],
                proof,
                &mut table_sink,
                &mut pba_sink,
                &mut pre_out,
                &mut post_out,
            )
            .unwrap();
        session
            .program_masked_entry_verified(&vector_plans[2], &mut table_sink)
            .unwrap();
        // SAFETY: test IDT is never loaded; fakes only.
        let proof = unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, 0x44) }.unwrap();
        session
            .program_and_unmask_entry_verified_pba_full_flow(
                &vector_plans[3],
                proof,
                &mut table_sink,
                &mut pba_sink,
                &mut pre_out,
                &mut post_out,
            )
            .unwrap();
        let (clear, pre_clear, post_clear) = session
            .execute_function_mask_clear_full_flow(&mut config_sink, &mut pba_sink, &mut post_out)
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 2);
        assert_eq!(clear.idt_bound_entry_count(), 2);
        assert_eq!(pre_clear.pending_count(), 0);
        assert_eq!(post_clear.pending_count(), 0);
        assert_eq!(table_sink.backend().dwords[3], 1);
        assert_eq!(table_sink.backend().dwords[7], 0);
        assert_eq!(table_sink.backend().dwords[11], 1);
        assert_eq!(table_sink.backend().dwords[15], 0);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_mixed_enable_full_flow_clear_gate_pending_retries_clear() {
        use MsixEntryTarget::{IdtBound, Masked};
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let targets = [IdtBound, Masked, Masked, Masked];
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        // Quiet through entry 0's pre/post snapshots, then
        // entry 0 pending at the clear gate; the manual retry
        // then sees a quiet gate and post-clear snapshot.
        let mut pba_sink = MsixPbaWindowSink::new(
            plans.msix_pba.unwrap(),
            4,
            ScriptedMsixPba {
                script: [Ok(0), Ok(0), Ok(0b0001), Ok(0), Ok(0)],
                reads: 0,
            },
        )
        .unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        assert!(matches!(
            session.execute_mixed_enable_full_flow(
                &mut config_sink,
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &targets,
                // SAFETY: test IDT is never loaded; fakes only.
                |vector| unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) },
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        // All entries accounted with their targets, but no
        // clear write was issued and the session is not
        // quarantined.
        assert_eq!(session.masked_entry_count(), 3);
        assert_eq!(session.idt_bound_entry_count(), 1);
        assert!(session.is_complete());
        assert_eq!(config_sink.write_count, 1);
        assert_eq!(config_sink.control, 0xc003);
        assert!(!session.function_mask_cleared());
        // Once quiet, the full clear flow retries on the same
        // complete session.
        let (clear, pre_clear, post_clear) = session
            .execute_function_mask_clear_full_flow(&mut config_sink, &mut pba_sink, &mut post_out)
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 3);
        assert_eq!(clear.idt_bound_entry_count(), 1);
        assert_eq!(pre_clear.pending_count(), 0);
        assert_eq!(post_clear.pending_count(), 0);
        assert_eq!(config_sink.write_count, 2);
        assert_eq!(config_sink.control, 0x8003);
        assert!(session.function_mask_cleared());
    }

    #[test]
    fn msix_session_mixed_enable_full_flow_cf8_fails_closed_without_hardware() {
        use MsixEntryTarget::{IdtBound, Masked};
        let (function, config, plans) = msix_probe_fixture();
        let (idt, vector_plans) = msix_idt_and_plans(&plans);
        let targets = [IdtBound, Masked, Masked, Masked];
        let mut session = msix_session(&function, &config, &plans);
        let mut table_sink =
            MsixWindowSink::new(plans.msix_table.unwrap(), FakeMsixTable::default()).unwrap();
        let mut pba_sink =
            MsixPbaWindowSink::new(plans.msix_pba.unwrap(), 4, FakeMsixPba::default()).unwrap();
        let mut pre_out = [0u64; 1];
        let mut post_out = [0u64; 1];
        let calls = core::cell::Cell::new(0usize);
        let mut mint = |vector: u8| {
            calls.set(calls.get() + 1);
            // SAFETY: test IDT is never loaded; fakes only.
            unsafe { MsixIdtVectorProof::assume_handler_loaded(&idt, vector) }
        };
        // Degenerate target set and duplicate entry (3
        // missing): both rejected by the composition's
        // pre-enable validation, with nothing written or read
        // and no proof minted — building the CF8 sink
        // performs no port I/O.
        assert!(matches!(
            session.execute_mixed_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &[Masked, Masked, Masked, Masked],
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        let duplicate = [
            vector_plans[0],
            vector_plans[1],
            vector_plans[2],
            vector_plans[2],
        ];
        assert!(matches!(
            session.execute_mixed_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &duplicate,
                &targets,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::MmioPlanRejected)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert_eq!(session.accounted_entry_count(), 0);
        // Valid composition over CF8: test builds perform no
        // port I/O, so the masked enable's first live re-read
        // fails closed before any proof is minted and before
        // any table or PBA access is issued.
        assert!(matches!(
            session.execute_mixed_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &targets,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::ConfigAccessFailed)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(!session.masked_enable_verified());
        assert!(!session.function_mask_cleared());
        assert_eq!(session.accounted_entry_count(), 0);
        // The failed enable quarantines the session, as the
        // standalone CF8 masked enable does: no entry
        // programming and no composition retry through it.
        assert!(matches!(
            session.mask_entry(0, &mut table_sink),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert!(matches!(
            session.execute_mixed_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &targets,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);

        // After a manual masked enable the composition is
        // spent: rejected on phase before any CF8 attempt,
        // nothing written or read, no proof minted, session
        // not quarantined.
        let mut session = msix_session(&function, &config, &plans);
        let mut config_sink = FakeMsixConfig::new(0x0003);
        session.execute_masked_enable(&mut config_sink).unwrap();
        assert!(matches!(
            session.execute_mixed_enable_full_flow_cf8(
                &mut table_sink,
                &mut pba_sink,
                &vector_plans,
                &targets,
                &mut mint,
                &mut pre_out,
                &mut post_out,
            ),
            Err(ProbeError::UnsupportedTransport)
        ));
        assert_eq!(calls.get(), 0);
        assert_eq!(table_sink.backend().writes, 0);
        assert_eq!(pba_sink.backend().reads, 0);
        assert!(session.masked_enable_verified());
        for index in [0u16, 1, 2, 3] {
            session.mask_entry(index, &mut table_sink).unwrap();
        }
        let clear = session
            .execute_function_mask_clear(&mut config_sink)
            .unwrap();
        assert_eq!(clear.masked_entry_count(), 4);
        assert!(session.function_mask_cleared());
    }
}
