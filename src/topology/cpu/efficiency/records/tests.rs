use super::fixtures::{
    cache_record, core_record, homogeneous_host_buffer, hybrid_host_buffer, PERFORMANCE_MASK,
};
use super::{parse_processor_cores, ProcessorClass, MAX_GROUPS_PER_CORE};
use crate::topology::cpu::detect::windows::MAX_BUFFER_BYTES;
use crate::topology::MAX_PROCESSOR_ID;

fn parsed(bytes: &[u8]) -> Vec<ProcessorClass> {
    parse_processor_cores(bytes).expect("fixture buffer is well formed")
}

#[test]
fn hybrid_host_classes_follow_the_recorded_performance_mask() {
    let entries = parsed(&hybrid_host_buffer());
    assert_eq!(entries.len(), 24);
    for entry in &entries {
        let expected = u8::from(PERFORMANCE_MASK & (1u64 << entry.processor) != 0);
        assert_eq!(
            entry.raw_class, expected,
            "processor {} class",
            entry.processor
        );
    }

    let performance: Vec<u32> = entries
        .iter()
        .filter(|entry| entry.raw_class == 1)
        .map(|entry| entry.processor)
        .collect();
    assert_eq!(performance, vec![0, 1, 10, 11, 12, 13, 22, 23]);
    assert!(
        !performance.contains(&2),
        "processor 2 is an efficiency core on this host"
    );
}

#[test]
fn homogeneous_host_reports_one_class_for_every_processor() {
    let entries = parsed(&homogeneous_host_buffer());
    assert_eq!(entries.len(), 16);
    assert!(entries.iter().all(|entry| entry.raw_class == 0));
    let processors: Vec<u32> = entries.iter().map(|entry| entry.processor).collect();
    assert_eq!(processors, (0..16).collect::<Vec<u32>>());
}

#[test]
fn three_tier_host_preserves_every_distinct_class_byte() {
    let records = [
        core_record(0, &[(0, 0b0001)]), // low-power efficient
        core_record(1, &[(0, 0b0010)]), // efficient
        core_record(2, &[(0, 0b1100)]), // performance, two SMT threads
    ]
    .concat();
    let entries = parsed(&records);
    assert_eq!(
        entries.iter().map(|e| e.raw_class).collect::<Vec<u8>>(),
        vec![0, 1, 2, 2]
    );
}

#[test]
fn multi_group_host_numbers_processors_by_group_and_bit() {
    let records = [
        core_record(1, &[(0, 1u64 << 63)]),
        core_record(0, &[(1, 0b101)]),
        core_record(0, &[(2, 1u64 << 7)]),
    ]
    .concat();
    let entries = parsed(&records);
    assert_eq!(
        entries.iter().map(|e| e.processor).collect::<Vec<u32>>(),
        vec![63, 64, 66, 135]
    );
}

#[test]
fn processors_of_one_record_share_a_core_ordinal_in_walk_order() {
    let records = [
        core_record(0, &[(0, 0b0011)]), // core 0: processors 0, 1
        cache_record(),                 // not a core, does not consume an ordinal
        core_record(0, &[(0, 0b1100)]), // core 1: processors 2, 3
        core_record(1, &[(1, 0b0001)]), // core 2: processor 64
    ]
    .concat();
    let entries = parsed(&records);
    assert_eq!(
        entries
            .iter()
            .map(|e| (e.processor, e.core))
            .collect::<Vec<(u32, u32)>>(),
        vec![(0, 0), (1, 0), (2, 1), (3, 1), (64, 2)]
    );
}

#[test]
fn foreign_records_are_stepped_over_not_interpreted() {
    let records = [
        cache_record(),
        core_record(1, &[(0, 0b01)]),
        cache_record(),
        core_record(0, &[(0, 0b10)]),
    ]
    .concat();
    let entries = parsed(&records);
    assert_eq!(
        entries
            .iter()
            .map(|e| (e.processor, e.raw_class))
            .collect::<Vec<(u32, u8)>>(),
        vec![(0, 1), (1, 0)]
    );
}

#[test]
fn empty_and_relationless_buffers_are_absent() {
    assert_eq!(parse_processor_cores(&[]), None);
    assert_eq!(parse_processor_cores(&cache_record()), None);
}

