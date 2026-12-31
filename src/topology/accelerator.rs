//! Unified accelerator topology snapshots across CPU, GPU, TPU, NPU, and
//! custom accelerators (FPGA, DSP, AI ASIC).

use core::num::{NonZeroU32, NonZeroU64};

use super::types::CustomAcceleratorProperties;
use super::{CpuTopology, GpuTopology, NpuTopology, TpuTopology};
use crate::law::{LocalityDomainId, MemoryTier, NumaNodeId, TopologyEpoch};

/// Topology snapshot for FPGAs, DSPs, and custom AI ASICs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomAcceleratorTopology {
    epoch: TopologyEpoch,
    properties: CustomAcceleratorProperties,
    numa_node: NumaNodeId,
    locality_domain: LocalityDomainId,
}

impl CustomAcceleratorTopology {
    /// Construct a snapshot from provider-reported properties.
    #[must_use]
    pub const fn from_provider(properties: CustomAcceleratorProperties) -> Self {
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

    /// Compute-unit count, when reported.
    #[must_use]
    #[inline]
    pub const fn compute_units(&self) -> Option<NonZeroU32> {
        self.properties.compute_units
    }

    /// On-chip SRAM/BRAM capacity in bytes, when reported.
    #[must_use]
    #[inline]
    pub const fn on_chip_sram_bytes(&self) -> Option<NonZeroU64> {
        self.properties.on_chip_sram_bytes
    }

    /// Primary memory tier attached to the accelerator.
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

/// Architecture-neutral topology snapshot spanning every compute class.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcceleratorTopology {
    /// Host CPU NUMA, cache, core, and efficiency-class topology.
    Cpu(CpuTopology),
    /// GPU compute-unit, warp, register, shared-memory, and global-memory topology.
    Gpu(GpuTopology),
    /// TPU core and HBM topology.
    Tpu(TpuTopology),
    /// NPU core, tile, SRAM, and memory topology.
    Npu(NpuTopology),
    /// Custom accelerator (FPGA, DSP, ASIC) topology.
    Custom(CustomAcceleratorTopology),
}

impl AcceleratorTopology {
    /// Snapshot epoch.
    #[must_use]
    pub const fn epoch(&self) -> TopologyEpoch {
        match self {
            Self::Cpu(topo) => topo.epoch(),
            Self::Gpu(topo) => topo.epoch(),
            Self::Tpu(topo) => topo.epoch(),
            Self::Npu(topo) => topo.epoch(),
            Self::Custom(topo) => topo.epoch(),
        }
    }

    /// Primary memory tier of the device.
    #[must_use]
    pub const fn memory_tier(&self) -> MemoryTier {
        match self {
            Self::Cpu(_) => MemoryTier::Dram,
            Self::Gpu(topo) => topo.memory_tier(),
            Self::Tpu(_) => MemoryTier::Hbm,
            Self::Npu(topo) => topo.memory_tier(),
            Self::Custom(topo) => topo.memory_tier(),
        }
    }

    /// Primary memory capacity in bytes, when reported.
    #[must_use]
    pub const fn memory_bytes(&self) -> Option<u64> {
        match self {
            Self::Cpu(_) => None,
            Self::Gpu(topo) => match topo.memory_bytes() {
                Some(bytes) => Some(bytes.get()),
                None => None,
            },
            Self::Tpu(topo) => {
                let total = topo.total_hbm_bytes();
                if total > 0 {
                    Some(total)
                } else {
                    None
                }
            }
            Self::Npu(topo) => match topo.memory_bytes() {
                Some(bytes) => Some(bytes.get()),
                None => None,
            },
            Self::Custom(topo) => match topo.memory_bytes() {
                Some(bytes) => Some(bytes.get()),
                None => None,
            },
        }
    }

    /// On-chip SRAM/scratchpad capacity in bytes, when reported.
    #[must_use]
    pub const fn on_chip_sram_bytes(&self) -> Option<u64> {
        match self {
            Self::Cpu(_) | Self::Gpu(_) | Self::Tpu(_) => None,
            Self::Npu(topo) => match topo.on_chip_sram_bytes() {
                Some(bytes) => Some(bytes.get()),
                None => None,
            },
            Self::Custom(topo) => match topo.on_chip_sram_bytes() {
                Some(bytes) => Some(bytes.get()),
                None => None,
            },
        }
    }

    /// Nearest host NUMA node attached to this device, when reported.
    #[must_use]
    pub const fn numa_node(&self) -> Option<NumaNodeId> {
        match self {
            Self::Cpu(_) => None,
            Self::Gpu(topo) => topo.numa_node(),
            Self::Tpu(topo) => topo.numa_node(),
            Self::Npu(topo) => topo.numa_node(),
            Self::Custom(topo) => topo.numa_node(),
        }
    }

    /// Coarse locality domain attached to this device, when reported.
    #[must_use]
    pub const fn locality_domain(&self) -> Option<LocalityDomainId> {
        match self {
            Self::Cpu(_) => None,
            Self::Gpu(topo) => topo.locality_domain(),
            Self::Tpu(topo) => topo.locality_domain(),
            Self::Npu(topo) => topo.locality_domain(),
            Self::Custom(topo) => topo.locality_domain(),
        }
    }

    /// Borrow as [`CpuTopology`] when this variant is [`Self::Cpu`].
    #[must_use]
    pub const fn as_cpu(&self) -> Option<&CpuTopology> {
        match self {
            Self::Cpu(topo) => Some(topo),
            _ => None,
        }
    }

