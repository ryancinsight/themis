//! SMT sibling discovery: which logical processors share a physical core.
//!
//! Windows reports it in the same `RelationProcessorCore` records the
//! efficiency axis walks: every processor in one record is a thread of that
//! core. Linux reports it per processor at
//! `/sys/devices/system/cpu/cpuN/topology/thread_siblings_list`.
//!
//! Both reduce to one core ordinal per processor, then to dense [`CoreId`]s
//! assigned in ascending order of each core's lowest processor. The assembly
//! is pure; its Linux and Windows fixtures exercise it without reading host
//! topology. A host that reports nothing usable is `None`, never a guessed
//! "one thread per core".

use crate::topology::types::CoreId;
use crate::topology::MAX_PROCESSOR_ID;

/// Detects the per-processor core table for `0..logical_processors`.
///
/// `None` means the platform reported nothing usable, or reported a table that
/// does not cover exactly `0..logical_processors`. A host without SMT is a
/// present table with one processor per core, not absence.
#[cfg(target_os = "linux")]
pub(crate) fn detect_core_ids_from(
    cpu_root: &std::path::Path,
    logical_processors: usize,
) -> Option<Box<[CoreId]>> {
    linux::detect_from(cpu_root, logical_processors)
}

#[cfg(windows)]
pub(in crate::topology::cpu) fn detect_core_ids_from_entries(
    entries: &[super::efficiency::records::ProcessorClass],
    logical_processors: usize,
) -> Option<Box<[CoreId]>> {
    cores_from_processor_entries(entries, logical_processors)
}

/// Assembles parsed Windows `RelationProcessorCore` entries into a core table.
#[cfg(any(test, windows))]
fn cores_from_processor_entries(
    entries: &[super::efficiency::records::ProcessorClass],
    logical_processors: usize,
) -> Option<Box<[CoreId]>> {
    const UNSET: u32 = u32::MAX;
    if logical_processors == 0 || logical_processors > MAX_PROCESSOR_ID {
        return None;
    }
    let mut raw = vec![UNSET; logical_processors];
    let mut filled = 0usize;
    for &entry in entries {
        let slot = raw.get_mut(usize::try_from(entry.processor).ok()?)?;
        if *slot == UNSET {
            *slot = entry.core;
            filled += 1;
        } else if *slot != entry.core {
            return None;
        }
    }
    if filled != logical_processors {
        return None;
    }
    dense_core_ids(&raw)
}

/// Assembles Windows `RelationProcessorCore` records into a core table.
///
/// Every processor named by one record shares that record's core. Returns
/// `None` when the walk fails, when a processor appears in two records, or when
/// the records do not cover exactly `0..logical_processors`: the same coverage
/// rule the efficiency axis applies, for the same reason. A partial table would
/// fabricate "distinct cores" over the processors it missed.
#[cfg(test)]
fn cores_from_processor_records(bytes: &[u8], logical_processors: usize) -> Option<Box<[CoreId]>> {
    if logical_processors == 0 || logical_processors > MAX_PROCESSOR_ID {
        return None;
    }
    let entries = super::efficiency::records::parse_processor_cores(bytes)?;
    cores_from_processor_entries(&entries, logical_processors)
}

/// Strictly parses a decimal processor id token containing only ASCII digits.
#[cfg(all(feature = "std", any(target_os = "linux", all(test, windows))))]
fn parse_strict_cpu_id(token: &str) -> Option<u32> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    token.parse::<u32>().ok()
}

