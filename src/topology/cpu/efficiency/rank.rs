//! Dense ranking of raw platform capability values into efficiency classes.
//!
//! Every backend reduces its platform data to one raw capability value per
//! logical processor, higher meaning more performant, and hands the table here.
//! Windows reports a small `EfficiencyClass` byte, Linux ARM reports a
//! `cpu_capacity` in the hundreds or thousands, and Linux Intel reports set
//! membership. Dense ranking is what makes those a single comparable type.

use crate::topology::types::EfficiencyClass;

/// Upper bound on distinct classes, set by the `u8` rank of `EfficiencyClass`.
const MAX_CLASSES: usize = 256;

/// Dense-ranks one raw capability value per processor into classes.
///
/// `raw[i]` is the platform's capability value for processor `i`, higher
/// meaning more performant. The result preserves the ordering of `raw` while
/// compressing whatever values the platform used into the contiguous range
/// `0..distinct_count`.
///
/// Returns `None` — typed absence, never a fabricated split — when the table is
/// empty or reports more distinct values than a rank can hold. A table of one
/// distinct value is a homogeneous host and ranks every processor
/// [`EfficiencyClass::LOWEST`]; that is a reported result, distinct from `None`.
#[cfg(any(test, target_os = "linux"))]
pub(super) fn dense_ranks(raw: &[u32]) -> Option<Box<[EfficiencyClass]>> {
    if raw.is_empty() {
        return None;
    }

    let mut distinct = [0u32; MAX_CLASSES];
    let mut distinct_len = 0usize;
    let mut last_value = 0u32;

    for &value in raw {
        if distinct_len > 0 && value == last_value {
            continue;
        }
        last_value = value;
        let slice = &distinct[..distinct_len];
        let pos = if distinct_len <= 8 {
            let mut found = None;
            let mut insert_at = distinct_len;
            for (idx, &candidate) in slice.iter().enumerate() {
                if candidate == value {
                    found = Some(idx);
                    break;
                }
                if candidate > value {
                    insert_at = idx;
                    break;
                }
            }
            if found.is_some() {
                continue;
            }
            insert_at
        } else {
            match slice.binary_search(&value) {
                Ok(_) => continue,
                Err(insert_at) => insert_at,
            }
        };
        if distinct_len == MAX_CLASSES {
            return None;
        }
        distinct.copy_within(pos..distinct_len, pos + 1);
        distinct[pos] = value;
        distinct_len += 1;
    }

    if distinct_len == 1 {
        return Some(vec![EfficiencyClass::LOWEST; raw.len()].into_boxed_slice());
    }

    let distinct = &distinct[..distinct_len];
    let mut classes = Vec::with_capacity(raw.len());
    let mut cached_value = raw[0];
    let mut cached_class = {
        let rank = match distinct.binary_search(&cached_value) {
            Ok(rank) | Err(rank) => rank,
        };
        EfficiencyClass::new(u8::try_from(rank).ok()?)
    };

    for &value in raw {
        let class = if value == cached_value {
            cached_class
        } else {
            let rank = match distinct.binary_search(&value) {
                Ok(rank) | Err(rank) => rank,
            };
            let resolved = EfficiencyClass::new(u8::try_from(rank).ok()?);
            cached_value = value;
            cached_class = resolved;
            resolved
        };
        classes.push(class);
    }

    Some(classes.into_boxed_slice())
}

/// Dense-ranks raw `u8` capability bytes in O(P) using a 256-byte stack LUT.
#[cfg(any(test, windows))]
pub(super) fn dense_ranks_u8(raw: &[u8]) -> Option<Box<[EfficiencyClass]>> {
    if raw.is_empty() {
        return None;
    }

    let mut present = [false; MAX_CLASSES];
    for &value in raw {
        present[usize::from(value)] = true;
    }

    let mut lut = [EfficiencyClass::LOWEST; MAX_CLASSES];
    let mut next_rank = 0u8;
    for (byte, &seen) in present.iter().enumerate() {
        if seen {
            lut[byte] = EfficiencyClass::new(next_rank);
            next_rank = next_rank.wrapping_add(1);
        }
    }

    if next_rank == 1 {
        return Some(vec![EfficiencyClass::LOWEST; raw.len()].into_boxed_slice());
    }

    let mut classes = Vec::with_capacity(raw.len());
    for &value in raw {
        classes.push(lut[usize::from(value)]);
    }
    Some(classes.into_boxed_slice())
}

#[cfg(test)]
mod tests {
    use super::dense_ranks;
    use crate::topology::types::EfficiencyClass;

    fn ranks(raw: &[u32]) -> Vec<u8> {
        dense_ranks(raw)
            .expect("fixture reports at least one processor")
            .iter()
            .map(|class| class.rank())
            .collect()
    }

    #[test]
    fn homogeneous_values_collapse_to_the_lowest_rank() {
        assert_eq!(ranks(&[1, 1, 1, 1]), vec![0, 0, 0, 0]);
        assert_eq!(
            dense_ranks(&[7; 4]).expect("fixture reports processors")[0],
            EfficiencyClass::LOWEST
        );
    }

    #[test]
    fn sparse_platform_values_compress_while_preserving_order() {
        // Linux ARM `cpu_capacity`: two little cores at 462, two big at 1024.
        assert_eq!(ranks(&[462, 462, 1024, 1024]), vec![0, 0, 1, 1]);
        // Three tiers with arbitrary spacing keep their relative order.
        assert_eq!(ranks(&[100, 9000, 250, 100]), vec![0, 2, 1, 0]);
    }

    #[test]
    fn higher_raw_value_always_ranks_higher() {
        let table = dense_ranks(&[0, 1, 2]).expect("fixture reports processors");
        assert!(table[0] < table[1]);
        assert!(table[1] < table[2]);
    }

    #[test]
    fn empty_and_oversized_tables_are_absent() {
        assert_eq!(dense_ranks(&[]), None);
        let too_many: Vec<u32> = (0..257).collect();
        assert_eq!(dense_ranks(&too_many), None);
        let at_limit: Vec<u32> = (0..256).collect();
        assert!(dense_ranks(&at_limit).is_some());
    }

    #[test]
    fn dense_ranks_u8_handles_sparse_homogeneous_and_full_256_classes() {
        use super::dense_ranks_u8;

        assert_eq!(dense_ranks_u8(&[]), None);
        assert_eq!(
            dense_ranks_u8(&[9, 9, 9])
                .expect("homogeneous")
                .iter()
                .map(|c| c.rank())
                .collect::<Vec<_>>(),
            vec![0, 0, 0]
        );
        assert_eq!(
            dense_ranks_u8(&[200, 10, 200, 50])
                .expect("sparse")
                .iter()
                .map(|c| c.rank())
                .collect::<Vec<_>>(),
            vec![2, 0, 2, 1]
        );
        let all_256: Vec<u8> = (0..=255u8).rev().collect();
        let ranked = dense_ranks_u8(&all_256).expect("all 256 u8 values fit in EfficiencyClass");
        assert_eq!(ranked.len(), 256);
        assert_eq!(ranked[0].rank(), 255);
        assert_eq!(ranked[255].rank(), 0);
    }

    #[test]
    fn dense_ranks_handles_more_than_eight_unsorted_tiers() {
        let raw = [500, 100, 900, 200, 800, 300, 700, 400, 600, 1000, 50, 900];
        let expected = [5, 1, 9, 2, 8, 3, 7, 4, 6, 10, 0, 9];
        assert_eq!(ranks(&raw), expected);
    }
}
