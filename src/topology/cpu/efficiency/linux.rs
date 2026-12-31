//! Linux core efficiency-class discovery.
//!
//! Prefers the Intel hybrid CPU-type directories, which name their members
//! directly, and falls back to the ARM `cpu_capacity` scalar. Parsing either
//! surface is [`super::sysfs`]; this file is only the reads that produce it.

use super::sysfs::{capacities_from_cpu_types, CPU_TYPE_NAMES};
use super::{classes_from_capacities, MAX_PROCESSOR_ID};
use crate::topology::types::EfficiencyClass;
use std::fs;
use std::path::Path;

/// Mainline Linux Intel hybrid PMU directories, ordered from least to most
/// performant (`/sys/devices/{cpu_lowpower,cpu_atom,cpu_core}/cpus`).
const MAINLINE_PMU_NAMES: [&str; 3] = ["cpu_lowpower", "cpu_atom", "cpu_core"];

pub(super) fn detect_from(
    cpu_root: &Path,
    logical_processors: usize,
) -> Option<Box<[EfficiencyClass]>> {
    if logical_processors == 0 || logical_processors > MAX_PROCESSOR_ID {
        return None;
    }

    // Prefer mainline Linux Intel hybrid PMU directories when present under
    // `<devices_root>/{cpu_lowpower,cpu_atom,cpu_core}/cpus`.
    if let Some(devices_root) = cpu_root.parent().and_then(Path::parent) {
        let pmu_lists: Vec<Option<String>> = MAINLINE_PMU_NAMES
            .iter()
            .map(|name| fs::read_to_string(devices_root.join(format!("{name}/cpus"))).ok())
            .collect();
        let pmu_refs: Vec<Option<&str>> = pmu_lists.iter().map(Option::as_deref).collect();
        if let Some(capacities) = capacities_from_cpu_types(&pmu_refs, logical_processors) {
            return classes_from_capacities(&capacities, logical_processors);
        }
    }

    let type_lists: Vec<Option<String>> = CPU_TYPE_NAMES
        .iter()
        .map(|name| fs::read_to_string(cpu_root.join(format!("types/{name}/cpulist"))).ok())
        .collect();
    let type_lists: Vec<Option<&str>> = type_lists
        .iter()
        .map(|list| list.as_deref())
        .collect::<Vec<_>>();
    if let Some(capacities) = capacities_from_cpu_types(&type_lists, logical_processors) {
        return classes_from_capacities(&capacities, logical_processors);
    }

    use std::fmt::Write;
    let mut path_buf = std::path::PathBuf::with_capacity(64);
    let mut rel = String::with_capacity(32);
    let mut capacities = Vec::with_capacity(logical_processors);
    for processor in 0..logical_processors {
        rel.clear();
        let _ = write!(&mut rel, "cpu{processor}/cpu_capacity");
        path_buf.clear();
        path_buf.push(cpu_root);
        path_buf.push(&rel);
        // Fail fast on the first missing or invalid `cpu_capacity` file instead
        // of issuing `P` ENOENT opens on non-hybrid x86_64 hosts.
        let contents = fs::read_to_string(&path_buf).ok()?;
        let value = contents.trim().parse::<u32>().ok()?;
        if value == 0 {
            return None;
        }
        capacities.push(value);
    }
    classes_from_capacities(&capacities, logical_processors)
}
