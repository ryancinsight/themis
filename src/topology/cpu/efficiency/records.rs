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

use crate::topology::cpu::detect::windows::{
    field, visit_group_affinity_processors, visit_slpi_ex_records, PROCESSORS_PER_GROUP,
};
use crate::topology::MAX_PROCESSOR_ID;

/// `LOGICAL_PROCESSOR_RELATIONSHIP::RelationProcessorCore`.
pub(super) const RELATION_PROCESSOR_CORE: u32 = 0;

const EFFICIENCY_CLASS_OFFSET: usize = 9;
const GROUP_COUNT_OFFSET: usize = 30;
const GROUP_MASK_OFFSET: usize = 32;
/// A core belongs to exactly one processor group, so `GroupCount` is 1 for a
/// `RelationProcessorCore` record. Accept a small excess rather than rejecting
/// a future record shape outright, but never an unbounded one.
const MAX_GROUPS_PER_CORE: usize = 64;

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

/// Streams a `RelationProcessorCore` buffer into `on_entry` without allocating
/// an intermediate `Vec<ProcessorClass>`.
///
/// Returns `None` on a malformed buffer — a record shorter than its header, a
/// record running past the buffer, a zero or oversized `GroupCount`, a
/// truncated affinity array, or duplicate/out-of-range processors.
pub(in crate::topology::cpu) fn visit_processor_cores<F>(
    bytes: &[u8],
    mut on_entry: F,
) -> Option<()>
where
    F: FnMut(ProcessorClass) -> Option<()>,
{
    let mut seen = [0u64; MAX_PROCESSOR_ID / PROCESSORS_PER_GROUP];
    let mut total_entries = 0usize;
    let mut core = 0u32;

    visit_slpi_ex_records(bytes, RELATION_PROCESSOR_CORE, |record| {
        let raw_class = *record.get(EFFICIENCY_CLASS_OFFSET)?;
        let group_count = usize::from(u16::from_ne_bytes(field::<2>(record, GROUP_COUNT_OFFSET)?));
        let before = total_entries;
        visit_group_affinity_processors(
            record,
            GROUP_MASK_OFFSET,
            group_count,
            MAX_GROUPS_PER_CORE,
            |processor| {
                let proc_idx = usize::try_from(processor).ok()?;
                let word = seen.get_mut(proc_idx / PROCESSORS_PER_GROUP)?;
                let proc_bit = 1u64 << (proc_idx % PROCESSORS_PER_GROUP);
                if *word & proc_bit != 0 || total_entries >= MAX_PROCESSOR_ID {
                    return None;
                }
                *word |= proc_bit;
                total_entries += 1;
                on_entry(ProcessorClass {
                    processor,
                    raw_class,
                    core,
                })
            },
        )?;
        if total_entries == before {
            return None;
        }
        core = core.checked_add(1)?;
        Some(())
    })?;

    (total_entries > 0).then_some(())
}

/// Walks a `RelationProcessorCore` buffer into per-processor class bytes for
/// unit tests.
#[cfg(test)]
pub(in crate::topology::cpu) fn parse_processor_cores(bytes: &[u8]) -> Option<Vec<ProcessorClass>> {
    let mut entries = Vec::new();
    visit_processor_cores(bytes, |entry| {
        entries.push(entry);
        Some(())
    })?;
    Some(entries)
}

/// Recorded `GetLogicalProcessorInformationEx` buffers used by the parser and
/// topology tests. Kept out of the test module itself so sibling modules can
/// drive the whole path from platform bytes to public accessor.
#[cfg(test)]
pub(in crate::topology::cpu) mod fixtures {
    use super::RELATION_PROCESSOR_CORE;
    use crate::topology::cpu::detect::windows::GROUP_AFFINITY_BYTES;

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
