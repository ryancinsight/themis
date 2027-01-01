//! CPU efficiency-class value and detection tests.

use super::super::types::EfficiencyClass;
use super::{CpuTopology, EfficiencyTier};

/// The performance-core mask of the developer host whose mislabelling
/// motivated this capability: `{0, 1, 10, 11, 12, 13, 22, 23}` out of 24
/// logical processors. Deliberately not a contiguous low range.
const PERFORMANCE_MASK: u64 = 0xc0_3c03;

fn hybrid_host() -> CpuTopology {
    let classes: Box<[EfficiencyClass]> = (0..24u32)
        .map(|processor| {
            EfficiencyClass::new(u8::from(PERFORMANCE_MASK & (1u64 << processor) != 0))
        })
        .collect();
    CpuTopology::single_node(24).with_efficiency_classes_for_test(Some(classes))
}

fn homogeneous_host() -> CpuTopology {
    let classes: Box<[EfficiencyClass]> = vec![EfficiencyClass::LOWEST; 16].into();
    CpuTopology::single_node(16).with_efficiency_classes_for_test(Some(classes))
}

/// Six processors over classes `0, 1, 2`, two each, so the middle class is a
/// tier of its own rather than a boundary.
fn three_tier_host() -> CpuTopology {
    let classes: Box<[EfficiencyClass]> = [0u8, 1, 2, 2, 1, 0]
        .into_iter()
        .map(EfficiencyClass::new)
        .collect();
    CpuTopology::single_node(6).with_efficiency_classes_for_test(Some(classes))
}

#[test]
fn a_hybrid_host_has_a_performance_and_an_efficiency_tier() {
    let topology = hybrid_host();
    let view = topology
        .efficiency()
        .expect("the hybrid fixture reports classes");
    assert_eq!(
        view.tier(EfficiencyClass::new(1)),
        Some(EfficiencyTier::Performance)
    );
    assert_eq!(
        view.tier(EfficiencyClass::LOWEST),
        Some(EfficiencyTier::Efficiency)
    );
    // Processors 0 and 2 of the developer host: a performance core and the
    // efficiency core the retired hand-rolled constant mistook for one.
    assert_eq!(view.processor_tier(0), Some(EfficiencyTier::Performance));
    assert_eq!(view.processor_tier(2), Some(EfficiencyTier::Efficiency));
}

#[test]
fn a_three_tier_host_names_its_middle_class_intermediate() {
    let topology = three_tier_host();
    let view = topology
        .efficiency()
        .expect("the three-tier fixture reports classes");
    let tiers: Vec<_> = (0..6)
        .map(|processor| view.processor_tier(processor))
        .collect();
    assert_eq!(
        tiers,
        [
            EfficiencyTier::Efficiency,
            EfficiencyTier::Intermediate,
            EfficiencyTier::Performance,
            EfficiencyTier::Performance,
            EfficiencyTier::Intermediate,
            EfficiencyTier::Efficiency,
        ]
        .map(Some)
    );
}

#[test]
fn a_homogeneous_host_is_uniform_not_performance() {
    let topology = homogeneous_host();
    let view = topology
        .efficiency()
        .expect("the homogeneous fixture reports classes");
    assert_eq!(
        view.tier(EfficiencyClass::LOWEST),
        Some(EfficiencyTier::Uniform)
    );
    assert_eq!(view.processor_tier(15), Some(EfficiencyTier::Uniform));
    // A single-class host still has no tier for a class it does not hold.
    assert_eq!(view.tier(EfficiencyClass::new(1)), None);
    assert_eq!(view.tier(EfficiencyClass::new(u8::MAX)), None);
    assert_eq!(view.processor_tier(16), None);
}

#[test]
fn a_class_or_processor_outside_the_snapshot_has_no_tier() {
    let topology = three_tier_host();
    let view = topology
        .efficiency()
        .expect("the three-tier fixture reports classes");
    assert_eq!(view.tier(EfficiencyClass::new(3)), None);
    assert_eq!(view.tier(EfficiencyClass::new(u8::MAX)), None);
    assert_eq!(view.processor_tier(6), None);
    assert_eq!(view.processor_tier(u32::MAX), None);
}

#[test]
fn tiers_display_as_the_words_consumers_print() {
    let words: Vec<String> = [
        EfficiencyTier::Performance,
        EfficiencyTier::Efficiency,
        EfficiencyTier::Intermediate,
        EfficiencyTier::Uniform,
    ]
    .iter()
    .map(ToString::to_string)
    .collect();
    assert_eq!(
        words,
        ["performance", "efficiency", "intermediate", "uniform"]
    );
    // Consumers align the word in a fixed-width census column.
    assert_eq!(format!("{:<12}|", EfficiencyTier::Uniform), "uniform     |");
    assert_eq!(
        format!("{:>12}|", EfficiencyTier::Efficiency),
        "  efficiency|"
    );
}

