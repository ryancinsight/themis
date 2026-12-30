//! Placement law unit tests.

use super::{
    LocalityDomainId, MemoryTier, NumaBucketIndex, NumaNodeId, PlacementHint, TopologyEpoch,
    WorkerId,
};

#[test]
fn typed_ids_preserve_values() {
    assert_eq!(NumaNodeId::new(7).get(), 7);
    assert_eq!(NumaNodeId::new(7).index(), 7);
    assert_eq!(NumaNodeId::new(19).bucket_index::<16>().index(), 3);
    assert_eq!(
        NumaNodeId::new(19)
            .bucket_index::<16>()
            .wrapping_add(15)
            .index(),
        2
    );
    assert_eq!(WorkerId::new(3).get(), 3);
    assert_eq!(WorkerId::new(3).index(), 3);
    assert_eq!(LocalityDomainId::new(11).get(), 11);
    assert_eq!(TopologyEpoch::new(19).get(), 19);
    assert_eq!(TopologyEpoch::new(19).next().get(), 20);
    assert_eq!(TopologyEpoch::new(u64::MAX).next().get(), 0);
    assert!(NumaNodeId::new(7).is_valid());
    assert!(!NumaNodeId::INVALID.is_valid());
    assert!(WorkerId::new(3).is_valid());
    assert!(!WorkerId::INVALID.is_valid());
    assert!(LocalityDomainId::new(11).is_valid());
    assert!(!LocalityDomainId::INVALID.is_valid());
}

#[test]
fn default_placement_is_current_dram() {
    assert_eq!(PlacementHint::default(), PlacementHint::Current);
    assert_eq!(MemoryTier::default(), MemoryTier::Dram);
}

#[test]
fn memory_tier_classifies_allocatable_and_budgeted_tiers() {
    assert!(MemoryTier::Dram.is_host_allocatable());
    assert!(MemoryTier::Unified.is_host_allocatable());
    assert!(MemoryTier::Hbm.is_host_allocatable());
    assert!(MemoryTier::Gddr.is_host_allocatable());
    assert!(MemoryTier::Cxl.is_host_allocatable());
    assert!(MemoryTier::HostPinned.is_host_allocatable());
    assert!(MemoryTier::Device.is_host_allocatable());
    assert!(MemoryTier::Persistent.is_host_allocatable());

    assert!(!MemoryTier::Registers.is_host_allocatable());
    assert!(!MemoryTier::SharedMem.is_host_allocatable());
    assert!(!MemoryTier::Sram.is_host_allocatable());
    assert!(MemoryTier::Sram.is_budgeted_only());
}

#[test]
fn interconnect_distances_are_ordered_by_cost() {
    use super::{InterconnectDistance, PeerInterconnect};

    assert_eq!(
        InterconnectDistance::SAME_DEVICE.kind,
        PeerInterconnect::SameDevice
    );
    const {
        assert!(
            InterconnectDistance::SAME_DEVICE.relative_cost
                < InterconnectDistance::UNIFIED_COHERENT.relative_cost
        );
    }
    assert!(
        InterconnectDistance::UNIFIED_COHERENT.relative_cost
            < InterconnectDistance::direct_peer(1).relative_cost
    );
    assert!(
        InterconnectDistance::direct_peer(1).relative_cost
            < InterconnectDistance::pcie_host_staged(true).relative_cost
    );
    assert!(
        InterconnectDistance::pcie_host_staged(true).relative_cost
            < InterconnectDistance::pcie_host_staged(false).relative_cost
    );
    assert!(
        InterconnectDistance::pcie_host_staged(false).relative_cost
            < InterconnectDistance::network_fabric(1).relative_cost
    );
    assert!(InterconnectDistance::SAME_DEVICE < InterconnectDistance::UNIFIED_COHERENT);
    assert!(InterconnectDistance::UNIFIED_COHERENT < InterconnectDistance::direct_peer(1));
    assert!(InterconnectDistance::direct_peer(1) < InterconnectDistance::pcie_host_staged(true));
    assert!(
        InterconnectDistance::pcie_host_staged(true)
            < InterconnectDistance::pcie_host_staged(false)
    );
    assert!(
        InterconnectDistance::pcie_host_staged(false) < InterconnectDistance::network_fabric(1)
    );
    // Ordering must follow relative_cost even across interconnect kinds.
    assert!(InterconnectDistance::pcie_host_staged(true) < InterconnectDistance::direct_peer(10));
}

// ── Property-based modular-arithmetic invariants ──
//
// `NumaBucketIndex<BUCKETS>::new`/`wrapping_add` were example-tested only at a
// single (raw, offset) pair. `BUCKETS` is a const generic, so proptest can't
// quantify over it directly; instead these fix representative table sizes
// (1 — degenerate, 7 — non-power-of-two, 16 — power-of-two) and quantify over
// arbitrary raw node values and wrap offsets, which is where off-by-one and
// overflow bugs in modular placement tables actually hide.