/// Strictly parses a Linux `thread_siblings_list` value into `out_members`,
/// deduplicating on the fly via `seen_stamp`/`stamp` and returning the minimum
/// processor id seen.
///
/// Rejects empty tokens, non-digit characters, reversed ranges, out-of-range
/// IDs (`>= logical_processors`), and lists expanding past `MAX_PROCESSOR_ID`.
#[cfg(all(feature = "std", any(target_os = "linux", all(test, windows))))]
fn parse_strict_sibling_list_into(
    input: &str,
    logical_processors: usize,
    stamp: u32,
    seen_stamp: &mut [u32],
    out_members: &mut Vec<u32>,
) -> Option<u32> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    out_members.clear();
    let mut expanded_count = 0usize;
    let mut min_id = u32::MAX;
    for raw_part in trimmed.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            return None;
        }
        let (start, end) = if let Some((start_s, end_s)) = part.split_once('-') {
            let start = parse_strict_cpu_id(start_s)?;
            let end = parse_strict_cpu_id(end_s)?;
            if start > end {
                return None;
            }
            (start, end)
        } else {
            let id = parse_strict_cpu_id(part)?;
            (id, id)
        };
        if usize::try_from(end).ok()? >= logical_processors {
            return None;
        }
        let count = usize::try_from(end.checked_sub(start)?.checked_add(1)?).ok()?;
        expanded_count = expanded_count.checked_add(count)?;
        if expanded_count > MAX_PROCESSOR_ID {
            return None;
        }
        for id in start..=end {
            let idx = usize::try_from(id).ok()?;
            let slot = seen_stamp.get_mut(idx)?;
            if *slot != stamp {
                *slot = stamp;
                out_members.push(id);
                if id < min_id {
                    min_id = id;
                }
            }
        }
    }
    (!out_members.is_empty()).then_some(min_id)
}

/// Single-pass partition verifier for Linux `thread_siblings_list` rows.
///
/// Consumes lists strictly in ascending processor order `0..logical_processors`
/// using `O(P)` memory (three `u32` arrays plus one reusable scratch buffer)
/// and `O(sum(|list_p|))` time. Each row must include its own processor, name
/// only processors below `logical_processors`, and agree identically with the
/// equivalence class established by its minimum processor id.
#[cfg(all(feature = "std", any(target_os = "linux", all(test, windows))))]
struct SiblingPartitionBuilder {
    logical_processors: usize,
    leader: Vec<u32>,
    expected_size: Vec<u32>,
    seen_stamp: Vec<u32>,
    members: Vec<u32>,
}

#[cfg(all(feature = "std", any(target_os = "linux", all(test, windows))))]
impl SiblingPartitionBuilder {
    const UNSET: u32 = u32::MAX;

    fn new(logical_processors: usize) -> Option<Self> {
        if logical_processors == 0 || logical_processors > MAX_PROCESSOR_ID {
            return None;
        }
        Some(Self {
            logical_processors,
            leader: vec![Self::UNSET; logical_processors],
            expected_size: vec![0; logical_processors],
            seen_stamp: vec![0; logical_processors],
            members: Vec::new(),
        })
    }

    fn push_list(&mut self, processor: usize, input: &str) -> Option<()> {
        let stamp = u32::try_from(processor.checked_add(1)?).ok()?;
        let min_id = parse_strict_sibling_list_into(
            input,
            self.logical_processors,
            stamp,
            &mut self.seen_stamp,
            &mut self.members,
        )?;
        // Reflexivity: a processor's sibling list must include itself.
        if *self.seen_stamp.get(processor)? != stamp {
            return None;
        }
        let proc_u32 = u32::try_from(processor).ok()?;
        let count = u32::try_from(self.members.len()).ok()?;
        if min_id == proc_u32 {
            // Leader of a new core: none of its members may already belong to
            // an earlier core.
            if *self.leader.get(processor)? != Self::UNSET {
                return None;
            }
            for &member in &self.members {
                let slot = self.leader.get_mut(usize::try_from(member).ok()?)?;
                if *slot != Self::UNSET {
                    return None;
                }
                *slot = proc_u32;
            }
            *self.expected_size.get_mut(processor)? = count;
        } else {
            // Follower: must already be claimed by `min_id`, have identical
            // cardinality, and contain only members claimed by `min_id`.
            // Because `members` is deduplicated, matching cardinality plus
            // subset inclusion proves exact set equality.
            if *self.leader.get(processor)? != min_id {
                return None;
            }
            if count != *self.expected_size.get(usize::try_from(min_id).ok()?)? {
                return None;
            }
            for &member in &self.members {
                if *self.leader.get(usize::try_from(member).ok()?)? != min_id {
                    return None;
                }
            }
        }
        Some(())
    }

    fn finish(self) -> Option<Box<[CoreId]>> {
        dense_core_ids(&self.leader)
    }
}

