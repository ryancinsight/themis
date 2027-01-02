//! Windows logical-processor cache discovery.

use crate::topology::types::CacheLevel;
use crate::topology::MAX_PROCESSOR_ID;

#[cfg(any(windows, test))]
const RELATION_CACHE: u32 = 2;
const RECORD_HEADER_BYTES: usize = 8;
/// `PROCESSOR_CACHE_TYPE` offset within a `SYSTEM_LOGICAL_PROCESSOR_
/// INFORMATION_EX` cache record: the 8-byte record header, then
/// `CACHE_RELATIONSHIP`'s `Level`, `Associativity`, `LineSize`, and
/// `CacheSize` (1 + 1 + 2 + 4). The two fields either side of it are already
/// read at offsets 10 and 12, and `Reserved[18]` runs from 20 to the group
/// count at 38.
const CACHE_TYPE_OFFSET: usize = 16;
/// `PROCESSOR_CACHE_TYPE` discriminants (`winnt.h`).
const CACHE_UNIFIED: u32 = 0;
const CACHE_DATA: u32 = 2;
const CACHE_PREFIX_BYTES: usize = 32;
const GROUP_AFFINITY_BYTES: usize = 16;
const GROUP_MASK_OFFSET: usize = RECORD_HEADER_BYTES + CACHE_PREFIX_BYTES;
#[cfg(any(windows, test))]
use crate::topology::cpu::detect::windows::MAX_BUFFER_BYTES;
use crate::topology::cpu::detect::windows::MAX_GROUPS;

#[cfg(windows)]
pub(super) fn detect() -> Option<Box<[CacheLevel]>> {
    let buf = crate::topology::cpu::detect::windows::query_logical_processor_info(RELATION_CACHE)?;
    parse_records(buf.as_bytes())
}

#[cfg(any(windows, test))]
fn parse_records(bytes: &[u8]) -> Option<Box<[CacheLevel]>> {
    let mut offset = 0usize;
    let mut collector = super::CacheLevelCollector::new();
    while offset < bytes.len() {
        let relationship = u32::from_ne_bytes(field::<4>(bytes, offset)?);
        let record_size =
            usize::try_from(u32::from_ne_bytes(field::<4>(bytes, offset + 4)?)).ok()?;
        if !(RECORD_HEADER_BYTES..=MAX_BUFFER_BYTES).contains(&record_size)
            || record_size > bytes.len().saturating_sub(offset)
        {
            return None;
        }
        if relationship == RELATION_CACHE {
            let record = bytes.get(offset..offset + record_size)?;
            if let Some(level) = parse_cache_record(record) {
                if !collector.push(level) {
                    return None;
                }
            }
        }
        offset = offset.checked_add(record_size)?;
    }
    collector.finish()
}

