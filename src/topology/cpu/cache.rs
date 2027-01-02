//! CPU cache hierarchy discovery.

#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
use super::super::types::CacheLevel;
#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
use std::collections::hash_map::RandomState;
#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
use std::collections::HashMap;
#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
use std::hash::BuildHasher;

#[cfg(all(feature = "std", any(target_os = "linux", test)))]
mod linux;
#[cfg(all(feature = "std", any(windows, test)))]
mod windows;

#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
pub(super) const MAX_CACHE_LEVELS: usize = crate::topology::MAX_PROCESSOR_ID * 3;
#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
pub(super) const MAX_TOTAL_SHARED_PROCESSOR_ENTRIES: usize = crate::topology::MAX_PROCESSOR_ID * 16;

#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
pub(super) struct CacheLevelCollector {
    levels: Vec<CacheLevel>,
    next_in_bucket: Vec<usize>,
    buckets: HashMap<u64, usize>,
    seen_levels: Vec<u8>,
    hasher: RandomState,
    total_shared_entries: usize,
}

#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
impl CacheLevelCollector {
    #[cfg(any(windows, test))]
    pub(super) fn new() -> Self {
        Self::with_processor_capacity(0)
    }

    pub(super) fn with_processor_capacity(max_cpu: usize) -> Self {
        Self {
            levels: Vec::with_capacity(8),
            next_in_bucket: Vec::with_capacity(8),
            buckets: HashMap::new(),
            seen_levels: vec![0u8; max_cpu],
            hasher: RandomState::new(),
            total_shared_entries: 0,
        }
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn processor_has_level(&self, processor: usize, level: u32) -> bool {
        let level_bit = 1u8 << level;
        self.seen_levels
            .get(processor)
            .is_some_and(|bits| bits & level_bit != 0)
    }

    /// Inserts `candidate`, returning `true` when accepted or deduplicated,
    /// and `false` when a collector bound or processor-ID bound is exceeded.
    pub(super) fn push(&mut self, candidate: CacheLevel) -> bool {
        let level_bit = 1u8 << candidate.level;
        let mut had_overlap = false;
        let mut max_member_idx = 0usize;
        for &member in &candidate.shared_processors {
            let member_idx = match usize::try_from(member) {
                Ok(idx) if idx < crate::topology::MAX_PROCESSOR_ID => idx,
                _ => return false,
            };
            if member_idx > max_member_idx {
                max_member_idx = member_idx;
            }
            if self
                .seen_levels
                .get(member_idx)
                .is_some_and(|bits| bits & level_bit != 0)
            {
                had_overlap = true;
            }
        }

        let hash = self.hasher.hash_one((
            candidate.level,
            candidate.size_bytes,
            candidate.line_bytes,
            &*candidate.shared_processors,
        ));

        if had_overlap {
            let mut cursor = self.buckets.get(&hash).copied().unwrap_or(usize::MAX);
            while cursor != usize::MAX {
                if self.levels[cursor] == candidate {
                    return true;
                }
                cursor = self.next_in_bucket[cursor];
            }
        }

        if self.levels.len() >= MAX_CACHE_LEVELS {
            return false;
        }
        let next_total = match self
            .total_shared_entries
            .checked_add(candidate.shared_processors.len())
        {
            Some(next) if next <= MAX_TOTAL_SHARED_PROCESSOR_ENTRIES => next,
            _ => return false,
        };

        if !candidate.shared_processors.is_empty() && max_member_idx >= self.seen_levels.len() {
            self.seen_levels.resize(max_member_idx + 1, 0);
        }
        for &member in &candidate.shared_processors {
            if let Ok(member_idx) = usize::try_from(member) {
                self.seen_levels[member_idx] |= level_bit;
            }
        }

        let index = self.levels.len();
        let prev = self.buckets.insert(hash, index).unwrap_or(usize::MAX);
        self.next_in_bucket.push(prev);
        self.levels.push(candidate);
        self.total_shared_entries = next_total;
        true
    }

    pub(super) fn finish(self) -> Option<Box<[CacheLevel]>> {
        (!self.levels.is_empty()).then(|| self.levels.into_boxed_slice())
    }
}

#[cfg(all(feature = "std", target_os = "linux"))]
pub(crate) fn detect_cache_levels_from(cpu_root: &std::path::Path) -> Option<Box<[CacheLevel]>> {
    linux::detect(cpu_root)
}

#[cfg(all(feature = "std", windows))]
pub(crate) fn detect_cache_levels(_logical_processors: usize) -> Option<Box<[CacheLevel]>> {
    windows::detect()
}