#[test]
fn the_naive_class_comparison_fabricates_a_performance_core() {
    let topology = CpuTopology::single_node(8);

    // The trap this predicate exists for: both sides are `None`, so `==`
    // answers "yes" for every processor, including one outside the
    // snapshot. Asserting the defective spelling still misbehaves keeps
    // this test from passing vacuously if absence semantics ever change.
    assert!(
        topology.processor_efficiency_class(999) == topology.highest_efficiency_class(),
        "the fabricating comparison no longer fabricates; this oracle is stale",
    );

    // The predicate disagrees with it, which is the entire point.
    assert_eq!(topology.is_in_highest_class(0), None);
    assert_eq!(topology.is_in_highest_class(999), None);
}

#[test]
fn the_predicate_separates_performance_from_efficiency_cores() {
    let topology = hybrid_host();

    for processor in 0..24u32 {
        let expected = PERFORMANCE_MASK & (1u64 << processor) != 0;
        assert_eq!(
            topology.is_in_highest_class(processor),
            Some(expected),
            "processor {processor} misclassified",
        );
    }

    // The specific inversion that motivated the capability: cpu 2 reads as
    // a performance core to the naive comparison on an unreporting host,
    // and is an efficiency core here.
    assert_eq!(topology.is_in_highest_class(2), Some(false));
    assert_eq!(topology.is_in_highest_class(1), Some(true));
}

#[test]
fn a_processor_outside_the_snapshot_is_absent_not_false() {
    let topology = hybrid_host();
    assert_eq!(topology.is_in_highest_class(24), None);
    assert_eq!(topology.is_in_highest_class(u32::MAX), None);
}

#[test]
fn every_processor_of_a_homogeneous_host_is_in_its_highest_class() {
    let topology = homogeneous_host();

    for processor in 0..16u32 {
        assert_eq!(topology.is_in_highest_class(processor), Some(true));
    }

    // Reported-and-uniform stays distinguishable from unreported.
    assert_eq!(topology.efficiency_class_count(), Some(1));
    assert_eq!(topology.is_in_highest_class(16), None);
}

#[test]
fn a_performance_processor_is_never_the_hardcoded_low_id() {
    let topology = hybrid_host();
    let fastest = topology
        .highest_efficiency_class()
        .expect("the hybrid fixture reports classes");
    let performance: Vec<u32> = topology
        .processors_in_efficiency_class(fastest)
        .expect("the hybrid fixture reports classes")
        .collect();

    assert_eq!(performance, vec![0, 1, 10, 11, 12, 13, 22, 23]);
    assert!(
        !performance.contains(&2),
        "cpu 2 is an efficiency core on this host; the retired hand-rolled \
         constant pinned probes to it"
    );
    assert!(
        topology
            .processor_efficiency_class(2)
            .expect("the hybrid fixture reports classes")
            < fastest
    );
}

#[test]
fn a_hybrid_host_reports_its_tier_count() {
    let topology = hybrid_host();
    assert_eq!(topology.efficiency_class_count(), Some(2));
    assert_eq!(topology.is_hybrid(), Some(true));
    assert_eq!(
        topology.highest_efficiency_class(),
        Some(EfficiencyClass::new(1))
    );
}

#[test]
fn a_homogeneous_host_is_one_class_and_not_absence() {
    let topology = homogeneous_host();
    assert_eq!(topology.efficiency_class_count(), Some(1));
    assert_eq!(topology.is_hybrid(), Some(false));
    assert_eq!(
        topology.highest_efficiency_class(),
        Some(EfficiencyClass::LOWEST)
    );
    assert_eq!(
        topology
            .processors_in_efficiency_class(EfficiencyClass::LOWEST)
            .expect("the homogeneous fixture reports classes")
            .count(),
        16
    );
    assert_eq!(topology.efficiency_classes().map(<[_]>::len), Some(16));
}

#[test]
fn an_unreported_host_is_absent_everywhere_not_homogeneous() {
    let topology = CpuTopology::single_node(8);
    assert_eq!(topology.efficiency_classes(), None);
    assert_eq!(topology.efficiency_class_count(), None);
    assert_eq!(topology.is_hybrid(), None);
    assert_eq!(topology.highest_efficiency_class(), None);
    assert_eq!(topology.processor_efficiency_class(0), None);
    assert!(topology
        .processors_in_efficiency_class(EfficiencyClass::LOWEST)
        .is_none());
}

#[test]
fn a_class_outside_the_reported_range_selects_no_processor() {
    let topology = hybrid_host();
    assert_eq!(
        topology
            .processors_in_efficiency_class(EfficiencyClass::new(9))
            .expect("the hybrid fixture reports classes")
            .count(),
        0
    );
}