    /// Borrow as [`GpuTopology`] when this variant is [`Self::Gpu`].
    #[must_use]
    pub const fn as_gpu(&self) -> Option<&GpuTopology> {
        match self {
            Self::Gpu(topo) => Some(topo),
            _ => None,
        }
    }

    /// Borrow as [`TpuTopology`] when this variant is [`Self::Tpu`].
    #[must_use]
    pub const fn as_tpu(&self) -> Option<&TpuTopology> {
        match self {
            Self::Tpu(topo) => Some(topo),
            _ => None,
        }
    }

    /// Borrow as [`NpuTopology`] when this variant is [`Self::Npu`].
    #[must_use]
    pub const fn as_npu(&self) -> Option<&NpuTopology> {
        match self {
            Self::Npu(topo) => Some(topo),
            _ => None,
        }
    }

    /// Borrow as [`CustomAcceleratorTopology`] when this variant is
    /// [`Self::Custom`].
    #[must_use]
    pub const fn as_custom(&self) -> Option<&CustomAcceleratorTopology> {
        match self {
            Self::Custom(topo) => Some(topo),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::types::{GpuDeviceProperties, NpuDeviceProperties, TpuDeviceProperties};

    #[test]
    fn accelerator_snapshot_layouts_stay_compact() {
        use core::mem::size_of;
        assert!(size_of::<TpuTopology>() <= 32);
        assert!(size_of::<CustomAcceleratorTopology>() <= 40);
        assert!(size_of::<NpuTopology>() <= 48);
        assert!(size_of::<GpuTopology>() <= 64);
        assert!(size_of::<CpuTopology>() <= 88);
        assert!(size_of::<AcceleratorTopology>() <= 96);
    }

    #[test]
    fn accelerator_topology_wraps_all_classes_and_locality() {
        let node = NumaNodeId::new(1);
        let domain = LocalityDomainId::new(3);

        let gpu = GpuTopology::from_provider(GpuDeviceProperties {
            compute_units: NonZeroU32::new(64),
            warp_width: NonZeroU32::new(32),
            max_threads_per_unit: NonZeroU32::new(1536),
            registers_per_unit: NonZeroU32::new(65536),
            shared_mem_per_unit_bytes: core::num::NonZeroUsize::new(102_400),
            l2_bytes: None,
            memory_tier: MemoryTier::Gddr,
            memory_bytes: NonZeroU64::new(24_000),
        })
        .with_numa_node(node)
        .with_locality_domain(domain);
        let graphics = AcceleratorTopology::Gpu(gpu);
        assert_eq!(graphics.memory_tier(), MemoryTier::Gddr);
        assert_eq!(graphics.memory_bytes(), Some(24_000));
        assert_eq!(graphics.numa_node(), Some(node));
        assert_eq!(graphics.locality_domain(), Some(domain));
        assert!(graphics.as_gpu().is_some());

        let tpu = TpuTopology::from_provider(TpuDeviceProperties {
            core_count: 4,
            hbm_bytes_per_core: 16_000,
        })
        .with_numa_node(NumaNodeId::ZERO);
        assert_eq!(tpu.core_count_nonzero(), NonZeroU32::new(4));
        assert_eq!(tpu.hbm_bytes_per_core_nonzero(), NonZeroU64::new(16_000));
        let tensor = AcceleratorTopology::Tpu(tpu);
        assert_eq!(tensor.memory_tier(), MemoryTier::Hbm);
        assert_eq!(tensor.memory_bytes(), Some(64_000));
        assert_eq!(tensor.numa_node(), Some(NumaNodeId::ZERO));

        let empty_tpu = TpuTopology::from_provider(TpuDeviceProperties {
            core_count: 0,
            hbm_bytes_per_core: 0,
        });
        assert_eq!(empty_tpu.core_count_nonzero(), None);
        assert_eq!(empty_tpu.hbm_bytes_per_core_nonzero(), None);
        assert_eq!(AcceleratorTopology::Tpu(empty_tpu).memory_bytes(), None);

        let npu = NpuTopology::from_provider(NpuDeviceProperties {
            compute_cores: NonZeroU32::new(16),
            matrix_tile_width: NonZeroU32::new(64),
            on_chip_sram_bytes: NonZeroU64::new(32 * 1024 * 1024),
            memory_tier: MemoryTier::Unified,
            memory_bytes: None,
        });
        let neural = AcceleratorTopology::Npu(npu);
        assert_eq!(neural.memory_tier(), MemoryTier::Unified);
        assert_eq!(neural.on_chip_sram_bytes(), Some(32 * 1024 * 1024));
        assert!(neural.as_npu().is_some());

        let custom = CustomAcceleratorTopology::from_provider(CustomAcceleratorProperties {
            compute_units: NonZeroU32::new(8),
            on_chip_sram_bytes: NonZeroU64::new(64 * 1024 * 1024),
            memory_tier: MemoryTier::Cxl,
            memory_bytes: NonZeroU64::new(128 * 1024 * 1024),
        });
        let wrapped_custom = AcceleratorTopology::Custom(custom);
        assert_eq!(wrapped_custom.memory_tier(), MemoryTier::Cxl);
        assert_eq!(wrapped_custom.memory_bytes(), Some(128 * 1024 * 1024));
        assert_eq!(wrapped_custom.on_chip_sram_bytes(), Some(64 * 1024 * 1024));
        assert!(wrapped_custom.as_custom().is_some());
    }
}
