//! Linux sysfs cache-index discovery.

use crate::topology::cpu::cpulist::parse_cpu_set;
use crate::topology::types::CacheLevel;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_CPU_ENTRIES: usize = 32_768;
const MAX_CACHE_INDICES: usize = 64;
const MAX_CACHE_LEVELS: usize = MAX_CPU_ENTRIES * 3;

fn read_sysfs_into(path: &mut PathBuf, file_name: &str, buf: &mut String) -> bool {
    path.push(file_name);
    buf.clear();
    let ok = File::open(&*path)
        .and_then(|mut file| file.read_to_string(buf))
        .is_ok();
    path.pop();
    ok
}

fn parse_canonical_usize(digits: &str) -> Option<usize> {
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return None;
    }
    digits.parse::<usize>().ok()
}

fn parse_canonical_u64(digits: &str) -> Option<u64> {
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return None;
    }
    digits.parse::<u64>().ok()
}

pub(super) fn detect(cpu_root: &Path) -> Option<Box<[CacheLevel]>> {
    let mut cpu_paths = fs::read_dir(cpu_root)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let processor = parse_canonical_usize(name.strip_prefix("cpu")?)?;
            (processor < MAX_CPU_ENTRIES).then_some((processor, entry.path()))
        })
        .collect::<Vec<_>>();
    cpu_paths.sort_unstable_by_key(|(processor, _)| *processor);

    let mut levels = Vec::with_capacity(8);
    let max_cpu = cpu_paths
        .last()
        .map_or(0, |(processor, _)| processor.saturating_add(1));
    let mut seen_levels = vec![0u8; max_cpu];
    let mut scratch = String::with_capacity(64);
    for (processor, cpu_path) in cpu_paths {
        let cache_path = cpu_path.join("cache");
        let Ok(indices) = fs::read_dir(cache_path) else {
            continue;
        };
        let mut index_paths = indices
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let index = parse_canonical_usize(name.strip_prefix("index")?)?;
                (index < MAX_CACHE_INDICES).then_some((index, entry.path()))
            })
            .collect::<Vec<_>>();
        index_paths.sort_unstable_by_key(|(index, _)| *index);

        for (_, mut index_path) in index_paths {
            let Some(level) = read_level(&mut index_path, &mut scratch) else {
                continue;
            };
            let level_bit = 1u8 << level;
            if seen_levels
                .get(processor)
                .is_some_and(|bits| bits & level_bit != 0)
            {
                continue;
            }
            let Some(size_bytes) = read_cache_size(&mut index_path, &mut scratch) else {
                continue;
            };
            if !holds_data(&mut index_path, &mut scratch) {
                continue;
            }
            let Some(shared_processors) = read_shared_processors(&mut index_path, &mut scratch)
            else {
                continue;
            };
            let line_bytes =
                read_positive_usize(&mut index_path, "coherency_line_size", &mut scratch);
            let mut had_overlap = false;
            for &member in &shared_processors {
                if let Some(bits) = seen_levels.get(member as usize) {
                    if bits & level_bit != 0 {
                        had_overlap = true;
                        break;
                    }
                }
            }
            let candidate = CacheLevel {
                level,
                size_bytes,
                line_bytes,
                shared_processors,
            };
            let is_duplicate = had_overlap
                && levels
                    .iter()
                    .any(|existing: &CacheLevel| existing == &candidate);
            if !is_duplicate {
                if levels.len() >= MAX_CACHE_LEVELS {
                    return None;
                }
                for &member in &candidate.shared_processors {
                    let member_idx = member as usize;
                    if member_idx >= seen_levels.len() {
                        seen_levels.resize(member_idx + 1, 0);
                    }
                    seen_levels[member_idx] |= level_bit;
                }
                levels.push(candidate);
            }
        }
    }

    (!levels.is_empty()).then(|| levels.into_boxed_slice())
}

