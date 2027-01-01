//! Dense CPU topology lookup-table builders.

#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(windows, target_os = "linux"))
))]
use super::super::types::NumaNode;
use crate::law::NumaNodeId;
#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(windows, target_os = "linux"))
))]
use crate::topology::MAX_NUMA_NODE_IDS;

#[cfg(all(not(feature = "std"), test))]
extern crate alloc;

#[cfg(all(not(feature = "std"), test))]
use alloc::boxed::Box;

#[cfg(all(not(feature = "std"), test))]
use alloc::vec;

#[cfg(all(not(feature = "std"), test))]
use alloc::vec::Vec;

pub const LOCAL_DISTANCE: u32 = 10;
pub const REMOTE_DISTANCE: u32 = 20;

pub(in crate::topology) const fn default_distance(from_index: usize, to_index: usize) -> u32 {
    if from_index == to_index {
        LOCAL_DISTANCE
    } else {
        REMOTE_DISTANCE
    }
}

/// Builds the default distance row for `from_index`: `LOCAL_DISTANCE` to self,
/// `REMOTE_DISTANCE` to every other node. Used when a NUMA node lacks an
/// explicit distances vector.
#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(windows, target_os = "linux"))
))]
#[must_use]
pub fn build_default_distance_row(node_count: usize, from_index: usize) -> Box<[u32]> {
    let mut row = vec![REMOTE_DISTANCE; node_count];
    if let Some(slot) = row.get_mut(from_index) {
        *slot = LOCAL_DISTANCE;
    }
    row.into_boxed_slice()
}

/// Builds the processor-to-NUMA-node lookup table from `mappings`.
///
/// Returns a `Box<[NumaNodeId]>` of length `max(logical_processors, max_processor + 1, 1)`
/// with `NumaNodeId::INVALID` for any processor not in `mappings`. Asserts the
/// resolved length stays within the 32768-processor hard cap to bound
/// allocation under adversarial input.
///
/// # Panics
///
/// Panics if the resolved table length exceeds the 32768-processor hard cap,
/// or if two entries in `mappings` assign the same processor.
#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(windows, target_os = "linux"))
))]
#[must_use]
pub fn build_processor_to_node(
    logical_processors: usize,
    mappings: &[(u32, NumaNodeId)],
) -> Box<[NumaNodeId]> {
    let max_processor = mappings
        .iter()
        .map(|(processor, _)| *processor as usize)
        .max()
        .unwrap_or(0);
    assert!(
        max_processor < 32768,
        "invariant check failed: processor id {max_processor} exceeds maximum limit of 32768"
    );
    assert!(
        logical_processors <= 32768,
        "invariant check failed: processor count {logical_processors} exceeds maximum limit of 32768"
    );
    let len = logical_processors.max(max_processor + 1).max(1);
    let mut processor_to_node = vec![NumaNodeId::INVALID; len];
    for (processor, node) in mappings {
        let idx = *processor as usize;
        assert!(
            processor_to_node[idx] == NumaNodeId::INVALID,
            "invariant check failed: duplicate processor id {processor} assigned to multiple NUMA nodes"
        );
        processor_to_node[idx] = *node;
    }
    processor_to_node.into_boxed_slice()
}

/// Builds the NUMA-node-id to dense-index lookup (length `max_node_id + 1`,
/// `usize::MAX` sentinel for absent IDs). Asserts the max node ID is below the
/// 1024-node hard cap and rejects duplicate node IDs to bound allocation and
/// preserve the index-uniqueness invariant.
///
/// # Panics
///
/// Panics if the maximum node id reaches the 1024-node hard cap, or if two
/// nodes share an id.
#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(windows, target_os = "linux"))
))]
#[must_use]
pub fn build_node_to_index(nodes: &[NumaNode]) -> Box<[usize]> {
    let max_node = nodes.iter().map(|node| node.id.index()).max().unwrap_or(0);
    assert!(
        max_node < MAX_NUMA_NODE_IDS,
        "invariant check failed: NUMA node ID {max_node} exceeds maximum limit of {MAX_NUMA_NODE_IDS}"
    );
    let mut node_to_index = vec![usize::MAX; max_node + 1];
    for (index, node) in nodes.iter().enumerate() {
        let node_idx = node.id.index();
        assert!(
            node_to_index[node_idx] == usize::MAX,
            "invariant check failed: duplicate NUMA node ID {} found in topology",
            node.id.get()
        );
        node_to_index[node_idx] = index;
    }
    node_to_index.into_boxed_slice()
}