#[test]
fn processors_outside_the_snapshot_have_no_class() {
    let topology = hybrid_host();
    assert_eq!(topology.processor_efficiency_class(24), None);
    assert_eq!(topology.processor_efficiency_class(u32::MAX), None);
}

/// Host-dependent smoke test over whatever this machine reports. It skips
/// with a printed reason rather than passing silently, so a homogeneous or
/// unreporting host never masquerades as coverage of the parsers.
#[test]
#[expect(
    clippy::print_stdout,
    reason = "a skipped host-dependent test must say why it skipped"
)]
fn detected_efficiency_classes_satisfy_their_invariants() {
    let topology = CpuTopology::detect().expect("detection returns at least a fallback");
    let Some(classes) = topology.efficiency_classes() else {
        println!(
            "SKIP detected_efficiency_classes_satisfy_their_invariants: this host \
             reports no efficiency classes for all {} logical processors; the \
             parsers are covered by the recorded fixtures instead",
            topology.logical_processors()
        );
        return;
    };

    assert_eq!(classes.len(), topology.logical_processors());

    let mut distinct: Vec<u8> = classes.iter().copied().map(EfficiencyClass::rank).collect();
    distinct.sort_unstable();
    distinct.dedup();
    let dense: Vec<u8> = (0..u8::try_from(distinct.len()).unwrap_or(u8::MAX)).collect();
    assert_eq!(distinct, dense, "ranks must be dense");
    assert_eq!(topology.efficiency_class_count(), Some(distinct.len()));
    assert_eq!(topology.is_hybrid(), Some(distinct.len() > 1));

    let fastest = topology
        .highest_efficiency_class()
        .expect("a reported table has a highest class");
    let performance: Vec<u32> = topology
        .processors_in_efficiency_class(fastest)
        .expect("a reported table yields an iterator")
        .collect();
    assert!(
        !performance.is_empty(),
        "dense ranks guarantee the highest class is populated"
    );
    for processor in &performance {
        assert_eq!(
            topology.processor_efficiency_class(*processor),
            Some(fastest)
        );
    }
    println!(
        "host reports {} efficiency class(es) over {} processors; class {} holds {:?}",
        distinct.len(),
        topology.logical_processors(),
        fastest.rank(),
        performance
    );
}

#[test]
fn try_distance_distinguishes_absent_nodes_while_distance_falls_back() {
    use crate::law::{MemoryTier, NumaNodeId, TopologyEpoch};
    use crate::topology::types::NumaNode;

    let nodes = vec![
        NumaNode {
            id: NumaNodeId::new(0),
            processors: vec![0, 1].into_boxed_slice(),
            distances: vec![10, 32].into_boxed_slice(),
            memory_tier: MemoryTier::Dram,
        },
        NumaNode {
            id: NumaNodeId::new(2),
            processors: vec![2, 3].into_boxed_slice(),
            distances: vec![32, 10].into_boxed_slice(),
            memory_tier: MemoryTier::Dram,
        },
    ]
    .into_boxed_slice();
    let p2n = super::build_processor_to_node(
        4,
        &[
            (0, NumaNodeId::new(0)),
            (1, NumaNodeId::new(0)),
            (2, NumaNodeId::new(2)),
            (3, NumaNodeId::new(2)),
        ],
    );
    let topology = CpuTopology::new_for_test(TopologyEpoch::INITIAL, nodes, p2n, 4, None);

    let n0 = NumaNodeId::new(0);
    let n2 = NumaNodeId::new(2);
    let ghost = NumaNodeId::new(9);

    assert_eq!(topology.try_distance(n0, n0), Some(10));
    assert_eq!(topology.try_distance(n0, n2), Some(32));
    assert_eq!(topology.try_distance(n2, n0), Some(32));
    assert_eq!(topology.try_distance(ghost, ghost), None);
    assert_eq!(topology.try_distance(n0, ghost), None);
    assert_eq!(topology.try_distance(ghost, n0), None);

    assert_eq!(topology.distance(n0, n2), 32);
    assert_eq!(topology.distance(ghost, ghost), super::LOCAL_DISTANCE);
    assert_eq!(topology.distance(n0, ghost), super::REMOTE_DISTANCE);
    assert_eq!(topology.distance(ghost, n0), super::REMOTE_DISTANCE);
}

#[test]
#[should_panic(expected = "duplicate processor id 1")]
fn build_processor_to_node_rejects_duplicate_processor() {
    use crate::law::NumaNodeId;
    let _ = super::build_processor_to_node(4, &[(1, NumaNodeId::new(0)), (1, NumaNodeId::new(1))]);
}

