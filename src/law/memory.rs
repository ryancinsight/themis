//! Memory locality tiers.

/// Memory tier classification.
///
/// Host-allocatable tiers (`Dram`, `Unified`, `Hbm`, `Gddr`, `Cxl`,
/// `HostPinned`, `Device`, `Persistent`) are valid allocation targets for
/// allocators such as mnemosyne. The device-side tiers `Registers`,
/// `SharedMem`, and `Sram` are **budgeted, non-host-allocatable** (atlas ADR
/// 0002): GPU compilers assign registers, kernels declare shared memory at
/// launch, and NPU/TPU/FPGA compilers manage on-chip SRAM scratchpads, so
/// these variants exist purely as the typed vocabulary for capacity queries
/// and resource budgets — never as allocation requests.
/// [`MemoryTier::is_host_allocatable`] encodes the distinction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MemoryTier {
    /// Standard host DRAM.
    #[default]
    Dram,
    /// High-bandwidth memory (host- or device-attached HBM stacks).
    Hbm,
    /// Device-attached GDDR memory (discrete-GPU global memory that is not
    /// HBM; distinct bandwidth/latency law from `Hbm`).
    Gddr,
    /// Page-locked (pinned) host memory for DMA staging transfers.
    HostPinned,
    /// Device-local memory of an unspecified technology.
    Device,
    /// Persistent memory.
    Persistent,
    /// GPU register file capacity (budgeted; compiler-assigned, never
    /// host-allocated).
    Registers,
    /// GPU shared/local memory per compute unit (budgeted; declared at
    /// kernel launch, never host-allocated).
    SharedMem,
    /// Coherent unified memory shared across host CPU, integrated GPU, and
    /// on-die NPU (e.g. Apple Silicon, APUs, Grace-Hopper).
    Unified,
    /// CXL-attached pooled or expanded memory.
    Cxl,
    /// On-chip SRAM/VMEM/BRAM scratchpad on NPUs, TPUs, FPGAs, and dataflow
    /// ASICs (budgeted; compiler-managed, never host-allocated).
    Sram,
}

impl MemoryTier {
    /// Returns true when the tier is a valid host-side allocation target.
    ///
    /// `Registers`, `SharedMem`, and `Sram` return false: they are
    /// budget/capacity vocabulary for occupancy and tile planning, not
    /// allocatable address space.
    #[must_use]
    #[inline]
    pub const fn is_host_allocatable(self) -> bool {
        !matches!(self, Self::Registers | Self::SharedMem | Self::Sram)
    }

    /// Returns true when the tier is budgeted-only (not host-allocatable).
    #[must_use]
    #[inline]
    pub const fn is_budgeted_only(self) -> bool {
        !self.is_host_allocatable()
    }
}
