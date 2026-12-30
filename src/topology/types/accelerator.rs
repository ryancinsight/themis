//! Custom accelerator (FPGA, DSP, ASIC) topology structural types.

use core::num::{NonZeroU32, NonZeroU64};

use crate::law::MemoryTier;

/// Provider-supplied properties for FPGAs, DSPs, and custom AI ASICs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CustomAcceleratorProperties {
    /// Coarse compute-unit or tile count (`None` when unreported).
    pub compute_units: Option<NonZeroU32>,
    /// On-chip SRAM/BRAM capacity in bytes (budgeted tier `Sram`; `None` when
    /// unreported).
    pub on_chip_sram_bytes: Option<NonZeroU64>,
    /// Primary memory tier attached to the accelerator.
    pub memory_tier: MemoryTier,
    /// Primary memory capacity in bytes (`None` when unreported).
    pub memory_bytes: Option<NonZeroU64>,
}
