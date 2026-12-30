//! TPU topology query types.

use core::num::{NonZeroU32, NonZeroU64};

use super::types::TpuDeviceProperties;
use crate::law::{LocalityDomainId, NumaNodeId, TopologyEpoch};

/// TPU device topology snapshot.
///
/// Provider-fed: themis stays stateless law, so there is no `detect()` here.
/// TPU backends construct this from PJRT or runtime-reported device
/// attributes via [`TpuTopology::from_provider`]. Unreported fields are zero,
/// never inferred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TpuTopology {
    epoch: TopologyEpoch,
    properties: TpuDeviceProperties,
    numa_node: Option<NumaNodeId>,
    locality_domain: Option<LocalityDomainId>,
}

impl TpuTopology {
    /// Construct a snapshot from provider-reported TPU properties.
    #[must_use]
    pub const fn from_provider(properties: TpuDeviceProperties) -> Self {
        Self {
            epoch: TopologyEpoch::INITIAL,
            properties,
            numa_node: None,
            locality_domain: None,
        }
    }

    /// Attach the nearest host NUMA node reported by the OS or driver.
    #[must_use]
    pub const fn with_numa_node(mut self, node: NumaNodeId) -> Self {
        self.numa_node = if node.is_valid() { Some(node) } else { None };
        self
    }

    /// Attach the coarse locality domain reported by the OS or driver.
    #[must_use]
    pub const fn with_locality_domain(mut self, domain: LocalityDomainId) -> Self {
        self.locality_domain = if domain.is_valid() {
            Some(domain)
        } else {
            None
        };
        self
    }

    /// Nearest host NUMA node, when reported.
    #[must_use]
    #[inline]
    pub const fn numa_node(&self) -> Option<NumaNodeId> {
        self.numa_node
    }

    /// Coarse locality domain, when reported.
    #[must_use]
    #[inline]
    pub const fn locality_domain(&self) -> Option<LocalityDomainId> {
        self.locality_domain
    }

    /// Snapshot epoch.
    #[must_use]
    #[inline]
    pub const fn epoch(&self) -> TopologyEpoch {
        self.epoch
    }

    /// TPU core count.
    #[must_use]
    #[inline]
    pub const fn core_count(&self) -> u32 {
        self.properties.core_count
    }

    /// TPU core count as `Option<NonZeroU32>` (`None` when unreported/zero).
    #[must_use]
    #[inline]
    pub const fn core_count_nonzero(&self) -> Option<NonZeroU32> {
        NonZeroU32::new(self.properties.core_count)
    }

    /// HBM capacity per TPU core in bytes.
    #[must_use]
    #[inline]
    pub const fn hbm_bytes_per_core(&self) -> u64 {
        self.properties.hbm_bytes_per_core
    }

    /// HBM capacity per TPU core as `Option<NonZeroU64>` (`None` when unreported/zero).
    #[must_use]
    #[inline]
    pub const fn hbm_bytes_per_core_nonzero(&self) -> Option<NonZeroU64> {
        NonZeroU64::new(self.properties.hbm_bytes_per_core)
    }

    /// Total provider-reported HBM capacity in bytes.
    ///
    /// Uses saturating arithmetic so malformed provider input cannot wrap the
    /// capacity value.
    #[must_use]
    #[inline]
    pub const fn total_hbm_bytes(&self) -> u64 {
        self.properties
            .hbm_bytes_per_core
            .saturating_mul(self.properties.core_count as u64)
    }
}
