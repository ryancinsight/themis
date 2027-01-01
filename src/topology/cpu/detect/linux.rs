//! Linux sysfs CPU topology detection.

use super::super::cache::detect_cache_levels_from;
use super::super::cpulist::{parse_cpu_set, parse_cpu_set_max};
use super::super::efficiency::detect_efficiency_classes_from;
use super::super::smt::detect_core_ids_from;
use super::super::{
    build_default_distance_row, build_processor_to_node, logical_processor_count, CpuTopology,
};
use crate::law::{MemoryTier, NumaNodeId, TopologyEpoch};
use crate::topology::types::NumaNode;
use crate::topology::{MAX_NUMA_NODE_IDS, MAX_PROCESSOR_ID};
use std::fs;
use std::path::Path;

// `CpuTopology::detect` exposes `Option<CpuTopology>` publicly: it models
// "no backend could produce a topology". Every current backend resolves to at
// least a single-node snapshot, but diverging one backend's signature would
// fork the seam that public contract sits on.
#[expect(
    clippy::unnecessary_wraps,
    reason = "platform detect backends share the Option-returning contract of CpuTopology::detect"
)]
pub(super) fn detect() -> Option<CpuTopology> {
    Some(detect_from(Path::new("/sys/devices/system")))
}

fn host_processor_span(cpu_root: &Path, processor_node_pairs: &[(u32, NumaNodeId)]) -> usize {
    let sysfs_span = ["present", "online", "possible"]
        .into_iter()
        .find_map(|name| {
            let text = fs::read_to_string(cpu_root.join(name)).ok()?;
            let max_id = parse_cpu_set_max(&text)?;
            usize::try_from(max_id).ok()?.checked_add(1)
        });
    let node_span = processor_node_pairs
        .iter()
        .filter_map(|(id, _)| usize::try_from(*id).ok()?.checked_add(1))
        .max();
    let span = match (sysfs_span, node_span) {
        (Some(a), Some(b)) => a.max(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => logical_processor_count(),
    };
    span.clamp(1, MAX_PROCESSOR_ID)
}

fn parse_canonical_node_id(name: &str) -> Option<u32> {
    let digits = name.strip_prefix("node")?;
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
    {
        return None;
    }
    digits.parse::<u32>().ok()
}

fn parse_distance_row(value: &str, node_ids: &[u32], from_index: usize) -> Vec<u32> {
    let fallback = || build_default_distance_row(node_ids.len(), from_index).into_vec();
    let max_node_span = node_ids
        .iter()
        .copied()
        .max()
        .and_then(|id| usize::try_from(id).ok()?.checked_add(1));
    let mut distances = Vec::with_capacity(node_ids.len());
    for token in value.split_whitespace() {
        if distances.len() >= MAX_NUMA_NODE_IDS {
            return fallback();
        }
        if !token.bytes().all(|b| b.is_ascii_digit()) || (token.len() > 1 && token.starts_with('0'))
        {
            return fallback();
        }
        let Ok(distance) = token.parse::<u32>() else {
            return fallback();
        };
        distances.push(distance);
    }
    if distances.is_empty()
        || (distances.len() != node_ids.len() && Some(distances.len()) != max_node_span)
    {
        return fallback();
    }
    distances
}

fn parse_node_cpulist(value: &str) -> Vec<u32> {
    if value.trim().is_empty() {
        return Vec::new();
    }
    parse_cpu_set(value).unwrap_or_default()
}

fn detect_from(sysfs_root: &Path) -> CpuTopology {
    let nodes_path = sysfs_root.join("node");
    let cpu_root = sysfs_root.join("cpu");
    let node_entries = fs::read_dir(&nodes_path).ok();
    let mut node_ids: Vec<u32> = node_entries
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| parse_canonical_node_id(&name))
        .filter(|&id| (id as usize) < MAX_NUMA_NODE_IDS)
        .collect();
    node_ids.sort_unstable();
    node_ids.dedup();
    node_ids.truncate(MAX_NUMA_NODE_IDS);

    if node_ids.is_empty() {
        let logical_processors = host_processor_span(&cpu_root, &[]);
        let mut topology = CpuTopology::single_node(logical_processors);
        topology.extras = super::super::topology::CpuExtras::from_parts(
            detect_cache_levels_from(&cpu_root),
            detect_efficiency_classes_from(&cpu_root, logical_processors),
            detect_core_ids_from(&cpu_root, logical_processors),
        );
        return topology;
    }

    let mut numa_nodes = Vec::with_capacity(node_ids.len());
    let mut processor_node_pairs = Vec::new();
    let mut claimed = [0u64; MAX_PROCESSOR_ID / 64];

    for (from_index, node_id_raw) in node_ids.iter().enumerate() {
        let node_id = NumaNodeId::new(*node_id_raw);
        let cpulist_path = nodes_path.join(format!("node{node_id_raw}/cpulist"));
        let mut processors = fs::read_to_string(cpulist_path)
            .map(|value| parse_node_cpulist(&value))
            .unwrap_or_default();
        // Prune malformed overlapping claims from later nodes so
        // `numa_nodes()` and `processor_to_numa_node()` stay consistent
        // without panicking `detect()`.
        processors.retain(|&processor| {
            let Ok(idx) = usize::try_from(processor) else {
                return false;
            };
            let Some(word) = claimed.get_mut(idx / 64) else {
                return false;
            };
            let bit = 1u64 << (idx % 64);
            if *word & bit != 0 {
                return false;
            }
            *word |= bit;
            true
        });

        for processor in &processors {
            processor_node_pairs.push((*processor, node_id));
        }

        let distance_path = nodes_path.join(format!("node{node_id_raw}/distance"));
        let distances = fs::read_to_string(distance_path).map_or_else(
            |_| build_default_distance_row(node_ids.len(), from_index).into_vec(),
            |value| parse_distance_row(&value, &node_ids, from_index),
        );

        numa_nodes.push(NumaNode {
            id: node_id,
            processors: processors.into_boxed_slice(),
            distances: distances.into_boxed_slice(),
            memory_tier: MemoryTier::Dram,
        });
    }

    let logical_processors = host_processor_span(&cpu_root, &processor_node_pairs);
    let is_uniform_node_zero = numa_nodes.len() == 1
        && numa_nodes[0].id == NumaNodeId::ZERO
        && numa_nodes[0].processors.len() == logical_processors
        && numa_nodes[0]
            .processors
            .iter()
            .enumerate()
            .all(|(i, &p)| p as usize == i);
    let processor_to_node = (!is_uniform_node_zero)
        .then(|| build_processor_to_node(logical_processors, &processor_node_pairs));
    CpuTopology::from_tables(
        TopologyEpoch::INITIAL,
        numa_nodes.into_boxed_slice(),
        processor_to_node,
        logical_processors,
        super::super::topology::CpuExtras::from_parts(
            detect_cache_levels_from(&cpu_root),
            detect_efficiency_classes_from(&cpu_root, logical_processors),
            detect_core_ids_from(&cpu_root, logical_processors),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::detect_from;
    use crate::law::NumaNodeId;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempSysfs(PathBuf);

    impl TempSysfs {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "themis_linux_detect_{label}_{}_{id}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("cpu")).expect("create cpu dir");
            Self(path)
        }

        fn write(&self, rel: &str, contents: &str) {
            let full = self.0.join(rel);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).expect("create parent dir");
            }
            fs::write(full, contents).expect("write fixture file");
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempSysfs {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn hybrid_snapshot_sizes_from_possible_ignoring_host_parallelism() {
        let fixture = TempSysfs::new("hybrid16");
        fixture.write("cpu/possible", "0-15\n");
        fixture.write("node/node0/cpulist", "0-15\n");
        fixture.write("node/node0/distance", "10\n");
        for cpu in 0..16 {
            let cap = if cpu < 8 { "446\n" } else { "1024\n" };
            fixture.write(&format!("cpu/cpu{cpu}/cpu_capacity"), cap);
            fixture.write(
                &format!("cpu/cpu{cpu}/topology/thread_siblings_list"),
                &format!("{cpu}\n"),
            );
        }

        let topology = detect_from(fixture.path());
        assert_eq!(topology.logical_processors(), 16);
        assert_eq!(topology.processor_to_numa_node(15), Some(NumaNodeId::ZERO));
        let eff = topology.efficiency().expect("hybrid efficiency table");
        assert!(eff.is_hybrid());
        assert_eq!(
            eff.processor_class(15)
                .map(crate::topology::types::EfficiencyClass::rank),
            Some(1)
        );
        assert_eq!(
            eff.processor_class(0)
                .map(crate::topology::types::EfficiencyClass::rank),
            Some(0)
        );
        let smt = topology.smt().expect("core_ids table");
        assert_eq!(smt.physical_core_count(), 16);
        assert!(smt.core_of(15).is_some());
    }

    #[test]
    fn no_numa_fallback_sizes_single_node_from_possible() {
        let fixture = TempSysfs::new("nonuma16");
        fixture.write("cpu/possible", "0-15\n");

        let topology = detect_from(fixture.path());
        assert_eq!(topology.logical_processors(), 16);
        assert_eq!(topology.processor_to_numa_node(15), Some(NumaNodeId::ZERO));
    }

    #[test]
    fn no_numa_fallback_preserves_efficiency_and_smt() {
        let fixture = TempSysfs::new("nonuma_hybrid");
        fixture.write("cpu/possible", "0-3\n");
        for cpu in 0..4 {
            let cap = if cpu < 2 { "512\n" } else { "1024\n" };
            fixture.write(&format!("cpu/cpu{cpu}/cpu_capacity"), cap);
            fixture.write(
                &format!("cpu/cpu{cpu}/topology/thread_siblings_list"),
                &format!("{cpu}\n"),
            );
        }

        let topology = detect_from(fixture.path());
        assert_eq!(topology.logical_processors(), 4);
        assert!(topology
            .efficiency()
            .is_some_and(crate::topology::cpu::CpuEfficiencyView::is_hybrid));
        assert_eq!(
            topology
                .smt()
                .map(crate::topology::cpu::CpuSmtView::physical_core_count),
            Some(4)
        );
    }

    #[test]
    fn noncanonical_node_dir_names_are_ignored() {
        let fixture = TempSysfs::new("noncanonical_node");
        fixture.write("cpu/possible", "0-1\n");
        fixture.write("node/node0/cpulist", "0-1\n");
        fixture.write("node/node0/distance", "10\n");
        fixture.write("node/node00/cpulist", "0-1\n");
        fixture.write("node/node+0/cpulist", "0-1\n");

        let topology = detect_from(fixture.path());
        assert_eq!(topology.numa_nodes().len(), 1);
        assert_eq!(topology.numa_nodes()[0].id, NumaNodeId::ZERO);
    }

    #[test]
    fn malformed_distance_row_falls_back_to_defaults() {
        let fixture = TempSysfs::new("bad_distance");
        fixture.write("cpu/possible", "0-3\n");
        fixture.write("node/node0/cpulist", "0-1\n");
        fixture.write("node/node0/distance", "10 bogus 20\n");
        fixture.write("node/node1/cpulist", "2-3\n");
        fixture.write("node/node1/distance", "20 10\n");

        let topology = detect_from(fixture.path());
        assert_eq!(
            &*topology.numa_nodes()[0].distances,
            &[
                crate::topology::cpu::LOCAL_DISTANCE,
                crate::topology::cpu::REMOTE_DISTANCE
            ]
        );
        assert_eq!(&*topology.numa_nodes()[1].distances, &[20, 10]);
    }

    #[test]
    fn malformed_node_cpulist_is_rejected_completely() {
        let fixture = TempSysfs::new("bad_cpulist");
        fixture.write("cpu/possible", "0-3\n");
        fixture.write("node/node0/cpulist", "0-1,broken\n");
        fixture.write("node/node0/distance", "10\n");

        let topology = detect_from(fixture.path());
        assert!(topology.numa_nodes()[0].processors.is_empty());
    }

    #[test]
    fn mainline_intel_hybrid_pmu_paths_are_detected() {
        let fixture = TempSysfs::new("mainline_pmu");
        let cpu_root = fixture.path().join("system/cpu");
        fs::create_dir_all(&cpu_root).expect("create system/cpu");
        fixture.write("cpu_lowpower/cpus", "0\n");
        fixture.write("cpu_atom/cpus", "1-2\n");
        fixture.write("cpu_core/cpus", "3\n");

        let classes =
            super::detect_efficiency_classes_from(&cpu_root, 4).expect("mainline PMU hybrid");
        assert!(classes[0].rank() < classes[1].rank());
        assert_eq!(classes[1].rank(), classes[2].rank());
        assert!(classes[1].rank() < classes[3].rank());
    }

    #[test]
    fn present_mask_takes_precedence_over_hotplug_possible_ceiling() {
        let fixture = TempSysfs::new("present_over_possible");
        fixture.write("cpu/possible", "0-63\n");
        fixture.write("cpu/present", "0-3\n");
        fixture.write("node/node0/cpulist", "0-3\n");
        fixture.write("node/node0/distance", "10\n");
        for cpu in 0..4 {
            let cap = if cpu < 2 { "512\n" } else { "1024\n" };
            fixture.write(&format!("cpu/cpu{cpu}/cpu_capacity"), cap);
            fixture.write(
                &format!("cpu/cpu{cpu}/topology/thread_siblings_list"),
                &format!("{cpu}\n"),
            );
        }

        let topology = detect_from(fixture.path());
        assert_eq!(topology.logical_processors(), 4);
        assert!(topology.efficiency().is_some());
        assert!(topology.smt().is_some());
    }

    #[test]
    fn overlapping_node_cpulists_keep_first_claim_without_panicking() {
        let fixture = TempSysfs::new("overlap_nodes");
        fixture.write("cpu/present", "0-3\n");
        fixture.write("node/node0/cpulist", "0-2\n");
        fixture.write("node/node0/distance", "10 20\n");
        fixture.write("node/node1/cpulist", "2-3\n");
        fixture.write("node/node1/distance", "20 10\n");

        let topology = detect_from(fixture.path());
        assert_eq!(&*topology.numa_nodes()[0].processors, &[0, 1, 2]);
        assert_eq!(&*topology.numa_nodes()[1].processors, &[3]);
        assert_eq!(topology.processor_to_numa_node(2), Some(NumaNodeId::new(0)));
        assert_eq!(topology.processor_to_numa_node(3), Some(NumaNodeId::new(1)));
    }
}
