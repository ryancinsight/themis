//! The `CpuTopology` snapshot: construction paths, accessors, and the
//! detection entry point that assembles one from the platform backends.

use super::super::types::{CacheLevel, CoreId, EfficiencyClass, NumaNode};
#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(target_os = "linux", windows))
))]
use super::{build_adjacent_nodes, build_node_to_index};
use super::{tables, LOCAL_DISTANCE, REMOTE_DISTANCE};
use crate::law::{MemoryTier, NumaNodeId, TopologyEpoch};

#[cfg(not(feature = "std"))]
extern crate alloc;

#[cfg(not(feature = "std"))]
use alloc::boxed::Box;

#[cfg(all(not(feature = "std"), test))]
use alloc::vec;

/// Optional platform-discovered CPU metadata boxed out of [`CpuTopology`] so
/// the inline snapshot stays compact on single-node and minimal platforms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CpuExtras {
    pub(crate) cache_levels: Option<Box<[CacheLevel]>>,
    /// Dense efficiency rank per logical processor, indexed by processor id.
    ///
    /// Invariant on `Some`: the table has exactly `logical_processors` entries
    /// and its ranks are the contiguous range `0..distinct_count`. Every
    /// construction path either satisfies both or stores `None`.
    pub(crate) efficiency_classes: Option<Box<[EfficiencyClass]>>,
    /// Cached maximum of `efficiency_classes` (`Some` iff `efficiency_classes` is non-empty).
    pub(crate) highest_efficiency: Option<EfficiencyClass>,
    /// Physical core per logical processor, indexed by processor id.
    ///
    /// Invariant on `Some`: the table has exactly `logical_processors` entries
    /// and its ids are the contiguous range `0..core_count`, assigned by
    /// ascending lowest processor. Every construction path either satisfies
    /// both or stores `None`.
    pub(crate) core_ids: Option<Box<[CoreId]>>,
    /// Cached `max(core_ids) + 1` (`Some` iff `core_ids` is non-empty).
    pub(crate) physical_core_count: Option<u32>,
}

impl CpuExtras {
    #[cfg(any(
        test,
        feature = "testing",
        all(feature = "std", any(target_os = "linux", windows))
    ))]
    pub(crate) fn from_parts(
        cache_levels: Option<Box<[CacheLevel]>>,
        efficiency_classes: Option<Box<[EfficiencyClass]>>,
        core_ids: Option<Box<[CoreId]>>,
    ) -> Option<Box<Self>> {
        if cache_levels.is_none() && efficiency_classes.is_none() && core_ids.is_none() {
            return None;
        }
        let highest_efficiency = efficiency_classes
            .as_deref()
            .and_then(|classes| classes.iter().max().copied());
        let physical_core_count = core_ids
            .as_deref()
            .and_then(|cores| cores.iter().max().copied())
            .and_then(|highest| highest.get().checked_add(1));
        Some(Box::new(Self {
            cache_levels,
            efficiency_classes,
            highest_efficiency,
            core_ids,
            physical_core_count,
        }))
    }
}

/// Multi-node lookup tables boxed out of [`CpuTopology`] so single-node
/// topologies stay compact (64 bytes, one cache line) and avoid allocating
/// trivial `[0]` / `[]` tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MultiNodeTables {
    pub(crate) node_to_index: Box<[usize]>,
    pub(crate) adjacent_nodes: Box<[NumaNodeId]>,
}

/// CPU topology snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CpuTopology {
    /// Snapshot epoch.
    pub(crate) epoch: TopologyEpoch,
    pub(crate) numa_nodes: Box<[NumaNode]>,
    /// Dense processor-to-NUMA-node lookup table.
    ///
    /// `None` is the canonical compact representation for a uniform node-0
    /// mapping covering `0..logical_processors` (no holes, every processor on
    /// [`NumaNodeId::ZERO`]), avoiding a heap allocation and per-lookup memory
    /// read on single-node hosts.
    pub(crate) processor_to_node: Option<Box<[NumaNodeId]>>,
    pub(crate) logical_processors: usize,
    /// Multi-node or non-zero-id lookup tables; `None` iff `numa_nodes` holds
    /// exactly one node with id [`NumaNodeId::ZERO`].
    pub(crate) multi_node: Option<Box<MultiNodeTables>>,
    pub(crate) extras: Option<Box<CpuExtras>>,
}

