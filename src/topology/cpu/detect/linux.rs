//! Linux sysfs CPU topology detection.

use super::super::cache::detect_cache_levels_from;
use super::super::cpulist::parse_cpu_set;
use super::super::efficiency::detect_efficiency_classes_from;
use super::super::smt::detect_core_ids_from;
use super::super::{
    build_adjacent_nodes, build_default_distance_row, build_node_to_index, build_processor_to_node,
    logical_processor_count, CpuTopology,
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
    let sysfs_span = ["possible", "present"].into_iter().find_map(|name| {
        let text = fs::read_to_string(cpu_root.join(name)).ok()?;
        let cpus = parse_cpu_set(&text)?;
        let max_id = *cpus.last()?;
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

fn detect_from(sysfs_root: &Path) -> CpuTopology {
    let nodes_path = sysfs_root.join("node");
    let cpu_root = sysfs_root.join("cpu");
    let node_entries = fs::read_dir(&nodes_path).ok();
    let mut node_ids: Vec<u32> = node_entries
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter_map(|name| name.strip_prefix("node")?.parse::<u32>().ok())
        .filter(|&id| (id as usize) < MAX_NUMA_NODE_IDS)
        .take(MAX_NUMA_NODE_IDS)
        .collect();
    node_ids.sort_unstable();

    if node_ids.is_empty() {
        return CpuTopology::single_node(host_processor_span(&cpu_root, &[]));
    }

    let mut numa_nodes = Vec::with_capacity(node_ids.len());
    let mut processor_node_pairs = Vec::new();

    for (from_index, node_id_raw) in node_ids.iter().enumerate() {
        let node_id = NumaNodeId::new(*node_id_raw);
        let cpulist_path = nodes_path.join(format!("node{node_id_raw}/cpulist"));
        // Strict, like the cache and efficiency readers: a malformed list
        // is an unreadable one (empty membership), never a silent subset
        // of the node's processors.
        let processors = fs::read_to_string(cpulist_path)
            .map(|value| parse_cpu_set(&value).unwrap_or_default())
            .unwrap_or_default();

        for processor in &processors {
            processor_node_pairs.push((*processor, node_id));
        }

        let distance_path = nodes_path.join(format!("node{node_id_raw}/distance"));
        let distances = fs::read_to_string(distance_path).map_or_else(
            |_| build_default_distance_row(node_ids.len(), from_index).into_vec(),
            |value| {
                value
                    .split_whitespace()
                    .filter_map(|part| part.parse::<u32>().ok())
                    .take(MAX_NUMA_NODE_IDS)
                    .collect::<Vec<_>>()
            },
        );

        numa_nodes.push(NumaNode {
            id: node_id,
            processors: processors.into_boxed_slice(),
            distances: distances.into_boxed_slice(),
            memory_tier: MemoryTier::Dram,
        });
    }

    let logical_processors = host_processor_span(&cpu_root, &processor_node_pairs);
    let processor_to_node = build_processor_to_node(logical_processors, &processor_node_pairs);
    let node_to_index = build_node_to_index(&numa_nodes);
    let adjacent_nodes = build_adjacent_nodes(&numa_nodes);
    CpuTopology {
        epoch: TopologyEpoch::INITIAL,
        numa_nodes: numa_nodes.into_boxed_slice(),
        node_to_index,
        processor_to_node,
        adjacent_nodes,
        logical_processors,
        cache_levels: detect_cache_levels_from(&cpu_root),
        efficiency_classes: detect_efficiency_classes_from(&cpu_root, logical_processors),
        core_ids: detect_core_ids_from(&cpu_root, logical_processors),
    }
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
    fn malformed_node_cpulist_yields_empty_membership_not_a_subset() {
        // The pre-fix tolerant parse dropped the broken range and kept
        // [0, 1, 2, 3]: a fabricated subset of the node's membership.
        let fixture = TempSysfs::new("cpulistbad");
        fixture.write("cpu/possible", "0-11\n");
        fixture.write("node/node0/cpulist", "0-3,8-broken\n");
        fixture.write("node/node0/distance", "10\n");

        let topology = detect_from(fixture.path());
        assert!(
            topology.numa_nodes()[0].processors.is_empty(),
            "a malformed cpulist is an unreadable one, not a partial one"
        );
        assert_eq!(topology.processor_to_numa_node(1), None);
    }

    #[test]
    fn no_numa_fallback_sizes_single_node_from_possible() {
        let fixture = TempSysfs::new("nonuma16");
        fixture.write("cpu/possible", "0-15\n");

        let topology = detect_from(fixture.path());
        assert_eq!(topology.logical_processors(), 16);
        assert_eq!(topology.processor_to_numa_node(15), Some(NumaNodeId::ZERO));
    }
}
