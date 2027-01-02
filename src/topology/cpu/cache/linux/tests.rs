//! Real sysfs-shaped filesystem fixtures for the production cache reader.

use super::detect;
use crate::topology::types::CacheLevel;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct CacheFixture {
    root: PathBuf,
}

impl CacheFixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "themis-cache-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).expect("create isolated cache fixture");
        Self { root }
    }

    fn cache(&self, cpu: u32, index: u32, sharing: &str) {
        let path = self.root.join(format!("cpu{cpu}/cache/index{index}"));
        fs::create_dir_all(&path).expect("create cache index");
        for (name, value) in [
            ("level", "3\n"),
            ("size", "8192K\n"),
            ("type", "Unified\n"),
            ("coherency_line_size", "64\n"),
            ("shared_cpu_list", sharing),
        ] {
            fs::write(path.join(name), value).expect("write cache attribute");
        }
    }
}

impl Drop for CacheFixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).expect("remove owned cache fixture");
    }
}

fn expected_cache(processors: &[u32]) -> CacheLevel {
    CacheLevel {
        level: 3,
        size_bytes: 8192 * 1024,
        line_bytes: Some(64),
        shared_processors: processors.into(),
    }
}

#[test]
fn complete_sparse_sharing_report_preserves_values_and_deduplicates_records() {
    let fixture = CacheFixture::new();
    fixture.cache(0, 3, "0-1,4-5\n");
    fixture.cache(4, 3, "0-1,4-5\n");
    assert_eq!(
        detect(&fixture.root),
        Some(vec![expected_cache(&[0, 1, 4, 5])].into_boxed_slice())
    );
}

#[test]
fn malformed_sharing_report_does_not_become_a_partial_cache() {
    let fixture = CacheFixture::new();
    fixture.cache(0, 3, "0-1,broken\n");
    assert_eq!(detect(&fixture.root), None);
}

#[test]
fn each_malformed_sharing_report_is_absent_at_the_provider_boundary() {
    let fixture = CacheFixture::new();
    for sharing in [
        "",
        "0,",
        "0,,1",
        "broken,0",
        "0,2-1",
        "0,32768",
        "0,4294967296",
        "0,0",
        "1,0",
        "0-2,2-3",
        "0,+1",
        "0, 1",
        "0,１",
    ] {
        fixture.cache(0, 3, sharing);
        assert_eq!(detect(&fixture.root), None, "{sharing:?}");
    }
}

#[test]
fn a_rejected_record_does_not_erase_an_independent_valid_cache() {
    let fixture = CacheFixture::new();
    fixture.cache(0, 3, "0-1,broken\n");
    fixture.cache(4, 3, "4-5\n");
    assert_eq!(
        detect(&fixture.root),
        Some(vec![expected_cache(&[4, 5])].into_boxed_slice())
    );
}

#[test]
fn a_cache_already_reported_by_a_sharing_processor_is_not_read_again() {
    let fixture = CacheFixture::new();
    fixture.cache(0, 3, "0-1\n");
    fixture.cache(1, 3, "0-1\n");
    // Without its size this record is rejected when it is read by itself.
    fs::remove_file(fixture.root.join("cpu1/cache/index3/size")).expect("remove cache size");
    // A processor outside the recorded list still reports its own cache.
    fixture.cache(2, 3, "2-3\n");
    assert_eq!(
        detect(&fixture.root),
        Some(vec![expected_cache(&[0, 1]), expected_cache(&[2, 3])].into_boxed_slice())
    );
}

#[test]
fn noncanonical_level_is_rejected_and_noncanonical_line_size_is_none() {
    let fixture = CacheFixture::new();
    for bad_level in ["+1\n", "01\n", "+3\n", "03\n"] {
        fixture.cache(0, 3, "0-1\n");
        fs::write(fixture.root.join("cpu0/cache/index3/level"), bad_level)
            .expect("write bad level");
        assert_eq!(detect(&fixture.root), None, "level={bad_level:?}");
    }

    for bad_line in ["+64\n", "064\n"] {
        fixture.cache(0, 3, "0-1\n");
        fs::write(
            fixture.root.join("cpu0/cache/index3/coherency_line_size"),
            bad_line,
        )
        .expect("write bad coherency_line_size");
        let levels = detect(&fixture.root).expect("cache remains valid without line size");
        assert_eq!(levels.len(), 1);
        assert_eq!(levels[0].line_bytes, None, "line_size={bad_line:?}");
    }
}

#[test]
fn collector_deduplicates_overlapping_entries_in_linear_time_and_enforces_cap() {
    use crate::topology::cpu::cache::{CacheLevelCollector, MAX_TOTAL_SHARED_PROCESSOR_ENTRIES};
    use std::time::Instant;

    let count = 4_096u32;
    let mut collector = CacheLevelCollector::with_processor_capacity(32_768);
    let start = Instant::now();
    for k in 0..count {
        let candidate = CacheLevel {
            level: 3,
            size_bytes: 8192 * 1024,
            line_bytes: Some(64),
            shared_processors: vec![k, 32_767].into_boxed_slice(),
        };
        assert!(collector.push(candidate.clone()));
        assert!(collector.push(candidate));
    }
    let elapsed = start.elapsed();
    let levels = collector.finish().expect("collector holds entries");
    assert_eq!(levels.len(), count as usize);
    assert!(
        elapsed.as_millis() < 250,
        "4096 overlapping entries + duplicates took {elapsed:?}"
    );

    let mut bounded = CacheLevelCollector::with_processor_capacity(0);
    let chunk: Box<[u32]> = (0..1024u32).collect();
    let max_chunks = MAX_TOTAL_SHARED_PROCESSOR_ENTRIES / chunk.len();
    for i in 0..max_chunks {
        let candidate = CacheLevel {
            level: 3,
            size_bytes: 1024 + i,
            line_bytes: Some(64),
            shared_processors: chunk.clone(),
        };
        assert!(bounded.push(candidate));
    }
    let overflow = CacheLevel {
        level: 3,
        size_bytes: 999_999,
        line_bytes: Some(64),
        shared_processors: vec![0].into_boxed_slice(),
    };
    assert!(!bounded.push(overflow));
}