impl CpuTopology {
    #[cfg(any(
        test,
        feature = "testing",
        all(feature = "std", any(target_os = "linux", windows))
    ))]
    pub(crate) fn from_tables(
        epoch: TopologyEpoch,
        numa_nodes: Box<[NumaNode]>,
        processor_to_node: Option<Box<[NumaNodeId]>>,
        logical_processors: usize,
        extras: Option<Box<CpuExtras>>,
    ) -> Self {
        let is_canonical_single_node =
            numa_nodes.len() == 1 && numa_nodes[0].id == NumaNodeId::ZERO;
        let multi_node = if is_canonical_single_node {
            None
        } else {
            let node_to_index = build_node_to_index(&numa_nodes);
            let adjacent_nodes = build_adjacent_nodes(&numa_nodes);
            Some(Box::new(MultiNodeTables {
                node_to_index,
                adjacent_nodes,
            }))
        };
        let processor_to_node = processor_to_node.filter(|table| {
            !(table.len() == logical_processors
                && table.iter().all(|&node| node == NumaNodeId::ZERO))
        });
        Self {
            epoch,
            numa_nodes,
            processor_to_node,
            logical_processors,
            multi_node,
            extras,
        }
    }

    /// Creates a single-node topology.
    ///
    /// # Panics
    ///
    /// Panics if `logical_processors` exceeds `u32::MAX`; processor ids are
    /// `u32` throughout this crate, so a wider count has no representation.
    #[must_use]
    pub fn single_node(logical_processors: usize) -> Self {
        let logical_processors = logical_processors.max(1);
        let processor_count = u32::try_from(logical_processors)
            .expect("invariant: logical processor count must fit a u32 processor id");
        let processors: Box<[u32]> = (0..processor_count).collect();
        let node_id = NumaNodeId::ZERO;
        let numa_nodes: Box<[NumaNode]> = Box::new([NumaNode {
            id: node_id,
            processors,
            distances: Box::new([LOCAL_DISTANCE]),
            memory_tier: MemoryTier::Dram,
        }]);

        Self {
            epoch: TopologyEpoch::INITIAL,
            processor_to_node: None,
            multi_node: None,
            numa_nodes,
            logical_processors,
            extras: None,
        }
    }

    /// Construct a topology from primary fields for testing.
    ///
    /// `node_to_index` and `adjacent_nodes` are derived from `numa_nodes`.
    ///
    /// Gated on `feature = "testing"` (not just `cfg(test)`) because integration
    /// tests in `tests/` consume the lib as a regular dependency; `cfg(test)` only
    /// activates when the lib itself is the test target, not when it is depended on.
    /// # Panics
    ///
    /// Panics if a processor ID exceeds `processor_to_node.len()`, appears more
    /// than once in `numa_nodes`, or disagrees with `processor_to_node`.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn new_for_test(
        epoch: TopologyEpoch,
        numa_nodes: Box<[NumaNode]>,
        processor_to_node: Box<[NumaNodeId]>,
        logical_processors: usize,
        cache_levels: Option<Box<[CacheLevel]>>,
    ) -> Self {
        let mut seen = vec![false; processor_to_node.len()];
        for node in &numa_nodes {
            for &processor in &node.processors {
                let idx =
                    usize::try_from(processor).expect("invariant: processor id fits in usize");
                let slot = seen
                    .get_mut(idx)
                    .expect("invariant: node processor id must be within processor_to_node");
                assert!(
                    !*slot,
                    "invariant check failed: processor {processor} claimed more than once in numa_nodes"
                );
                *slot = true;
                assert_eq!(
                    processor_to_node[idx], node.id,
                    "invariant check failed: processor_to_node[{processor}] disagrees with numa_nodes"
                );
            }
        }
        Self::from_tables(
            epoch,
            numa_nodes,
            Some(processor_to_node),
            logical_processors,
            CpuExtras::from_parts(cache_levels, None, None),
        )
    }

    /// Attaches an efficiency-class table to a test topology.
    ///
    /// Additive companion to [`Self::new_for_test`], whose signature is a
    /// published contract. Panics are the test contract here: a table that
    /// violates the field invariant would make the accessors meaningless.
    ///
    /// # Panics
    ///
    /// Panics if the table's length is not `logical_processors`, or if its
    /// ranks are not the contiguous range `0..distinct_count`.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn with_efficiency_classes_for_test(
        mut self,
        efficiency_classes: Option<Box<[EfficiencyClass]>>,
    ) -> Self {
        let highest_efficiency = if let Some(classes) = efficiency_classes.as_deref() {
            assert_eq!(
                classes.len(),
                self.logical_processors,
                "invariant: the class table covers every logical processor"
            );
            // Density without allocating, so the constructor stays available
            // wherever `new_for_test` is, `no_std` included.
            let mut present = [false; 256];
            for class in classes {
                present[usize::from(class.rank())] = true;
            }
            let highest = classes.iter().max().copied();
            if let Some(highest) = highest {
                assert!(
                    present
                        .iter()
                        .take(usize::from(highest.rank()) + 1)
                        .all(|seen| *seen),
                    "invariant: efficiency ranks are dense"
                );
            }
            highest
        } else {
            None
        };
        let mut extras = self.extras.unwrap_or_else(|| {
            Box::new(CpuExtras {
                cache_levels: None,
                efficiency_classes: None,
                highest_efficiency: None,
                core_ids: None,
                physical_core_count: None,
            })
        });
        extras.efficiency_classes = efficiency_classes;
        extras.highest_efficiency = highest_efficiency;
        self.extras = if extras.cache_levels.is_none()
            && extras.efficiency_classes.is_none()
            && extras.core_ids.is_none()
        {
            None
        } else {
            Some(extras)
        };
        self
    }

    /// Attaches a core table to a test topology.
    ///
    /// Additive companion to [`Self::new_for_test`]. Panics are the test
    /// contract here: a table that violates the field invariant would make the
    /// SMT view meaningless.
    ///
    /// # Panics
    ///
    /// Panics if the table length is not `logical_processors`, or if its ids
    /// are not assigned densely by first appearance.
    #[cfg(any(test, feature = "testing"))]
    #[must_use]
    pub fn with_core_ids_for_test(mut self, core_ids: Option<Box<[CoreId]>>) -> Self {
        let physical_core_count = if let Some(cores) = core_ids.as_deref() {
            assert_eq!(
                cores.len(),
                self.logical_processors,
                "invariant: the core table covers every logical processor"
            );
            let mut next = 0u32;
            for core in cores {
                assert!(
                    core.get() <= next,
                    "invariant: core ids are dense and assigned by first appearance"
                );
                if core.get() == next {
                    next += 1;
                }
            }
            (next > 0).then_some(next)
        } else {
            None
        };
        let mut extras = self.extras.unwrap_or_else(|| {
            Box::new(CpuExtras {
                cache_levels: None,
                efficiency_classes: None,
                highest_efficiency: None,
                core_ids: None,
                physical_core_count: None,
            })
        });
        extras.core_ids = core_ids;
        extras.physical_core_count = physical_core_count;
        self.extras = if extras.cache_levels.is_none()
            && extras.efficiency_classes.is_none()
            && extras.core_ids.is_none()
        {
            None
        } else {
            Some(extras)
        };
        self
    }

    /// Returns the snapshot epoch.
    #[must_use]
    #[inline]
    pub const fn epoch(&self) -> TopologyEpoch {
        self.epoch
    }

    /// Returns the NUMA node table.
    #[must_use]
    #[inline]
    pub fn numa_nodes(&self) -> &[NumaNode] {
        &self.numa_nodes
    }

    /// Returns the platform-reported cache hierarchy table.
    ///
    /// # Provenance
    ///
    /// `None` means the platform did not report a complete cache hierarchy.
    /// The single-node constructor never fabricates cache values. Linux reads
    /// cache-index records from sysfs, and Windows reads
    /// `GetLogicalProcessorInformationEx`; malformed or unavailable platform
    /// data remains typed absence. Consumers that tile on cache size must
    /// preserve that absence instead of substituting a machine-independent
    /// guess.
    #[must_use]
    #[inline]
    pub fn cache_levels(&self) -> Option<&[CacheLevel]> {
        self.extras.as_deref()?.cache_levels.as_deref()
    }

    /// Returns the logical processor count.
    #[must_use]
    #[inline]
    pub const fn logical_processors(&self) -> usize {
        self.logical_processors
    }

    /// Returns the platform-reported efficiency class of every processor,
    /// indexed by processor id.
    ///
    /// # Provenance
    ///
    /// `None` means the platform did not report a class for every logical
    /// processor. The single-node constructor never fabricates classes. Linux
    /// reads the Intel hybrid CPU-type `cpulist`s and then ARM `cpu_capacity`
    /// from sysfs; Windows reads the `EfficiencyClass` byte of each
    /// `GetLogicalProcessorInformationEx(RelationProcessorCore)` record; every
    /// other target reports absence. A host is never inferred to be hybrid from
    /// core counts, processor ids, or model strings.
    ///
    /// Consumers that pin threads by class must preserve that absence instead
    /// of substituting a machine-specific guess: on the host that motivated
    /// this accessor the performance cores are the non-contiguous mask
    /// `0xc03c03`, so "the low ids are the fast ones" selects one of the
    /// slowest processors on the part.
    ///
    /// `Some` with a single distinct class is a homogeneous host, which is the
    /// common case and is deliberately distinguishable from `None`.
    #[must_use]
    #[inline]
    pub fn efficiency_classes(&self) -> Option<&[EfficiencyClass]> {
        self.extras.as_deref()?.efficiency_classes.as_deref()
    }

    /// Returns the reported physical core of every logical processor, indexed
    /// by processor id, or `None` when the platform reported nothing usable.
    ///
    /// Prefer [`Self::smt`], which discharges presence once and answers the
    /// sibling questions directly.
    #[must_use]
    #[inline]
    pub fn core_ids(&self) -> Option<&[CoreId]> {
        self.extras.as_deref()?.core_ids.as_deref()
    }

    /// Returns the efficiency class of one processor.
    ///
    /// `None` when the platform reported no classes (see
    /// [`Self::efficiency_classes`]) or when the processor is outside this
    /// snapshot.
    #[must_use]
    #[inline]
    pub fn processor_efficiency_class(&self, processor: u32) -> Option<EfficiencyClass> {
        let classes = self.efficiency_classes()?;
        classes.get(usize::try_from(processor).ok()?).copied()
    }

    /// Returns how many distinct efficiency classes the platform reported.
    ///
    /// This is the absence oracle for the rest of the efficiency surface:
    /// `None` is "the platform did not say", `Some(1)` is a homogeneous host,
    /// and `Some(n)` for `n > 1` is a hybrid host with `n` tiers.
    #[must_use]
    #[inline]
    pub fn efficiency_class_count(&self) -> Option<usize> {
        Some(self.efficiency()?.class_count())
    }

    /// Returns whether the host mixes cores of different performance classes.
    ///
    /// `None` is typed absence, not "no". A consumer must not read an unasked
    /// question as a homogeneous answer.
    #[must_use]
    #[inline]
    pub fn is_hybrid(&self) -> Option<bool> {
        Some(self.efficiency()?.is_hybrid())
    }

    /// Returns the most performant class the platform reported.
    ///
    /// On a homogeneous host this is [`EfficiencyClass::LOWEST`], the only
    /// class present; the count from [`Self::efficiency_class_count`] is what
    /// distinguishes that from a hybrid host's top tier.
    #[must_use]
    #[inline]
    pub fn highest_efficiency_class(&self) -> Option<EfficiencyClass> {
        Some(self.efficiency()?.highest_class())
    }

    /// Returns whether `processor` sits in the most performant reported class.
    ///
    /// `None` is typed absence: either the platform reported no classes, or
    /// `processor` is outside this snapshot. `Some(false)` means the platform
    /// answered and this processor is not in the top tier.
    ///
    /// # Why this exists
    ///
    /// The natural spelling of this question compares the two accessors
    /// directly, and that spelling silently fabricates an answer:
    ///
    /// ```
    /// use themis::CpuTopology;
    ///
    /// // A host that reported no classes: both accessors are `None`.
    /// let unreported = CpuTopology::single_node(8);
    /// assert_eq!(unreported.processor_efficiency_class(0), None);
    /// assert_eq!(unreported.highest_efficiency_class(), None);
    ///
    /// // `None == None`, so the comparison claims every processor is a
    /// // performance core — including one that does not exist.
    /// assert!(
    ///     unreported.processor_efficiency_class(999)
    ///         == unreported.highest_efficiency_class()
    /// );
    ///
    /// // The predicate preserves the absence instead of inventing a yes.
    /// assert_eq!(unreported.is_in_highest_class(0), None);
    /// assert_eq!(unreported.is_in_highest_class(999), None);
    /// ```
    ///
    /// On a homogeneous host every reported processor is in the highest class,
    /// because there is only one; [`Self::efficiency_class_count`] is what
    /// distinguishes that from a hybrid host's top tier.
    #[must_use]
    #[inline]
    pub fn is_in_highest_class(&self, processor: u32) -> Option<bool> {
        self.efficiency()?.is_in_highest_class(processor)
    }

    /// Iterates the processors of one efficiency class, in ascending id order.
    ///
    /// `None` is typed absence — the platform reported no classes — and must
    /// not be read as "this host has no processors of that class". A reported
    /// class below [`Self::efficiency_class_count`] always yields at least one
    /// processor, because ranks are dense; a class at or above it yields none.
    ///
    /// To select a representative performance processor without hardcoding an
    /// id, discharge the no-class absence once through [`Self::efficiency`] and
    /// take [`crate::CpuEfficiencyView::highest_class_processors`]; this method
    /// serves a class chosen by other means.
    ///
    /// # Examples
    ///
    /// Selecting a processor to pin a latency-sensitive probe to, preserving
    /// absence rather than falling back to a machine-specific constant:
    ///
    /// ```
    /// use themis::CpuTopology;
    ///
    /// fn performance_processor(topology: &CpuTopology) -> Option<u32> {
    ///     topology.efficiency()?.highest_class_processors().next()
    /// }
    ///
    /// // A topology that reports no classes yields no processor, rather than
    /// // guessing one.
    /// let unreported = CpuTopology::single_node(8);
    /// assert_eq!(unreported.efficiency_classes(), None);
    /// assert_eq!(unreported.is_hybrid(), None);
    /// assert_eq!(performance_processor(&unreported), None);
    /// ```
    #[must_use = "iterators are lazy; consume the returned processor iterator"]
    pub fn processors_in_efficiency_class(
        &self,
        class: EfficiencyClass,
    ) -> Option<impl Iterator<Item = u32> + '_> {
        Some(self.efficiency()?.processors_in_class(class))
    }

    /// Returns the NUMA node for a processor.
    #[must_use]
    #[inline]
    pub fn processor_to_numa_node(&self, processor: u32) -> Option<NumaNodeId> {
        match self.processor_to_node.as_deref() {
            Some(table) => table
                .get(processor as usize)
                .copied()
                .filter(|&node_id| node_id != NumaNodeId::INVALID),
            None => ((processor as usize) < self.logical_processors).then_some(NumaNodeId::ZERO),
        }
    }

    /// Iterates over known processor-to-node mappings.
    ///
    /// # Panics
    ///
    /// The returned iterator panics if the processor table is longer than
    /// `u32::MAX`, which construction already caps at 32768 entries.
    #[must_use = "iterators are lazy; consume the returned mapping iterator"]
    #[inline]
    pub fn processor_node_pairs(&self) -> impl Iterator<Item = (u32, NumaNodeId)> + '_ {
        enum Pairs<'a> {
            UniformZero(core::ops::Range<u32>),
            Dense(core::iter::Enumerate<core::slice::Iter<'a, NumaNodeId>>),
        }

        impl Iterator for Pairs<'_> {
            type Item = (u32, NumaNodeId);

            #[inline]
            fn next(&mut self) -> Option<Self::Item> {
                match self {
                    Self::UniformZero(range) => range.next().map(|p| (p, NumaNodeId::ZERO)),
                    Self::Dense(iter) => loop {
                        let (processor, &node) = iter.next()?;
                        if node != NumaNodeId::INVALID {
                            // The processor table is capped at 32768 entries when built.
                            let processor = u32::try_from(processor)
                                .expect("invariant: processor table length is capped at 32768");
                            return Some((processor, node));
                        }
                    },
                }
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                match self {
                    Self::UniformZero(range) => range.size_hint(),
                    Self::Dense(iter) => (0, Some(iter.len())),
                }
            }

            #[inline]
            fn count(self) -> usize {
                match self {
                    Self::UniformZero(range) => range.len(),
                    Self::Dense(iter) => iter
                        .filter(|(_, &node)| node != NumaNodeId::INVALID)
                        .count(),
                }
            }
        }

        if let Some(table) = self.processor_to_node.as_deref() {
            Pairs::Dense(table.iter().enumerate())
        } else {
            let count = u32::try_from(self.logical_processors)
                .expect("invariant: logical processor count must fit a u32 processor id");
            Pairs::UniformZero(0..count)
        }
    }

    /// Returns node distance (ACPI SLIT convention: `10` = local, higher =
    /// farther), or `None` when either node is absent from this snapshot.
    ///
    /// # Provenance
    ///
    /// Only the **Linux** backend reads real inter-node distances (from
    /// `/sys/devices/system/node/nodeN/distance`), falling back to the
    /// synthetic `10`/`20` matrix on read failure. The **Windows** backend
    /// returns the synthetic `10` (local) / `20` (remote).
    #[must_use]
    #[inline]
    pub fn try_distance(&self, from: NumaNodeId, to: NumaNodeId) -> Option<u32> {
        let (from_index, to_index) = (self.node_index(from)?, self.node_index(to)?);
        let distance = self.numa_nodes.get(from_index).map_or_else(
            || tables::default_distance(from_index, to_index),
            |node| {
                let max_node_id = self
                    .multi_node
                    .as_deref()
                    .map_or(0, |tables| tables.node_to_index.len().saturating_sub(1));
                tables::distance_from_row(&node.distances, max_node_id, to, to_index, from_index)
            },
        );
        Some(distance)
    }

    /// Returns node distance (ACPI SLIT convention: `10` = local, higher =
    /// farther).
    ///
    /// If either `from` or `to` is absent from this snapshot, this method falls
    /// back to `LOCAL_DISTANCE` (`10`) when `from == to` and
    /// `REMOTE_DISTANCE` (`20`) otherwise. Call [`Self::try_distance`] when
    /// absent nodes must be distinguished from measured distances.
    ///
    /// # Provenance
    ///
    /// Only the **Linux** backend reads real inter-node distances (from
    /// `/sys/devices/system/node/nodeN/distance`), falling back to the
    /// synthetic `10`/`20` matrix on read failure. The **Windows** backend has
    /// no distance API without `GetLogicalProcessorInformationEx` relative-
    /// distance parsing, so it always returns the synthetic `10` (local) /
    /// `20` (remote) — uniform regardless of true inter-node latency. Consumers
    /// that weight placement by distance must treat a Windows result as a
    /// two-tier local/remote hint, not a measured latency.
    #[must_use]
    #[inline]
    pub fn distance(&self, from: NumaNodeId, to: NumaNodeId) -> u32 {
        self.try_distance(from, to).unwrap_or(if from == to {
            LOCAL_DISTANCE
        } else {
            REMOTE_DISTANCE
        })
    }

    /// Returns the compact topology index for a NUMA node ID.
    #[must_use]
    #[inline]
    pub fn node_index(&self, node_id: NumaNodeId) -> Option<usize> {
        match self.multi_node.as_deref() {
            Some(tables) => tables
                .node_to_index
                .get(node_id.index())
                .copied()
                .filter(|&index| index != usize::MAX),
            None => (node_id == NumaNodeId::ZERO).then_some(0),
        }
    }

    /// Returns adjacent nodes sorted by distance.
    #[must_use]
    #[inline]
    pub fn adjacent_nodes(&self, node_id: NumaNodeId) -> &[NumaNodeId] {
        let Some(tables) = self.multi_node.as_deref() else {
            return &[];
        };
        if let Some(index) = self.node_index(node_id) {
            let node_count = self.numa_nodes.len();
            if node_count <= 1 {
                return &[];
            }
            let stride = node_count - 1;
            let start = index * stride;
            let end = start + stride;
            tables.adjacent_nodes.get(start..end).unwrap_or(&[])
        } else {
            &[]
        }
    }
}

pub(crate) fn logical_processor_count() -> usize {
    #[cfg(feature = "std")]
    {
        std::thread::available_parallelism().map_or(1, usize::from)
    }

    #[cfg(not(feature = "std"))]
    {
        1
    }
}

#[cfg(all(feature = "std", any(target_os = "linux", windows)))]
pub(crate) fn is_uniform_node_zero(numa_nodes: &[NumaNode], logical_processors: usize) -> bool {
    numa_nodes.len() == 1
        && numa_nodes[0].id == NumaNodeId::ZERO
        && numa_nodes[0].processors.len() == logical_processors
        && numa_nodes[0]
            .processors
            .iter()
            .enumerate()
            .all(|(i, &p)| usize::try_from(p).ok() == Some(i))
}
