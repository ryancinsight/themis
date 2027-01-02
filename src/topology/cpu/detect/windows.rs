//! Windows NUMA API CPU topology detection.

#[cfg(windows)]
use super::super::{
    build_default_distance_row, build_processor_to_node, detect_cache_levels,
    logical_processor_count, CpuTopology,
};
#[cfg(windows)]
use crate::law::{MemoryTier, NumaNodeId, TopologyEpoch};
#[cfg(windows)]
use crate::topology::types::NumaNode;
use crate::topology::{MAX_NUMA_NODE_IDS, MAX_PROCESSOR_ID};
#[cfg(windows)]
use std::ffi::c_void;

#[cfg(any(test, windows))]
const RELATION_NUMA_NODE: u32 = 1;
#[cfg(windows)]
const RELATION_NUMA_NODE_EX: u32 = 6;
#[cfg(any(test, windows))]
pub(in crate::topology::cpu) const MAX_BUFFER_BYTES: usize = MAX_PROCESSOR_ID * 256;
#[cfg(any(test, windows))]
pub(in crate::topology::cpu) const PROCESSORS_PER_GROUP: usize = 64;
#[cfg(any(test, windows))]
pub(in crate::topology::cpu) const MAX_GROUPS: usize = MAX_PROCESSOR_ID / PROCESSORS_PER_GROUP;
#[cfg(any(test, windows))]
pub(in crate::topology::cpu) const RECORD_HEADER_BYTES: usize = 8;
#[cfg(any(test, windows))]
const NODE_NUMBER_OFFSET: usize = 8;
#[cfg(any(test, windows))]
const GROUP_COUNT_OFFSET: usize = 30;
#[cfg(any(test, windows))]
const GROUP_MASK_OFFSET: usize = 32;
#[cfg(any(test, windows))]
pub(in crate::topology::cpu) const GROUP_AFFINITY_BYTES: usize = 16;