fn parse_cache_record(record: &[u8]) -> Option<CacheLevel> {
    if record.len() < GROUP_MASK_OFFSET + GROUP_AFFINITY_BYTES {
        return None;
    }
    let level = u32::from(*record.get(RECORD_HEADER_BYTES)?);
    if !(1..=3).contains(&level) {
        return None;
    }
    let size_bytes = usize::try_from(u32::from_ne_bytes(field::<4>(record, 12)?)).ok()?;
    if size_bytes == 0 {
        return None;
    }

    // Report only caches that hold data. Windows reports an instruction cache
    // with the same `Level` as its sibling data cache, and this type is the
    // only field distinguishing them: on a split-L1 machine both arrive as
    // "level 1", differing only in size. A consumer reducing levels by `level`
    // then silently resolves L1 to whichever entry it happened to scan last.
    //
    // That is not hypothetical. On a hybrid Arrow Lake host this reported
    // 48 KiB (P-core L1d), 32 KiB (E-core L1d) and 64 KiB (L1i) all as level 1,
    // and leto's `CacheGeometry::l1_bytes` — a published figure meant for data
    // blocking — resolved to the 64 KiB instruction cache.
    //
    // Instruction and trace caches carry no data-placement meaning, which is
    // what this crate observes, so they are excluded rather than exposed. If a
    // consumer ever needs the distinction, publishing the type on `CacheLevel`
    // is a breaking change to a struct with public fields and belongs in its
    // own record.
    let cache_type = u32::from_ne_bytes(field::<4>(record, CACHE_TYPE_OFFSET)?);
    if cache_type != CACHE_UNIFIED && cache_type != CACHE_DATA {
        return None;
    }
    let line_size = usize::from(u16::from_ne_bytes(field::<2>(record, 10)?));
    let raw_group_count = usize::from(u16::from_ne_bytes(field::<2>(record, 38)?));
    // Pre-Windows 11 / Server 2022 (build 20348) kernels leave offset 38 inside
    // Reserved[20] as 0 and populate one GroupMask at offset 40 (matching hwloc).
    let group_count = if raw_group_count == 0 {
        1
    } else {
        raw_group_count
    };
    if group_count > MAX_GROUPS {
        return None;
    }

    let group_bytes = group_count.checked_mul(GROUP_AFFINITY_BYTES)?;
    let group_end = GROUP_MASK_OFFSET.checked_add(group_bytes)?;
    if group_end > record.len() {
        return None;
    }
    let mut shared_processors = Vec::new();
    for group_index in 0..group_count {
        let group_offset = GROUP_MASK_OFFSET + group_index * GROUP_AFFINITY_BYTES;
        let mut mask = u64::from_ne_bytes(field::<8>(record, group_offset)?);
        let group = u16::from_ne_bytes(field::<2>(record, group_offset + 8)?);
        let group_base = usize::from(group).checked_mul(64)?;
        shared_processors.reserve(mask.count_ones() as usize);
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let processor = group_base.checked_add(bit)?;
            if processor >= MAX_PROCESSOR_ID {
                return None;
            }
            shared_processors.push(u32::try_from(processor).ok()?);
        }
    }
    if shared_processors.is_empty() {
        return None;
    }
    if group_count > 1 {
        shared_processors.sort_unstable();
        shared_processors.dedup();
    }

    Some(CacheLevel {
        level,
        size_bytes,
        line_bytes: (line_size > 0).then_some(line_size),
        shared_processors: shared_processors.into_boxed_slice(),
    })
}