macro_rules! bucket_index_properties {
    ($mod_name:ident, $buckets:literal) => {
        mod $mod_name {
            // The BUCKETS=1 instantiation makes `% $buckets` literally `% 1`,
            // which clippy flags as always-zero; that degenerate case is the
            // exact boundary this suite exists to cover (a single-bucket
            // placement table must still report index 0 for any input), so the
            // "pointless" modulo is the assertion under test, not dead code.
            #![allow(clippy::modulo_one)]

            use super::NumaBucketIndex;

            proptest::proptest! {
                /// A freshly normalized index is always within the table.
                #[test]
                fn new_is_always_in_range(raw in 0u32..=u32::MAX) {
                    let idx = NumaBucketIndex::<$buckets>::new(raw as usize);
                    proptest::prop_assert!(idx.index() < $buckets);
                }

                /// `new` matches the plain `%` reference for any raw value.
                #[test]
                fn new_matches_modulo_reference(raw in 0usize..1_000_000) {
                    let idx = NumaBucketIndex::<$buckets>::new(raw);
                    proptest::prop_assert_eq!(idx.index(), raw % $buckets);
                }

                /// `wrapping_add` never leaves the table and matches the
                /// closed-form `(start + offset) % BUCKETS` for any start/offset.
                #[test]
                fn wrapping_add_matches_modulo_reference(
                    raw in 0usize..1_000_000,
                    offset in 0usize..1_000_000,
                ) {
                    let start = NumaBucketIndex::<$buckets>::new(raw);
                    let advanced = start.wrapping_add(offset);
                    proptest::prop_assert!(advanced.index() < $buckets);
                    proptest::prop_assert_eq!(advanced.index(), (start.index() + offset) % $buckets);
                }

                /// Advancing by the full table size is the identity (a full lap).
                #[test]
                fn wrapping_add_full_cycle_is_identity(raw in 0usize..1_000_000) {
                    let start = NumaBucketIndex::<$buckets>::new(raw);
                    proptest::prop_assert_eq!(start.wrapping_add($buckets).index(), start.index());
                }
            }
        }
    };
}

bucket_index_properties!(buckets_1, 1);
bucket_index_properties!(buckets_7, 7);
bucket_index_properties!(buckets_16, 16);

#[test]
fn memory_tier_discriminants_preserve_0_11_6_order() {
    use crate::MemoryTier;
    assert_eq!(MemoryTier::Dram as u8, 0);
    assert_eq!(MemoryTier::Hbm as u8, 1);
    assert_eq!(MemoryTier::Gddr as u8, 2);
    assert_eq!(MemoryTier::HostPinned as u8, 3);
    assert_eq!(MemoryTier::Device as u8, 4);
    assert_eq!(MemoryTier::Persistent as u8, 5);
    assert_eq!(MemoryTier::Registers as u8, 6);
    assert_eq!(MemoryTier::SharedMem as u8, 7);
    assert_eq!(MemoryTier::Unified as u8, 8);
    assert_eq!(MemoryTier::Cxl as u8, 9);
    assert_eq!(MemoryTier::Sram as u8, 10);
}

#[test]
fn accelerator_builders_filter_invalid_sentinels() {
    use crate::{
        CustomAcceleratorProperties, CustomAcceleratorTopology, GpuDeviceProperties, GpuTopology,
        LocalityDomainId, MemoryTier, NpuDeviceProperties, NpuTopology, NumaNodeId,
        TpuDeviceProperties, TpuTopology,
    };

    let gpu = GpuTopology::from_provider(GpuDeviceProperties {
        compute_units: None,
        warp_width: None,
        max_threads_per_unit: None,
        registers_per_unit: None,
        shared_mem_per_unit_bytes: None,
        l2_bytes: None,
        memory_tier: MemoryTier::Device,
        memory_bytes: None,
    })
    .with_numa_node(NumaNodeId::INVALID)
    .with_locality_domain(LocalityDomainId::INVALID);
    assert_eq!(gpu.numa_node(), None);
    assert_eq!(gpu.locality_domain(), None);

    let tpu = TpuTopology::from_provider(TpuDeviceProperties {
        core_count: 0,
        hbm_bytes_per_core: 0,
    })
    .with_numa_node(NumaNodeId::INVALID)
    .with_locality_domain(LocalityDomainId::INVALID);
    assert_eq!(tpu.numa_node(), None);
    assert_eq!(tpu.locality_domain(), None);

    let npu = NpuTopology::from_provider(NpuDeviceProperties {
        compute_cores: None,
        matrix_tile_width: None,
        on_chip_sram_bytes: None,
        memory_tier: MemoryTier::Unified,
        memory_bytes: None,
    })
    .with_numa_node(NumaNodeId::INVALID)
    .with_locality_domain(LocalityDomainId::INVALID);
    assert_eq!(npu.numa_node(), None);
    assert_eq!(npu.locality_domain(), None);

    let acc = CustomAcceleratorTopology::from_provider(CustomAcceleratorProperties {
        compute_units: None,
        on_chip_sram_bytes: None,
        memory_tier: MemoryTier::Device,
        memory_bytes: None,
    })
    .with_numa_node(NumaNodeId::INVALID)
    .with_locality_domain(LocalityDomainId::INVALID);
    assert_eq!(acc.numa_node(), None);
    assert_eq!(acc.locality_domain(), None);
}