fn read_level(index_path: &mut PathBuf, scratch: &mut String) -> Option<u32> {
    if !read_sysfs_into(index_path, "level", scratch) {
        return None;
    }
    let level = scratch.trim().parse::<u32>().ok()?;
    (1..=3).contains(&level).then_some(level)
}

fn read_cache_size(index_path: &mut PathBuf, scratch: &mut String) -> Option<usize> {
    if !read_sysfs_into(index_path, "size", scratch) {
        return None;
    }
    parse_cache_size(scratch)
}

/// Whether this cache index holds data, from sysfs `type`.
///
/// A split-L1 core exposes its instruction and data caches as separate indices
/// carrying the same `level`, so without this a level-keyed consumer resolves
/// L1 to whichever index it scanned last. Mirrors the Windows provider's
/// `PROCESSOR_CACHE_TYPE` filter; see the rationale recorded there.
///
/// Absent or unreadable `type` is treated as data-holding: older kernels and
/// unusual filesystems may not expose it, and dropping every level there would
/// be a worse failure than the ambiguity this removes.
fn holds_data(index_path: &mut PathBuf, scratch: &mut String) -> bool {
    if !read_sysfs_into(index_path, "type", scratch) {
        return true;
    }
    let value = scratch.trim();
    value.eq_ignore_ascii_case("Data") || value.eq_ignore_ascii_case("Unified")
}

fn read_shared_processors(index_path: &mut PathBuf, scratch: &mut String) -> Option<Box<[u32]>> {
    if !read_sysfs_into(index_path, "shared_cpu_list", scratch) {
        return None;
    }
    parse_cpu_set(scratch).map(Vec::into_boxed_slice)
}

fn read_positive_usize(
    index_path: &mut PathBuf,
    file_name: &str,
    scratch: &mut String,
) -> Option<usize> {
    if !read_sysfs_into(index_path, file_name, scratch) {
        return None;
    }
    let value = scratch.trim().parse::<usize>().ok()?;
    (value > 0).then_some(value)
}

fn parse_cache_size(value: &str) -> Option<usize> {
    let value = value.trim();
    let (digits, multiplier) = match value.as_bytes().last().copied() {
        Some(b'K' | b'k') => (&value[..value.len().saturating_sub(1)], 1024u64),
        Some(b'M' | b'm') => (&value[..value.len().saturating_sub(1)], 1024u64.pow(2)),
        Some(b'G' | b'g') => (&value[..value.len().saturating_sub(1)], 1024u64.pow(3)),
        _ => (value, 1),
    };
    let bytes = parse_canonical_u64(digits)?.checked_mul(multiplier)?;
    usize::try_from(bytes).ok().filter(|bytes| *bytes > 0)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod size_tests {
    use super::parse_cache_size;

    #[test]
    fn parses_sysfs_cache_size_units() {
        assert_eq!(parse_cache_size("32K"), Some(32 * 1024));
        assert_eq!(parse_cache_size("1M"), Some(1024 * 1024));
        assert_eq!(parse_cache_size("2G"), Some(2 * 1024 * 1024 * 1024));
        assert_eq!(parse_cache_size("32768"), Some(32_768));
    }

    #[test]
    fn rejects_unknown_or_zero_cache_sizes() {
        assert_eq!(parse_cache_size("0"), None);
        assert_eq!(parse_cache_size("32KB"), None);
        assert_eq!(parse_cache_size("not-a-size"), None);
        assert_eq!(parse_cache_size("+32K"), None);
        assert_eq!(parse_cache_size("32 K"), None);
        assert_eq!(parse_cache_size("00K"), None);
    }

    #[test]
    fn canonical_usize_rejects_noncanonical_spellings() {
        assert_eq!(super::parse_canonical_usize("0"), Some(0));
        assert_eq!(super::parse_canonical_usize("42"), Some(42));
        assert_eq!(super::parse_canonical_usize(""), None);
        assert_eq!(super::parse_canonical_usize("00"), None);
        assert_eq!(super::parse_canonical_usize("01"), None);
        assert_eq!(super::parse_canonical_usize("+1"), None);
    }
}