/// Assembles per-processor `thread_siblings_list` contents into a core table.
///
/// `lists[n]` is the contents for processor `n`, or `None` when the file is
/// absent. Each list must contain its own processor, name only processors below
/// `logical_processors`, and equal every sibling's set. Equality along each
/// membership makes the relation symmetric and transitive, hence a partition;
/// anything else is absence rather than a partially believed partition.
#[cfg(all(feature = "std", test, any(target_os = "linux", windows)))]
fn cores_from_sibling_lists(
    lists: &[Option<&str>],
    logical_processors: usize,
) -> Option<Box<[CoreId]>> {
    if lists.len() != logical_processors {
        return None;
    }
    let mut builder = SiblingPartitionBuilder::new(logical_processors)?;
    for (processor, list) in lists.iter().enumerate() {
        builder.push_list(processor, (*list)?)?;
    }
    builder.finish()
}

/// Compresses per-processor raw core values into dense ids ordered by each
/// core's lowest processor, which is the order of first appearance.
fn dense_core_ids(raw: &[u32]) -> Option<Box<[CoreId]>> {
    const UNSET: u32 = u32::MAX;
    let mut dense_of_raw = vec![UNSET; raw.len()];
    let mut next = 0u32;
    let mut ids = Vec::with_capacity(raw.len());
    for &value in raw {
        // Raw values are record ordinals or processor ids, so they fit
        // `0..len`; a value outside that range came from a malformed table.
        let slot = dense_of_raw.get_mut(usize::try_from(value).ok()?)?;
        if *slot == UNSET {
            *slot = next;
            next = next.checked_add(1)?;
        }
        ids.push(CoreId::new(*slot));
    }
    (!ids.is_empty()).then(|| ids.into_boxed_slice())
}

#[cfg(target_os = "linux")]
mod linux {
    use super::SiblingPartitionBuilder;
    use crate::topology::types::CoreId;
    use std::fmt::Write;
    use std::fs::File;
    use std::io::Read;
    use std::path::Path;

    const MAX_SIBLING_LIST_BYTES: usize = 512 * 1024;