#[cfg(any(test, windows))]
pub(in crate::topology::cpu) fn field<const N: usize>(
    bytes: &[u8],
    offset: usize,
) -> Option<[u8; N]> {
    bytes.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

/// Walks `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` records in `bytes`,
/// enforcing the crate's buffer and record-size bounds uniformly and invoking
/// `on_record` for each record matching `expected_relationship`.
#[cfg(any(test, windows))]
pub(in crate::topology::cpu) fn visit_slpi_ex_records<F>(
    bytes: &[u8],
    expected_relationship: u32,
    mut on_record: F,
) -> Option<()>
where
    F: FnMut(&[u8]) -> Option<()>,
{
    if bytes.is_empty() || bytes.len() > MAX_BUFFER_BYTES {
        return None;
    }
    let mut offset = 0usize;
    while offset < bytes.len() {
        let relationship = u32::from_ne_bytes(field::<4>(bytes, offset)?);
        let record_size =
            usize::try_from(u32::from_ne_bytes(field::<4>(bytes, offset + 4)?)).ok()?;
        if !(RECORD_HEADER_BYTES..=MAX_BUFFER_BYTES).contains(&record_size)
            || record_size > bytes.len().saturating_sub(offset)
        {
            return None;
        }
        let end = offset.checked_add(record_size)?;
        if relationship == expected_relationship {
            on_record(bytes.get(offset..end)?)?;
        }
        offset = end;
    }
    Some(())
}

/// Walks `group_count` consecutive 64-bit `GROUP_AFFINITY` entries starting at
/// `group_mask_offset`, rejecting out-of-range group counts, truncated arrays,
/// or flattened processor IDs at or beyond [`MAX_PROCESSOR_ID`].
#[cfg(any(test, windows))]
pub(in crate::topology::cpu) fn visit_group_affinity_processors<F>(
    record: &[u8],
    group_mask_offset: usize,
    group_count: usize,
    max_groups: usize,
    mut on_processor: F,
) -> Option<()>
where
    F: FnMut(u32) -> Option<()>,
{
    if group_count == 0 || group_count > max_groups {
        return None;
    }
    let group_bytes = group_count.checked_mul(GROUP_AFFINITY_BYTES)?;
    let group_end = group_mask_offset.checked_add(group_bytes)?;
    if group_end > record.len() {
        return None;
    }
    for group_index in 0..group_count {
        let group_offset = group_mask_offset + group_index * GROUP_AFFINITY_BYTES;
        let mut mask = u64::from_ne_bytes(field::<8>(record, group_offset)?);
        let group = usize::from(u16::from_ne_bytes(field::<2>(record, group_offset + 8)?));
        let group_base = group.checked_mul(PROCESSORS_PER_GROUP)?;
        while mask != 0 {
            let bit = usize::try_from(mask.trailing_zeros()).ok()?;
            mask &= mask - 1;
            let processor = group_base.checked_add(bit)?;
            if processor >= MAX_PROCESSOR_ID {
                return None;
            }
            on_processor(u32::try_from(processor).ok()?)?;
        }
    }
    Some(())
}

/// Parses `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` records returned by
/// `GetLogicalProcessorInformationEx` for `RelationNumaNodeEx` (6) or
/// `RelationNumaNode` (1).
///
/// Even when queried with `RelationNumaNodeEx`, Windows stamps every output
/// record's `Relationship` header with `RelationNumaNode` (1). Records with
/// `GroupCount == 0` are treated as single-group legacy records (`1`).
///
/// Returns `None` on malformed/truncated buffers, out-of-range node or
/// processor IDs, or duplicate node IDs. Overlapping processor claims across
/// nodes are pruned from later nodes (ordered by `NodeNumber`) so callers
/// never construct a self-contradicting snapshot.
#[cfg(any(test, windows))]
pub(super) fn parse_numa_nodes(bytes: &[u8]) -> Option<Vec<(u32, Box<[u32]>)>> {
    let mut nodes: Vec<(u32, Vec<u32>)> = Vec::new();
    visit_slpi_ex_records(bytes, RELATION_NUMA_NODE, |record| {
        let node_id = u32::from_ne_bytes(field::<4>(record, NODE_NUMBER_OFFSET)?);
        if (node_id as usize) >= MAX_NUMA_NODE_IDS {
            return None;
        }
        let raw_group_count =
            usize::from(u16::from_ne_bytes(field::<2>(record, GROUP_COUNT_OFFSET)?));
        let group_count = if raw_group_count == 0 {
            1
        } else {
            raw_group_count
        };
        let mut processors = Vec::new();
        visit_group_affinity_processors(
            record,
            GROUP_MASK_OFFSET,
            group_count,
            MAX_GROUPS,
            |processor| {
                processors.push(processor);
                Some(())
            },
        )?;
        if processors.is_empty() {
            return Some(());
        }
        if group_count > 1 {
            processors.sort_unstable();
            processors.dedup();
        }
        nodes.push((node_id, processors));
        Some(())
    })?;

    if nodes.is_empty() {
        return None;
    }

    nodes.sort_unstable_by_key(|(node_id, _)| *node_id);
    for pair in nodes.windows(2) {
        if pair[0].0 == pair[1].0 {
            return None;
        }
    }

    let mut claimed = super::ProcessorClaimSet::new();
    let mut resolved = Vec::with_capacity(nodes.len());
    for (node_id, mut processors) in nodes {
        claimed.retain_unclaimed(&mut processors);
        if !processors.is_empty() {
            resolved.push((node_id, processors.into_boxed_slice()));
        }
    }

    (!resolved.is_empty()).then_some(resolved)
}

/// 8-byte aligned Win32 reply buffer exposing the initialized prefix directly
/// without allocating and copying into a second `Vec<u8>`.
#[cfg(windows)]
pub(in crate::topology::cpu) struct AlignedQueryBuffer {
    words: Vec<u64>,
    len: usize,
}

#[cfg(windows)]
impl AlignedQueryBuffer {
    #[inline]
    pub(in crate::topology::cpu) fn as_bytes(&self) -> &[u8] {
        // SAFETY: `words` is a live `Vec<u64>` (fully initialized, no padding),
        // and `query_logical_processor_info` guarantees `self.len <= self.words.len() * 8`.
        unsafe { core::slice::from_raw_parts(self.words.as_ptr().cast::<u8>(), self.len) }
    }
}

#[cfg(windows)]
pub(in crate::topology::cpu) fn query_logical_processor_info(
    relationship: u32,
) -> Option<AlignedQueryBuffer> {
    // SAFETY: Matches the Win32 signature for `GetLogicalProcessorInformationEx`
    // in `winnt.h`: `LOGICAL_PROCESSOR_RELATIONSHIP` (`u32`), output buffer
    // pointer, in/out `PDWORD`, `BOOL` return value.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalProcessorInformationEx(
            relationship_type: u32,
            buffer: *mut c_void,
            returned_length: *mut u32,
        ) -> i32;
    }

    let mut returned_length = 0u32;
    // SAFETY: Null buffer with valid out-length requests the required byte count.
    let first_call = unsafe {
        GetLogicalProcessorInformationEx(
            relationship,
            core::ptr::null_mut(),
            core::ptr::addr_of_mut!(returned_length),
        )
    };
    if first_call != 0 {
        return None;
    }
    let buffer_length = usize::try_from(returned_length).ok()?;
    if buffer_length == 0 || buffer_length > MAX_BUFFER_BYTES {
        return None;
    }

    let mut words = vec![0u64; buffer_length.div_ceil(8)];
    // SAFETY: `words` is 8-byte aligned and writable for at least `buffer_length`
    // bytes as reported by the sizing call above.
    let second_call = unsafe {
        GetLogicalProcessorInformationEx(
            relationship,
            words.as_mut_ptr().cast(),
            core::ptr::addr_of_mut!(returned_length),
        )
    };
    if second_call == 0 {
        return None;
    }
    let used = usize::try_from(returned_length).ok()?;
    if used > buffer_length {
        return None;
    }
    Some(AlignedQueryBuffer { words, len: used })
}