/// Resolves the distance from `from_index` to `to` under the shared NUMA
/// distance-row lookup rule.
///
/// A distance row is indexed **dense-by-node-id** when it is long enough to
/// cover the largest node id in the topology, and **compact-by-position**
/// otherwise; a missing entry falls back to [`default_distance`]. This is the
/// single rule used by `build_adjacent_nodes` and by
/// [`CpuTopology::distance`](crate::CpuTopology::distance).
#[inline]
pub(crate) fn distance_from_row(
    distances: &[u32],
    max_node_id: usize,
    to: NumaNodeId,
    to_index: usize,
    from_index: usize,
) -> u32 {
    let idx = if distances.len() > max_node_id {
        to.index()
    } else {
        to_index
    };
    distances
        .get(idx)
        .copied()
        .unwrap_or(default_distance(from_index, to_index))
}

/// Fills one source node's adjacency row into `out`, nearest first, returning
/// how many entries were written.
///
/// Each entry packs `(distance << 32) | to_index` into a `u64` so an in-place
/// `sort_unstable()` preserves the exact stable tie-breaking order of
/// `nodes.iter().enumerate()` without allocating merge-sort scratch memory.
#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(windows, target_os = "linux"))
))]
fn fill_adjacency_row(
    from_index: usize,
    from_node: &NumaNode,
    nodes: &[NumaNode],
    max_node_id: usize,
    out: &mut [u64],
) -> usize {
    let mut count = 0;
    for (to_index, to_node) in nodes.iter().enumerate() {
        if to_index != from_index {
            let distance = distance_from_row(
                &from_node.distances,
                max_node_id,
                to_node.id,
                to_index,
                from_index,
            );
            // `nodes.len()` is bounded by `MAX_NUMA_NODE_IDS` (1024), so
            // `to_index` always fits in the low 32 bits.
            #[allow(clippy::cast_possible_truncation)]
            let packed = (u64::from(distance) << 32) | u64::from(to_index as u32);
            out[count] = packed;
            count += 1;
        }
    }
    if count > 1 {
        out[..count].sort_unstable();
    }
    count
}

/// Builds the per-node adjacency list as a flat `Box<[NumaNodeId]>` of length
/// `node_count * (node_count - 1)`: for each source node, the other nodes
/// sorted by distance (closest first). Uses the explicit `distances` vector
/// when present, falling back to `default_distance` otherwise.
#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(windows, target_os = "linux"))
))]
#[must_use]
pub fn build_adjacent_nodes(nodes: &[NumaNode]) -> Box<[NumaNodeId]> {
    const STACK_LIMIT: usize = 128;

    let node_count = nodes.len();
    if node_count <= 1 {
        return Box::default();
    }
    if node_count == 2 {
        return Box::new([nodes[1].id, nodes[0].id]);
    }
    let max_node_id = nodes.iter().map(|node| node.id.index()).max().unwrap_or(0);
    let stride = node_count - 1;
    let mut flat = Vec::with_capacity(node_count * stride);
    if node_count <= STACK_LIMIT {
        let mut adjacent = [0u64; STACK_LIMIT];
        for (from_index, from_node) in nodes.iter().enumerate() {
            let count =
                fill_adjacency_row(from_index, from_node, nodes, max_node_id, &mut adjacent);
            for &packed in adjacent.iter().take(count) {
                #[allow(clippy::cast_possible_truncation)]
                let to_index = (packed as u32) as usize;
                flat.push(nodes[to_index].id);
            }
        }
    } else {
        let mut adjacent = vec![0u64; stride];
        for (from_index, from_node) in nodes.iter().enumerate() {
            let count =
                fill_adjacency_row(from_index, from_node, nodes, max_node_id, &mut adjacent);
            for &packed in adjacent.iter().take(count) {
                #[allow(clippy::cast_possible_truncation)]
                let to_index = (packed as u32) as usize;
                flat.push(nodes[to_index].id);
            }
        }
    }
    flat.into_boxed_slice()
}
