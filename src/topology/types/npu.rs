//! NPU topology structural types.

use core::num::{NonZeroU32, NonZeroU64};

use crate::law::MemoryTier;

/// Provider-supplied NPU device properties for [`crate::NpuTopology::from_provider`].
///
/// Unreported capacities are `None`, matching [`crate::GpuDeviceProperties`]
/// so no consumer can mistake a sentinel zero for measured hardware capacity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpuDeviceProperties {
    /// Neural/AI engine core count (`None` when unreported).
    pub compute_cores: Option<NonZeroU32>,
    /// Native matrix tile width in elements (`None` when unreported).
    pub matrix_tile_width: Option<NonZeroU32>,
    /// On-chip SRAM/scratchpad capacity in bytes (budgeted tier `Sram`; `None`
    /// when unreported).
    pub on_chip_sram_bytes: Option<NonZeroU64>,
    /// Primary memory tier visible to the NPU (`Unified`, `Dram`, `Hbm`, or
    /// `Device`).
    pub memory_tier: MemoryTier,
    /// Primary memory capacity in bytes (`None` when unreported).
    pub memory_bytes: Option<NonZeroU64>,
}
