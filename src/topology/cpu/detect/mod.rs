//! Platform CPU topology detection.

#[cfg(all(feature = "std", target_os = "linux"))]
mod linux;
#[cfg(all(feature = "std", any(windows, test)))]
pub(super) mod windows;

#[cfg(not(any(
    all(feature = "std", target_os = "linux"),
    all(feature = "std", windows)
)))]
use super::logical_processor_count;
use super::CpuTopology;

#[cfg(all(feature = "std", any(target_os = "linux", windows, test)))]
pub(super) struct ProcessorClaimSet {
    claimed: [u64; crate::topology::MAX_PROCESSOR_ID / 64],
}

#[cfg(all(feature = "std", any(target_os = "linux", windows, test)))]
impl ProcessorClaimSet {
    pub(super) fn new() -> Self {
        Self {
            claimed: [0u64; crate::topology::MAX_PROCESSOR_ID / 64],
        }
    }

    pub(super) fn retain_unclaimed(&mut self, processors: &mut Vec<u32>) {
        processors.retain(|&processor| {
            let Ok(idx) = usize::try_from(processor) else {
                return false;
            };
            let Some(word) = self.claimed.get_mut(idx / 64) else {
                return false;
            };
            let bit = 1u64 << (idx % 64);
            if *word & bit != 0 {
                return false;
            }
            *word |= bit;
            true
        });
    }
}

impl CpuTopology {
    /// Detects the CPU topology from the platform.
    #[must_use]
    pub fn detect() -> Option<Self> {
        #[cfg(all(feature = "std", target_os = "linux"))]
        {
            linux::detect()
        }

        #[cfg(all(feature = "std", windows))]
        {
            windows::detect()
        }

        #[cfg(not(any(
            all(feature = "std", target_os = "linux"),
            all(feature = "std", windows)
        )))]
        {
            Some(Self::single_node(logical_processor_count()))
        }
    }
}
