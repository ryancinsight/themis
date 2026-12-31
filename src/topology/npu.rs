//! NPU topology query types.

use core::num::{NonZeroU32, NonZeroU64};

use super::types::NpuDeviceProperties;
use crate::law::{LocalityDomainId, MemoryTier, NumaNodeId, TopologyEpoch};

/// NPU device topology snapshot.
///
/// Provider-fed: themis stays stateless law, so there is no `detect()` here.
/// Backends construct this via [`NpuTopology::from_provider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpuTopology {
    epoch: TopologyEpoch,
    properties: NpuDeviceProperties,
    numa_node: NumaNodeId,
    locality_domain: LocalityDomainId,
}

impl NpuTopology {
    /// Construct a snapshot from provider-reported NPU properties.
    #[must_use]
    pub const fn from_provider(properties: NpuDeviceProperties) -> Self {
        Self {
            epoch: TopologyEpoch::INITIAL,
            properties,
            numa_node: NumaNodeId::INVALID,
            locality_domain: LocalityDomainId::INVALID,
        }
    }

    /// Attach the nearest host NUMA node reported by the OS or driver.
    #[must_use]
    pub const fn with_numa_node(mut self, node: NumaNodeId) -> Self {
        self.numa_node = if node.is_valid() {
            node
        } else {
            NumaNodeId::INVALID
        };
        self
    }

    /// Attach the coarse locality domain reported by the OS or driver.
    #[must_use]
    pub const fn with_locality_domain(mut self, domain: LocalityDomainId) -> Self {
        self.locality_domain = if domain.is_valid() {
            domain
        } else {
            LocalityDomainId::INVALID
        };
        self
    }

    /// Snapshot epoch.
    #[must_use]
    #[inline]
    pub const fn epoch(&self) -> TopologyEpoch {
        self.epoch
    }

    /// Neural/AI engine core count, when reported.
    #[must_use]
    #[inline]
    pub const fn compute_cores(&self) -> Option<NonZeroU32> {
        self.properties.compute_cores
    }

    /// Native matrix tile width in elements, when reported.
    #[must_use]
    #[inline]
    pub const fn matrix_tile_width(&self) -> Option<NonZeroU32> {
        self.properties.matrix_tile_width
    }

    /// On-chip SRAM/scratchpad capacity in bytes (budgeted `Sram` tier), when
    /// reported.
    #[must_use]
    #[inline]
    pub const fn on_chip_sram_bytes(&self) -> Option<NonZeroU64> {
        self.properties.on_chip_sram_bytes
    }

    /// Primary memory tier visible to the NPU.
    #[must_use]
    #[inline]
    pub const fn memory_tier(&self) -> MemoryTier {
        self.properties.memory_tier
    }

    /// Primary memory capacity in bytes, when reported.
    #[must_use]
    #[inline]
    pub const fn memory_bytes(&self) -> Option<NonZeroU64> {
        self.properties.memory_bytes
    }

    /// Nearest host NUMA node, when reported.
    #[must_use]
    #[inline]
    pub const fn numa_node(&self) -> Option<NumaNodeId> {
        if self.numa_node.is_valid() {
            Some(self.numa_node)
        } else {
            None
        }
    }

    /// Coarse locality domain, when reported.
    #[must_use]
    #[inline]
    pub const fn locality_domain(&self) -> Option<LocalityDomainId> {
        if self.locality_domain.is_valid() {
            Some(self.locality_domain)
        } else {
            None
        }
    }
}