fn field<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    bytes.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::{parse_cache_record, CACHE_TYPE_OFFSET, GROUP_AFFINITY_BYTES, GROUP_MASK_OFFSET};

    const CACHE_INSTRUCTION: u32 = 1;
    const CACHE_TRACE: u32 = 3;

    /// Build one `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` cache record with a
    /// single-group affinity mask, mirroring the field offsets the parser reads.
    fn cache_record(level: u8, size_bytes: u32, line_size: u16, cache_type: u32) -> Vec<u8> {
        let record_size = GROUP_MASK_OFFSET + GROUP_AFFINITY_BYTES;
        let mut record = vec![0u8; record_size];
        record[0..4].copy_from_slice(&2u32.to_ne_bytes()); // RelationCache
        let size_field = u32::try_from(record_size).expect("record size fits in u32");
        record[4..8].copy_from_slice(&size_field.to_ne_bytes());
        record[8] = level;
        record[9] = 8; // associativity
        record[10..12].copy_from_slice(&line_size.to_ne_bytes());
        record[12..16].copy_from_slice(&size_bytes.to_ne_bytes());
        record[CACHE_TYPE_OFFSET..CACHE_TYPE_OFFSET + 4].copy_from_slice(&cache_type.to_ne_bytes());
        record[38..40].copy_from_slice(&1u16.to_ne_bytes()); // group count
        record[GROUP_MASK_OFFSET..GROUP_MASK_OFFSET + 8].copy_from_slice(&0b11u64.to_ne_bytes()); // processors 0 and 1
        record
    }

    #[test]
    fn data_and_unified_caches_are_reported() {
        let data = parse_cache_record(&cache_record(1, 49152, 64, super::CACHE_DATA))
            .expect("data cache is reported");
        assert_eq!(data.level, 1);
        assert_eq!(data.size_bytes, 49152);
        assert_eq!(data.line_bytes, Some(64));
        assert_eq!(&*data.shared_processors, &[0, 1]);

        let unified = parse_cache_record(&cache_record(3, 37_748_736, 64, super::CACHE_UNIFIED))
            .expect("unified cache is reported");
        assert_eq!(unified.level, 3);
        assert_eq!(unified.size_bytes, 37_748_736);
    }

    #[test]
    fn instruction_and_trace_caches_are_excluded() {
        // Windows reports the L1 instruction cache with the same `Level` as the
        // L1 data cache, so without this filter a level-keyed reduction can
        // resolve L1 to an instruction size.
        assert!(parse_cache_record(&cache_record(1, 65536, 64, CACHE_INSTRUCTION)).is_none());
        assert!(parse_cache_record(&cache_record(1, 65536, 64, CACHE_TRACE)).is_none());
    }

    #[test]
    fn a_split_l1_pair_resolves_to_the_data_cache_alone() {
        // The exact hybrid-host shape that produced the defect: a 48 KiB data
        // cache and a 64 KiB instruction cache, both level 1.
        let records = [
            cache_record(1, 49152, 64, super::CACHE_DATA),
            cache_record(1, 65536, 64, CACHE_INSTRUCTION),
        ];
        let reported: Vec<_> = records
            .iter()
            .filter_map(|record| parse_cache_record(record))
            .collect();
        assert_eq!(reported.len(), 1, "only the data cache survives");
        assert_eq!(reported[0].size_bytes, 49152);
    }

    #[test]
    fn pre_20348_zero_group_count_reads_single_mask() {
        let mut record = cache_record(3, 33_554_432, 64, super::CACHE_UNIFIED);
        record[38..40].copy_from_slice(&0u16.to_ne_bytes()); // Reserved[20] on Win10/Server 2019
        record[GROUP_MASK_OFFSET..GROUP_MASK_OFFSET + 8].copy_from_slice(&0xFFu64.to_ne_bytes());
        let level = parse_cache_record(&record).expect("pre-20348 single-mask layout succeeds");
        assert_eq!(level.level, 3);
        assert_eq!(level.size_bytes, 33_554_432);
        assert_eq!(&*level.shared_processors, &[0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn oversized_group_count_is_rejected() {
        let mut record = cache_record(3, 33_554_432, 64, super::CACHE_UNIFIED);
        let too_many = u16::try_from(super::MAX_GROUPS + 1).expect("fits in u16");
        record[38..40].copy_from_slice(&too_many.to_ne_bytes());
        assert!(parse_cache_record(&record).is_none());
    }

    #[test]
    fn multigroup_cache_sorts_and_dedups_and_rejects_out_of_range() {
        let record_size = GROUP_MASK_OFFSET + 2 * GROUP_AFFINITY_BYTES;
        let mut record = vec![0u8; record_size];
        record[0..4].copy_from_slice(&2u32.to_ne_bytes());
        let size_field = u32::try_from(record_size).expect("record size fits in u32");
        record[4..8].copy_from_slice(&size_field.to_ne_bytes());
        record[8] = 3;
        record[10..12].copy_from_slice(&64u16.to_ne_bytes());
        record[12..16].copy_from_slice(&33_554_432u32.to_ne_bytes());
        record[CACHE_TYPE_OFFSET..CACHE_TYPE_OFFSET + 4]
            .copy_from_slice(&super::CACHE_UNIFIED.to_ne_bytes());
        record[38..40].copy_from_slice(&2u16.to_ne_bytes());
        // Group 1 first, then group 0 with overlap to verify sort + dedup.
        record[GROUP_MASK_OFFSET..GROUP_MASK_OFFSET + 8].copy_from_slice(&0b11u64.to_ne_bytes());
        record[GROUP_MASK_OFFSET + 8..GROUP_MASK_OFFSET + 10].copy_from_slice(&1u16.to_ne_bytes());
        let second = GROUP_MASK_OFFSET + GROUP_AFFINITY_BYTES;
        record[second..second + 8].copy_from_slice(&0b10u64.to_ne_bytes());
        record[second + 8..second + 10].copy_from_slice(&0u16.to_ne_bytes());
        let level = parse_cache_record(&record).expect("valid multi-group cache");
        assert_eq!(&*level.shared_processors, &[1, 64, 65]);

        // Group 512 puts processor 32768 out of range — must reject entire record.
        record[second + 8..second + 10].copy_from_slice(&512u16.to_ne_bytes());
        assert!(parse_cache_record(&record).is_none());
    }

    #[test]
    fn aligned_group_and_buffer_bounds_match_max_processor_id() {
        use crate::topology::cpu::detect::windows::MAX_BUFFER_BYTES;
        use crate::topology::MAX_PROCESSOR_ID;

        assert_eq!(super::MAX_GROUPS, MAX_PROCESSOR_ID / 64);
        assert_eq!(super::MAX_GROUPS, 512);
        assert_eq!(MAX_BUFFER_BYTES, 8 * 1024 * 1024);

        let last_group = u16::try_from(super::MAX_GROUPS - 1).expect("fits in u16");
        let mut record = cache_record(3, 33_554_432, 64, super::CACHE_UNIFIED);
        record[GROUP_MASK_OFFSET..GROUP_MASK_OFFSET + 8].copy_from_slice(&1u64.to_ne_bytes());
        record[GROUP_MASK_OFFSET + 8..GROUP_MASK_OFFSET + 10]
            .copy_from_slice(&last_group.to_ne_bytes());
        let level = parse_cache_record(&record).expect("highest valid group succeeds");
        assert_eq!(&*level.shared_processors, &[u32::from(last_group) * 64]);
    }

    #[test]
    fn parse_records_deduplicates_overlapping_records_linearly() {
        use std::time::Instant;

        let count = 4_096u32;
        let record_size = GROUP_MASK_OFFSET + GROUP_AFFINITY_BYTES;
        let mut stream = Vec::with_capacity(count as usize * 2 * record_size);
        for k in 0..count {
            let mut rec = cache_record(3, 8 * 1024 * 1024 + k, 64, super::CACHE_UNIFIED);
            // Share processor 0 across every record while varying the group/bit.
            rec[GROUP_MASK_OFFSET..GROUP_MASK_OFFSET + 8]
                .copy_from_slice(&(1u64 | (1u64 << ((k % 63) + 1))).to_ne_bytes());
            stream.extend_from_slice(&rec);
            stream.extend_from_slice(&rec);
        }

        let start = Instant::now();
        let levels = super::parse_records(&stream).expect("valid overlapping stream");
        let elapsed = start.elapsed();
        assert_eq!(levels.len(), count as usize);
        assert!(
            elapsed.as_millis() < 250,
            "4096 overlapping Windows records + duplicates took {elapsed:?}"
        );
    }

    #[test]
    fn parse_records_rejects_streams_exceeding_total_shared_processor_cap() {
        use crate::topology::cpu::cache::MAX_TOTAL_SHARED_PROCESSOR_ENTRIES;

        let group_count = 16usize; // 1024 processors per record
        let record_size = GROUP_MASK_OFFSET + group_count * GROUP_AFFINITY_BYTES;
        let max_records = MAX_TOTAL_SHARED_PROCESSOR_ENTRIES / (group_count * 64);
        let mut stream = Vec::with_capacity((max_records + 1) * record_size);
        for i in 0..=max_records {
            let mut rec = vec![0u8; record_size];
            rec[0..4].copy_from_slice(&2u32.to_ne_bytes());
            let size_field = u32::try_from(record_size).expect("record size fits in u32");
            rec[4..8].copy_from_slice(&size_field.to_ne_bytes());
            rec[8] = 3;
            rec[10..12].copy_from_slice(&64u16.to_ne_bytes());
            let cache_size = u32::try_from(1024 + i).expect("cache size fits in u32");
            rec[12..16].copy_from_slice(&cache_size.to_ne_bytes());
            rec[CACHE_TYPE_OFFSET..CACHE_TYPE_OFFSET + 4]
                .copy_from_slice(&super::CACHE_UNIFIED.to_ne_bytes());
            let groups_field = u16::try_from(group_count).expect("group count fits in u16");
            rec[38..40].copy_from_slice(&groups_field.to_ne_bytes());
            for g in 0..group_count {
                let offset = GROUP_MASK_OFFSET + g * GROUP_AFFINITY_BYTES;
                rec[offset..offset + 8].copy_from_slice(&u64::MAX.to_ne_bytes());
                let group_id = u16::try_from(g).expect("group id fits in u16");
                rec[offset + 8..offset + 10].copy_from_slice(&group_id.to_ne_bytes());
            }
            stream.extend_from_slice(&rec);
        }
        assert!(super::parse_records(&stream).is_none());
    }
}