#[test]
#[should_panic(expected = "claimed more than once in numa_nodes")]
fn new_for_test_rejects_overlapping_node_processors() {
    use crate::law::{MemoryTier, NumaNodeId, TopologyEpoch};
    use crate::topology::types::NumaNode;

    let nodes = vec![
        NumaNode {
            id: NumaNodeId::new(0),
            processors: vec![0, 1].into_boxed_slice(),
            distances: vec![10, 20].into_boxed_slice(),
            memory_tier: MemoryTier::Dram,
        },
        NumaNode {
            id: NumaNodeId::new(1),
            processors: vec![1, 2].into_boxed_slice(),
            distances: vec![20, 10].into_boxed_slice(),
            memory_tier: MemoryTier::Dram,
        },
    ]
    .into_boxed_slice();
    let p2n = vec![NumaNodeId::new(0), NumaNodeId::new(0), NumaNodeId::new(1)].into_boxed_slice();
    let _ = CpuTopology::new_for_test(TopologyEpoch::INITIAL, nodes, p2n, 3, None);
}

#[test]
fn compact_single_node_matches_explicit_table_and_preserves_queries() {
    use crate::law::{MemoryTier, NumaNodeId, TopologyEpoch};
    use crate::topology::types::NumaNode;

    let compact = CpuTopology::single_node(8);
    let explicit = CpuTopology::new_for_test(
        TopologyEpoch::INITIAL,
        Box::new([NumaNode {
            id: NumaNodeId::ZERO,
            processors: (0..8).collect(),
            distances: Box::new([super::LOCAL_DISTANCE]),
            memory_tier: MemoryTier::Dram,
        }]),
        vec![NumaNodeId::ZERO; 8].into_boxed_slice(),
        8,
        None,
    );
    assert_eq!(compact, explicit);
    assert_eq!(compact.processor_node_pairs().size_hint(), (8, Some(8)));
    assert_eq!(compact.processor_node_pairs().count(), 8);
    assert_eq!(compact.processor_to_numa_node(7), Some(NumaNodeId::ZERO));
    assert_eq!(compact.processor_to_numa_node(8), None);
    assert_eq!(compact.node_index(NumaNodeId::ZERO), Some(0));
    assert_eq!(compact.node_index(NumaNodeId::new(1)), None);
    assert!(compact.adjacent_nodes(NumaNodeId::ZERO).is_empty());
}

#[test]
fn affinity_groups_inline_and_spilled_preserve_sorted_deduplicated_masks() {
    use super::affinity::{ProcessorAffinityGroups, ProcessorGroupAffinity};

    let empty = ProcessorAffinityGroups::from_processors([]);
    assert!(empty.groups().is_empty());
    assert!(empty.is_complete());
    assert_eq!(empty.assigned_processor_count(), 0);
    assert_eq!(empty.requested_processor_count(), 0);
    assert_eq!(empty.largest_group(), None);

    // Exact inline boundary (4 groups, out of order + duplicates, no heap spill).
    let inline_exact = ProcessorAffinityGroups::from_processors([192, 64, 0, 128, 66, 0, 194]);
    let inline_groups: Vec<(u16, usize)> = inline_exact
        .groups()
        .iter()
        .map(|g| (g.group(), g.mask()))
        .collect();
    assert_eq!(
        inline_groups,
        vec![(0, 0b0001), (1, 0b0101), (2, 0b0001), (3, 0b0101)]
    );
    assert_eq!(
        inline_exact.group(1).map(ProcessorGroupAffinity::mask),
        Some(0b0101)
    );
    assert_eq!(
        inline_exact
            .largest_group()
            .map(ProcessorGroupAffinity::group),
        Some(1)
    );

    // Spill via ascending append on the 5th group.
    let spill_append = ProcessorAffinityGroups::from_processors([0, 64, 128, 192, 256]);
    let append_groups: Vec<(u16, usize)> = spill_append
        .groups()
        .iter()
        .map(|g| (g.group(), g.mask()))
        .collect();
    assert_eq!(append_groups, vec![(0, 1), (1, 1), (2, 1), (3, 1), (4, 1)]);

    // Spill via out-of-order insertion on the 5th group + further post-spill updates + unassigned.
    let spilled = ProcessorAffinityGroups::from_processors([
        320,
        64,
        0,
        256,
        128,
        192,
        66,
        0,
        322,
        194,
        384,
        u32::MAX,
        u32::MAX,
    ]);
    let groups: Vec<(u16, usize)> = spilled
        .groups()
        .iter()
        .map(|g| (g.group(), g.mask()))
        .collect();
    assert_eq!(
        groups,
        vec![
            (0, 0b0001),
            (1, 0b0101),
            (2, 0b0001),
            (3, 0b0101),
            (4, 0b0001),
            (5, 0b0101),
            (6, 0b0001),
        ]
    );
    assert_eq!(spilled.unassigned_processors(), &[u32::MAX]);
    assert!(!spilled.is_complete());
    assert_eq!(spilled.assigned_processor_count(), 10);
    assert_eq!(spilled.requested_processor_count(), 11);
}
