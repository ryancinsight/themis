//! `RelationProcessorCore` record walking for `GetLogicalProcessorInformationEx`.
//!
//! The walk is a pure function over the returned byte buffer, compiled on every
//! target so its fixtures run in every CI leg. Only the call that produces the
//! buffer is Windows-gated.
//!
//! Layout, from `winnt.h`, of one `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX`
//! record whose `Relationship` is `RelationProcessorCore`, at offsets from the
//! start of the record:
//!
//! ```text
//!  0  DWORD Relationship            (0 = RelationProcessorCore)
//!  4  DWORD Size                    (total record bytes, including this header)
//!  8  BYTE  Processor.Flags
//!  9  BYTE  Processor.EfficiencyClass
//! 10  BYTE  Processor.Reserved[20]
//! 30  WORD  Processor.GroupCount
//! 32  GROUP_AFFINITY Processor.GroupMask[GroupCount]
//! ```
//!
//! and of one `GROUP_AFFINITY` at offsets from its own start:
//!
//! ```text
//!  0  KAFFINITY Mask                (pointer-width; 8 bytes on 64-bit Windows)
//!  8  WORD      Group
//! 10  WORD      Reserved[3]
//! ```
//!
//! This walker reads the 64-bit `KAFFINITY` layout. The Windows entry point
//! reports absence rather than misreading a 32-bit buffer.

use crate::topology::MAX_PROCESSOR_ID;

/// `LOGICAL_PROCESSOR_RELATIONSHIP::RelationProcessorCore`.
pub(super) const RELATION_PROCESSOR_CORE: u32 = 0;

const RECORD_HEADER_BYTES: usize = 8;
const EFFICIENCY_CLASS_OFFSET: usize = 9;
const GROUP_COUNT_OFFSET: usize = 30;
const GROUP_MASK_OFFSET: usize = 32;
/// `GROUP_AFFINITY` size under a 64-bit `KAFFINITY`.
pub(super) const GROUP_AFFINITY_BYTES: usize = 16;
/// Logical processors addressed by one `KAFFINITY` mask, hence one group.
const PROCESSORS_PER_GROUP: usize = 64;
/// A core belongs to exactly one processor group, so `GroupCount` is 1 for a
/// `RelationProcessorCore` record. Accept a small excess rather than rejecting
/// a future record shape outright, but never an unbounded one.
const MAX_GROUPS_PER_CORE: usize = 64;
use crate::topology::cpu::detect::windows::MAX_BUFFER_BYTES;

/// One logical processor, the raw `EfficiencyClass` byte of its core, and
/// which core record it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::topology::cpu) struct ProcessorClass {
    /// Processor id in this crate's numbering: `group * 64 + bit`.
    pub(in crate::topology::cpu) processor: u32,
    /// The platform's raw class byte, higher meaning more performant.
    pub(in crate::topology::cpu) raw_class: u8,
    /// Ordinal of the `RelationProcessorCore` record in walk order. Every
    /// processor in one record is an SMT sibling of the others; the SMT axis
    /// reads this, the efficiency axis ignores it.
    pub(in crate::topology::cpu) core: u32,
}

const _: () =
    assert!(MAX_PROCESSOR_ID % PROCESSORS_PER_GROUP == 0 && MAX_PROCESSOR_ID.is_power_of_two());

/// Walks a `RelationProcessorCore` buffer into per-processor class bytes.
///
/// Returns `None` on a malformed buffer — a record shorter than its header, a
/// record running past the buffer, a zero or oversized `GroupCount`, or a
/// truncated affinity array. A malformed record is not skipped past: a partial
/// class table would be a fabricated split over the processors it did cover.
pub(in crate::topology::cpu) fn parse_processor_cores(bytes: &[u8]) -> Option<Vec<ProcessorClass>> {
    if bytes.is_empty() || bytes.len() > MAX_BUFFER_BYTES {
        return None;
    }
    let mut offset = 0usize;
    let raw_cap = (bytes.len() / 64).min(MAX_PROCESSOR_ID);
    let initial_cap = if raw_cap == 0 {
        0
    } else {
        raw_cap.next_power_of_two()
    };
    let mut entries = Vec::with_capacity(initial_cap);
    let mut seen = [0u64; MAX_PROCESSOR_ID / PROCESSORS_PER_GROUP];
    let mut core = 0u32;

    while offset < bytes.len() {
        let relationship = u32::from_ne_bytes(field::<4>(bytes, offset)?);
        let record_size =
            usize::try_from(u32::from_ne_bytes(field::<4>(bytes, offset + 4)?)).ok()?;
        if !(RECORD_HEADER_BYTES..=MAX_BUFFER_BYTES).contains(&record_size)
            || record_size > bytes.len().saturating_sub(offset)
        {
            return None;
        }
        if relationship == RELATION_PROCESSOR_CORE {
            let record = bytes.get(offset..offset.checked_add(record_size)?)?;
            parse_core_record(record, core, &mut seen, &mut entries)?;
            core = core.checked_add(1)?;
        }
        offset = offset.checked_add(record_size)?;
    }

    (!entries.is_empty()).then_some(entries)
}