#[cfg(windows)]
fn build_extras(logical_processors: usize) -> Option<Box<super::super::topology::CpuExtras>> {
    let cache_levels = detect_cache_levels(logical_processors);
    let (efficiency_classes, core_ids) =
        super::super::efficiency::windows::core_records().map_or((None, None), |buf| {
            let bytes = buf.as_bytes();
            (
                super::super::efficiency::classes_from_processor_records(bytes, logical_processors),
                super::super::smt::cores_from_processor_records(bytes, logical_processors),
            )
        });
    super::super::topology::CpuExtras::from_parts(cache_levels, efficiency_classes, core_ids)
}

#[cfg(windows)]
fn single_node_with_metadata(logical_processors: usize) -> CpuTopology {
    let count = logical_processors.clamp(1, MAX_PROCESSOR_ID);
    let mut topology = CpuTopology::single_node(count);
    topology.extras = build_extras(count);
    topology
}

// `CpuTopology::detect` exposes `Option<CpuTopology>` publicly: it models
// "no backend could produce a topology". Every current backend resolves to at
// least a single-node snapshot, but diverging one backend's signature would
// fork the seam that public contract sits on.
#[cfg(windows)]
#[expect(
    clippy::unnecessary_wraps,
    reason = "platform detect backends share the Option-returning contract of CpuTopology::detect"
)]
pub(super) fn detect() -> Option<CpuTopology> {
    let parsed = query_logical_processor_info(RELATION_NUMA_NODE_EX)
        .and_then(|buf| parse_numa_nodes(buf.as_bytes()))
        .or_else(|| {
            query_logical_processor_info(RELATION_NUMA_NODE)
                .and_then(|buf| parse_numa_nodes(buf.as_bytes()))
        });

    let Some(nodes) = parsed else {
        return Some(single_node_with_metadata(logical_processor_count()));
    };

    let node_count = nodes.len();
    let mut numa_nodes = Vec::with_capacity(node_count);
    let mut processor_node_pairs = Vec::new();
    let mut logical_processors = 0usize;

    for (from_index, (raw_node, processors)) in nodes.into_iter().enumerate() {
        let node_id = NumaNodeId::new(raw_node);
        for &processor in &processors {
            processor_node_pairs.push((processor, node_id));
            logical_processors = logical_processors.max(processor as usize + 1);
        }
        numa_nodes.push(NumaNode {
            id: node_id,
            processors,
            distances: build_default_distance_row(node_count, from_index),
            memory_tier: MemoryTier::Dram,
        });
    }

    let logical_processors = logical_processors.clamp(1, MAX_PROCESSOR_ID);
    let is_uniform_node_zero =
        super::super::topology::is_uniform_node_zero(&numa_nodes, logical_processors);
    let processor_to_node = (!is_uniform_node_zero)
        .then(|| build_processor_to_node(logical_processors, &processor_node_pairs));
    Some(CpuTopology::from_tables(
        TopologyEpoch::INITIAL,
        numa_nodes.into_boxed_slice(),
        processor_to_node,
        logical_processors,
        build_extras(logical_processors),
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        parse_numa_nodes, GROUP_AFFINITY_BYTES, GROUP_COUNT_OFFSET, GROUP_MASK_OFFSET,
        NODE_NUMBER_OFFSET, RELATION_NUMA_NODE,
    };

    fn numa_record(node_id: u32, group_count_field: u16, masks: &[(u16, u64)]) -> Vec<u8> {
        let size = GROUP_MASK_OFFSET + masks.len() * GROUP_AFFINITY_BYTES;
        let mut record = vec![0u8; size];
        record[0..4].copy_from_slice(&RELATION_NUMA_NODE.to_ne_bytes());
        record[4..8].copy_from_slice(&u32::try_from(size).expect("fits u32").to_ne_bytes());
        record[NODE_NUMBER_OFFSET..NODE_NUMBER_OFFSET + 4].copy_from_slice(&node_id.to_ne_bytes());
        record[GROUP_COUNT_OFFSET..GROUP_COUNT_OFFSET + 2]
            .copy_from_slice(&group_count_field.to_ne_bytes());
        for (i, &(group, mask)) in masks.iter().enumerate() {
            let off = GROUP_MASK_OFFSET + i * GROUP_AFFINITY_BYTES;
            record[off..off + 8].copy_from_slice(&mask.to_ne_bytes());
            record[off + 8..off + 10].copy_from_slice(&group.to_ne_bytes());
        }
        record
    }

    #[test]
    fn parses_multi_group_numa_node_past_64_processors() {
        let mut buf = numa_record(1, 2, &[(1, 0b101), (0, 0b11)]);
        buf.extend(numa_record(0, 1, &[(2, 0b1)]));

        let nodes = parse_numa_nodes(&buf).expect("multi-group parse succeeds");
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].0, 0);
        assert_eq!(&*nodes[0].1, &[128]);
        assert_eq!(nodes[1].0, 1);
        assert_eq!(&*nodes[1].1, &[0, 1, 64, 66]);
    }

    #[test]
    fn legacy_group_count_zero_reads_single_group() {
        let buf = numa_record(0, 0, &[(0, 0b1010)]);
        let nodes = parse_numa_nodes(&buf).expect("legacy parse succeeds");
        assert_eq!(nodes.len(), 1);
        assert_eq!(&*nodes[0].1, &[1, 3]);
    }

    #[test]
    fn empty_node_record_is_skipped() {
        let mut buf = numa_record(0, 1, &[(0, 0)]);
        buf.extend(numa_record(1, 1, &[(0, 0b1)]));
        let nodes = parse_numa_nodes(&buf).expect("non-empty node survives");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].0, 1);
    }

    #[test]
    fn truncated_record_and_duplicate_node_id_are_rejected() {
        let mut truncated = numa_record(0, 2, &[(0, 1)]);
        assert!(parse_numa_nodes(&truncated).is_none());
        truncated.pop();
        assert!(parse_numa_nodes(&truncated).is_none());

        let mut dup = numa_record(0, 1, &[(0, 0b1)]);
        dup.extend(numa_record(0, 1, &[(0, 0b10)]));
        assert!(parse_numa_nodes(&dup).is_none());
    }

    #[test]
    fn overlapping_masks_keep_lower_node_claim() {
        let mut buf = numa_record(0, 1, &[(0, 0b111)]);
        buf.extend(numa_record(1, 1, &[(0, 0b1100)]));
        let nodes = parse_numa_nodes(&buf).expect("overlap pruned");
        assert_eq!(&*nodes[0].1, &[0, 1, 2]);
        assert_eq!(&*nodes[1].1, &[3]);
    }

    #[test]
    fn oversized_record_size_is_rejected() {
        use super::MAX_BUFFER_BYTES;

        let mut buf = numa_record(0, 1, &[(0, 0b1)]);
        let oversized = u32::try_from(MAX_BUFFER_BYTES + 8).expect("fits u32");
        buf[4..8].copy_from_slice(&oversized.to_ne_bytes());
        assert!(parse_numa_nodes(&buf).is_none());

        let too_large_buf = vec![0u8; MAX_BUFFER_BYTES + 1];
        assert!(parse_numa_nodes(&too_large_buf).is_none());
    }
}