#[test]
fn malformed_buffers_are_absent_rather_than_partially_parsed() {
    // A record claiming more bytes than the buffer holds.
    let mut oversized = core_record(1, &[(0, 0b1)]);
    oversized[4..8].copy_from_slice(&4096u32.to_ne_bytes());
    assert_eq!(parse_processor_cores(&oversized), None);

    // A record claiming zero size would not advance the walk.
    let mut zero_size = core_record(1, &[(0, 0b1)]);
    zero_size[4..8].copy_from_slice(&0u32.to_ne_bytes());
    assert_eq!(parse_processor_cores(&zero_size), None);

    // A record whose GroupCount outruns the affinity bytes it carries.
    let mut lying_group_count = core_record(1, &[(0, 0b1)]);
    lying_group_count[30..32].copy_from_slice(&4u16.to_ne_bytes());
    assert_eq!(parse_processor_cores(&lying_group_count), None);

    // A record with no affinity array at all.
    let mut no_groups = core_record(1, &[(0, 0b1)]);
    no_groups[30..32].copy_from_slice(&0u16.to_ne_bytes());
    assert_eq!(parse_processor_cores(&no_groups), None);

    // A buffer truncated mid-record: one good record then a stub too short
    // to carry a header.
    let mut truncated = core_record(1, &[(0, 0b1)]);
    truncated.extend_from_slice(&[0u8; 5]);
    assert_eq!(parse_processor_cores(&truncated), None);

    // A well-formed prefix does not license a partial table: the malformed
    // second record fails the whole parse.
    let mut mixed = core_record(1, &[(0, 0b1)]);
    let mut bad = core_record(0, &[(0, 0b10)]);
    bad[30..32].copy_from_slice(&9u16.to_ne_bytes());
    mixed.extend_from_slice(&bad);
    assert_eq!(parse_processor_cores(&mixed), None);
}

#[test]
fn processor_ids_beyond_the_crate_bound_are_absent() {
    // Group 512 puts the first bit at processor 32768, the crate's cap.
    let record = core_record(0, &[(512, 0b1)]);
    assert_eq!(parse_processor_cores(&record), None);
}

#[test]
fn empty_mask_core_record_is_rejected() {
    let mut buf = core_record(0, &[(0, 0)]);
    buf.extend_from_slice(&core_record(0, &[(0, 0b1)]));
    assert_eq!(parse_processor_cores(&buf), None);
}

#[test]
fn duplicate_processors_within_and_across_records_are_rejected() {
    let within = core_record(0, &[(0, 0b11), (0, 0b10)]);
    assert_eq!(parse_processor_cores(&within), None);

    let across = [core_record(0, &[(0, 0b101)]), core_record(1, &[(0, 0b100)])].concat();
    assert_eq!(parse_processor_cores(&across), None);
}

#[test]
fn one_mib_overlapping_buffer_and_oversized_buffer_are_rejected() {
    let repeating_groups = vec![(0u16, u64::MAX); MAX_GROUPS_PER_CORE];
    let record = core_record(0, &repeating_groups);
    let repeats = (1024 * 1024usize).div_ceil(record.len());
    let mut buf = Vec::with_capacity(repeats * record.len());
    for _ in 0..repeats {
        buf.extend_from_slice(&record);
    }
    assert!(buf.len() >= 1024 * 1024 && buf.len() <= MAX_BUFFER_BYTES);
    assert_eq!(parse_processor_cores(&buf), None);

    let oversized = vec![0u8; MAX_BUFFER_BYTES + 1];
    assert_eq!(parse_processor_cores(&oversized), None);
}

#[test]
fn all_unique_processors_up_to_max_succeed_and_extra_fails() {
    let total_groups = MAX_PROCESSOR_ID / 64;
    let mut buf = Vec::new();
    for start in (0..total_groups).step_by(MAX_GROUPS_PER_CORE) {
        let end = (start + MAX_GROUPS_PER_CORE).min(total_groups);
        let groups: Vec<(u16, u64)> = (start..end)
            .map(|g| (u16::try_from(g).expect("group fits u16"), u64::MAX))
            .collect();
        buf.extend_from_slice(&core_record(0, &groups));
    }
    let entries = parsed(&buf);
    assert_eq!(entries.len(), MAX_PROCESSOR_ID);

    buf.extend_from_slice(&core_record(0, &[(0, 1)]));
    assert_eq!(parse_processor_cores(&buf), None);
}

#[test]
fn max_buffer_bytes_covers_full_scale_core_and_cache_snapshots() {
    const _: () = assert!(MAX_BUFFER_BYTES >= MAX_PROCESSOR_ID * 48);
    const _: () = assert!(MAX_BUFFER_BYTES >= MAX_PROCESSOR_ID * 56 * 3);
    assert_eq!(MAX_BUFFER_BYTES, 8 * 1024 * 1024);
}