fn parse_core_record(
    record: &[u8],
    core: u32,
    seen: &mut [u64; MAX_PROCESSOR_ID / PROCESSORS_PER_GROUP],
    entries: &mut Vec<ProcessorClass>,
) -> Option<()> {
    let raw_class = *record.get(EFFICIENCY_CLASS_OFFSET)?;
    let group_count = usize::from(u16::from_ne_bytes(field::<2>(record, GROUP_COUNT_OFFSET)?));
    if !(1..=MAX_GROUPS_PER_CORE).contains(&group_count) {
        return None;
    }

    let group_bytes = group_count.checked_mul(GROUP_AFFINITY_BYTES)?;
    if GROUP_MASK_OFFSET.checked_add(group_bytes)? > record.len() {
        return None;
    }

    let before = entries.len();
    for group_index in 0..group_count {
        let group_offset = GROUP_MASK_OFFSET + group_index * GROUP_AFFINITY_BYTES;
        let mut mask = u64::from_ne_bytes(field::<8>(record, group_offset)?);
        let group = usize::from(u16::from_ne_bytes(field::<2>(record, group_offset + 8)?));
        let group_base = group.checked_mul(PROCESSORS_PER_GROUP)?;
        while mask != 0 {
            let bit = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let processor = group_base.checked_add(bit)?;
            if processor >= MAX_PROCESSOR_ID {
                return None;
            }
            let word = seen.get_mut(processor / PROCESSORS_PER_GROUP)?;
            let proc_bit = 1u64 << (processor % PROCESSORS_PER_GROUP);
            if *word & proc_bit != 0 || entries.len() >= MAX_PROCESSOR_ID {
                return None;
            }
            *word |= proc_bit;
            entries.push(ProcessorClass {
                processor: u32::try_from(processor).ok()?,
                raw_class,
                core,
            });
        }
    }

    (entries.len() > before).then_some(())
}

fn field<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    bytes.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

/// Recorded `GetLogicalProcessorInformationEx` buffers used by the parser and
/// topology tests. Kept out of the test module itself so sibling modules can
/// drive the whole path from platform bytes to public accessor.
#[cfg(test)]
pub(in crate::topology::cpu) mod fixtures {
    use super::{GROUP_AFFINITY_BYTES, RELATION_PROCESSOR_CORE};

    /// `LOGICAL_PROCESSOR_RELATIONSHIP::RelationCache`, an unrelated record the
    /// same call family returns. Present in fixtures to prove the walker steps
    /// over what it does not own.
    const RELATION_CACHE: u32 = 2;

    /// The developer host from the incident this capability exists to prevent:
    /// 24 logical processors whose performance-core mask is `0xc03c03`, i.e.
    /// `{0, 1, 10, 11, 12, 13, 22, 23}` — deliberately not a contiguous low
    /// range. A consumer that assumed "the low ids are the performance cores"
    /// pinned to cpu 2, which is in fact one of the slowest processors on the
    /// part.
    pub(in crate::topology::cpu) const PERFORMANCE_MASK: u64 = 0xc0_3c03;

    /// Builds one `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` core record.
    pub(in crate::topology::cpu) fn core_record(raw_class: u8, groups: &[(u16, u64)]) -> Vec<u8> {
        let size = 32 + groups.len() * GROUP_AFFINITY_BYTES;
        let mut record = vec![0u8; size];
        record[0..4].copy_from_slice(&RELATION_PROCESSOR_CORE.to_ne_bytes());
        record[4..8].copy_from_slice(
            &u32::try_from(size)
                .expect("fixture size fits")
                .to_ne_bytes(),
        );
        record[8] = 1; // Flags: LTP_PC_SMT, ignored by the walker.
        record[9] = raw_class;
        record[30..32].copy_from_slice(
            &u16::try_from(groups.len())
                .expect("fixture fits")
                .to_ne_bytes(),
        );
        for (index, (group, mask)) in groups.iter().enumerate() {
            let base = 32 + index * GROUP_AFFINITY_BYTES;
            record[base..base + 8].copy_from_slice(&mask.to_ne_bytes());
            record[base + 8..base + 10].copy_from_slice(&group.to_ne_bytes());
        }
        record
    }

    /// A foreign record the walker must step over without interpreting.
    pub(in crate::topology::cpu) fn cache_record() -> Vec<u8> {
        let mut record = vec![0u8; 48];
        record[0..4].copy_from_slice(&RELATION_CACHE.to_ne_bytes());
        record[4..8].copy_from_slice(&48u32.to_ne_bytes());
        record[8] = 1; // Level.
        record
    }

    /// The 24-processor hybrid host, one single-threaded core per processor.
    pub(in crate::topology::cpu) fn hybrid_host_buffer() -> Vec<u8> {
        (0..24u32)
            .map(|processor| {
                let is_performance = PERFORMANCE_MASK & (1u64 << processor) != 0;
                core_record(u8::from(is_performance), &[(0, 1u64 << processor)])
            })
            .collect::<Vec<_>>()
            .concat()
    }

    /// Eight SMT cores of one class: 16 processors, no hybrid split.
    pub(in crate::topology::cpu) fn homogeneous_host_buffer() -> Vec<u8> {
        (0..8u32)
            .map(|core| core_record(0, &[(0, 0b11 << (core * 2))]))
            .collect::<Vec<_>>()
            .concat()
    }
}

#[cfg(test)]
mod tests;