    pub(super) fn detect_from(cpu_root: &Path, logical_processors: usize) -> Option<Box<[CoreId]>> {
        let mut builder = SiblingPartitionBuilder::new(logical_processors)?;
        let read_limit = u64::try_from(MAX_SIBLING_LIST_BYTES).ok()?.checked_add(1)?;
        let mut path_buf = std::path::PathBuf::with_capacity(64);
        let mut rel = String::with_capacity(48);
        let mut contents = String::with_capacity(32);
        for processor in 0..logical_processors {
            rel.clear();
            let _ = write!(&mut rel, "cpu{processor}/topology/thread_siblings_list");
            path_buf.clear();
            path_buf.push(cpu_root);
            path_buf.push(&rel);
            contents.clear();
            File::open(&path_buf)
                .ok()?
                .take(read_limit)
                .read_to_string(&mut contents)
                .ok()?;
            if contents.len() > MAX_SIBLING_LIST_BYTES {
                return None;
            }
            builder.push_list(processor, &contents)?;
        }
        builder.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::super::efficiency::records::fixtures::{
        cache_record, core_record, homogeneous_host_buffer, hybrid_host_buffer,
    };
    use super::{cores_from_processor_records, dense_core_ids};
    use crate::topology::types::CoreId;

    fn ids(table: &[CoreId]) -> Vec<u32> {
        table.iter().map(|id| id.get()).collect()
    }

    #[test]
    fn two_thread_cores_pair_their_processors() {
        let table = cores_from_processor_records(&homogeneous_host_buffer(), 16)
            .expect("eight two-thread cores form a table");
        assert_eq!(
            ids(&table),
            vec![0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7]
        );
    }

    #[test]
    fn single_thread_cores_are_present_not_absent() {
        // No SMT is a reported fact, one processor per core, not a missing
        // report.
        let table = cores_from_processor_records(&hybrid_host_buffer(), 24)
            .expect("24 single-thread cores form a table");
        assert_eq!(ids(&table), (0..24).collect::<Vec<u32>>());
    }

    #[test]
    fn core_ids_follow_lowest_processor_not_record_order() {
        // The platform listed the core holding processors 2,3 before the one
        // holding 0,1. Dense ids still start from the lowest processor, so a
        // consumer iterating processors in order meets core 0 first.
        let records = [
            core_record(0, &[(0, 0b1100)]),
            cache_record(),
            core_record(0, &[(0, 0b0011)]),
        ]
        .concat();
        let table = cores_from_processor_records(&records, 4).expect("two cores");
        assert_eq!(ids(&table), vec![0, 0, 1, 1]);
    }

    #[test]
    fn a_processor_claimed_by_two_records_is_absent() {
        let records = [
            core_record(0, &[(0, 0b0011)]),
            core_record(0, &[(0, 0b0010)]),
        ]
        .concat();
        assert_eq!(cores_from_processor_records(&records, 2), None);
    }

    #[test]
    fn records_that_do_not_cover_every_processor_are_absent() {
        let records = core_record(0, &[(0, 0b0011)]);
        assert_eq!(cores_from_processor_records(&records, 3), None);
        assert_eq!(cores_from_processor_records(&records, 0), None);
        // Processors 0,1 and 64,65 leave a hole in 0..66.
        let gapped = [core_record(0, &[(0, 0b11)]), core_record(0, &[(1, 0b11)])].concat();
        assert_eq!(cores_from_processor_records(&gapped, 66), None);
    }

    #[test]
    fn dense_ids_are_by_first_appearance() {
        // Raw values are record ordinals or lowest-processor ids, both below
        // the table length; the dense id is the order of first appearance.
        let table = dense_core_ids(&[3, 3, 1, 1, 3, 5]).expect("three cores");
        assert_eq!(ids(&table), vec![0, 0, 1, 1, 0, 2]);
        assert_eq!(dense_core_ids(&[]), None);
        // A raw value outside 0..len came from a malformed table.
        assert_eq!(dense_core_ids(&[0, 99]), None);
    }

    #[cfg(any(target_os = "linux", windows))]
    mod sibling_lists {
        use super::super::cores_from_sibling_lists;
        use super::ids;

        #[test]
        fn symmetric_sibling_lists_pair_their_processors() {
            let lists = [Some("0-1"), Some("0,1"), Some("2-3"), Some("2-3")];
            let table = cores_from_sibling_lists(&lists, 4).expect("two cores");
            assert_eq!(ids(&table), vec![0, 0, 1, 1]);
        }

        #[test]
        fn symmetric_overlapping_sibling_sets_are_absent() {
            for lists in [
                vec![Some("0,1"), Some("0,1,2"), Some("1,2")],
                // The rows have the same minimum but disagree on membership.
                vec![Some("0,1,2"), Some("0,1"), Some("0,2")],
                // Equal row sizes do not establish transitivity either.
                vec![Some("0,1,3"), Some("0,1,2"), Some("1,2,3"), Some("0,2,3")],
            ] {
                assert_eq!(cores_from_sibling_lists(&lists, lists.len()), None);
            }
        }

        #[test]
        fn reordered_and_duplicate_entries_preserve_nonuniform_partitions() {
            let lists = [
                Some("3,0,3"),
                Some("4,2,1,4,2"),
                Some("1,2,4"),
                Some("0-0,3"),
                Some("4,1-2,1"),
                Some("5,5"),
            ];
            let table = cores_from_sibling_lists(&lists, lists.len()).expect("three cores");
            assert_eq!(ids(&table), vec![0, 1, 1, 0, 1, 2]);
        }

        #[test]
        fn reflexive_relations_are_accepted_exactly_when_they_are_partitions() {
            // Exhaust all directed off-diagonal memberships on up to three
            // processors. The oracle checks relation laws, independently of
            // the implementation's normalized-row comparison and minima.
            for count in 1..=3 {
                for mask in 0..(1usize << (count * (count - 1))) {
                    let mut edge = 0;
                    let relation: Vec<Vec<bool>> = (0..count)
                        .map(|processor| {
                            (0..count)
                                .map(|other| {
                                    if processor == other {
                                        true
                                    } else {
                                        let member = mask & (1 << edge) != 0;
                                        edge += 1;
                                        member
                                    }
                                })
                                .collect()
                        })
                        .collect();
                    let is_partition = (0..count).all(|a| {
                        (0..count).all(|b| {
                            relation[a][b] == relation[b][a]
                                && (0..count)
                                    .all(|c| !relation[a][b] || !relation[b][c] || relation[a][c])
                        })
                    });
                    for duplicate in [false, true] {
                        let contents: Vec<String> = relation
                            .iter()
                            .map(|row| {
                                let mut members: Vec<String> = row
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, member)| **member)
                                    .map(|(processor, _)| processor.to_string())
                                    .collect();
                                if duplicate {
                                    members.reverse();
                                    members.extend(members.clone());
                                }
                                members.join(",")
                            })
                            .collect();
                        let lists: Vec<Option<&str>> =
                            contents.iter().map(|row| Some(row.as_str())).collect();
                        let result = cores_from_sibling_lists(&lists, count);
                        if !is_partition {
                            assert_eq!(result, None, "{contents:?}");
                            continue;
                        }
                        let table = result.expect("an equivalence relation is a partition");
                        assert_eq!(table.len(), count);
                        let mut seen = Vec::new();
                        for (processor, core) in table.iter().enumerate() {
                            if !seen.contains(core) {
                                assert_eq!(core.get(), u32::try_from(seen.len()).expect("small"));
                                seen.push(*core);
                            }
                            for other in 0..count {
                                assert_eq!(
                                    *core == table[other],
                                    relation[processor][other],
                                    "{contents:?}"
                                );
                            }
                        }
                    }
                }
            }
        }

        #[test]
        fn singleton_lists_are_one_processor_per_core() {
            let lists = [Some("0"), Some("1"), Some("2")];
            let table = cores_from_sibling_lists(&lists, 3).expect("three cores");
            assert_eq!(ids(&table), vec![0, 1, 2]);
        }

        #[test]
        fn an_absent_file_or_asymmetric_list_is_absent() {
            assert_eq!(cores_from_sibling_lists(&[Some("0-1"), None], 2), None);
            // 1 claims 0 as a sibling but 0 does not claim 1.
            assert_eq!(cores_from_sibling_lists(&[Some("0"), Some("0-1")], 2), None);
            // A list that omits its own processor.
            assert_eq!(cores_from_sibling_lists(&[Some("1"), Some("1")], 2), None);
        }

        #[test]
        fn members_beyond_the_snapshot_are_absent() {
            assert_eq!(cores_from_sibling_lists(&[Some("0,5")], 1), None);
            assert_eq!(cores_from_sibling_lists(&[Some("0")], 2), None);
            assert_eq!(cores_from_sibling_lists(&[Some("0,32768")], 1), None);
            assert_eq!(cores_from_sibling_lists(&[Some("0,broken")], 1), None);
            assert_eq!(cores_from_sibling_lists(&[Some("0,1-0")], 1), None);
            assert_eq!(cores_from_sibling_lists(&[Some("0,4294967296")], 1), None);
            assert_eq!(cores_from_sibling_lists(&[Some("0,")], 1), None);
        }

        #[test]
        fn large_4096_processor_lists_verify_without_quadratic_blowup() {
            const COUNT: usize = 4096;
            let pairs: Vec<String> = (0..COUNT)
                .map(|cpu| {
                    let lo = cpu & !1usize;
                    format!("{lo}-{}", lo + 1)
                })
                .collect();
            let pair_refs: Vec<Option<&str>> = pairs.iter().map(|s| Some(s.as_str())).collect();
            let table = cores_from_sibling_lists(&pair_refs, COUNT).expect("2048 two-way cores");
            assert_eq!(table.len(), COUNT);
            assert_eq!(table[0].get(), 0);
            assert_eq!(table[1].get(), 0);
            assert_eq!(table[COUNT - 1].get(), 2047);

            // Single-core worst case: every processor names the full 0..COUNT range.
            let all_range = format!("0-{}", COUNT - 1);
            let all_refs = vec![Some(all_range.as_str()); COUNT];
            let single = cores_from_sibling_lists(&all_refs, COUNT).expect("one core");
            assert!(single.iter().all(|id| id.get() == 0));
        }

        #[test]
        fn duplicate_token_expansion_beyond_max_processor_id_is_rejected() {
            let repeated = vec!["0"; crate::topology::MAX_PROCESSOR_ID + 1].join(",");
            assert_eq!(cores_from_sibling_lists(&[Some(&repeated)], 1), None);
        }

        #[test]
        fn out_of_range_id_at_snapshot_boundary_is_rejected() {
            assert_eq!(cores_from_sibling_lists(&[Some("0"), Some("1,2")], 2), None);
            assert_eq!(cores_from_sibling_lists(&[Some("0-1")], 1), None);
        }
    }
}
