#![expect(
    clippy::print_stdout,
    reason = "harness = false bench: stdout is how it reports timings"
)]

use std::hint::black_box;
use std::time::Instant;

use themis::CpuTopology;

const ITERATIONS: usize = 10_000;
const QUERY_ITERATIONS: usize = 100_000;
const LOGICAL_PROCESSORS: usize = 64;

fn main() {
    let started = Instant::now();
    let mut mapped_processors = 0usize;

    for _ in 0..ITERATIONS {
        let topology = black_box(CpuTopology::single_node(LOGICAL_PROCESSORS));
        mapped_processors += black_box(topology.processor_node_pairs().count());
    }

    let elapsed = started.elapsed();
    let nanos_per_iteration = elapsed.as_nanos() / ITERATIONS as u128;
    println!(
        "topology_single_node_iter: {nanos_per_iteration} ns/iter ({mapped_processors} mapped processors)"
    );

    let started = Instant::now();
    let mut proc_sum = 0u64;
    for _ in 0..QUERY_ITERATIONS {
        if let Some(p) = black_box(themis::current_processor()) {
            proc_sum = proc_sum.wrapping_add(u64::from(p));
        }
    }
    println!(
        "current_processor: {} ns/iter (checksum {proc_sum})",
        started.elapsed().as_nanos() / QUERY_ITERATIONS as u128
    );

    if let Ok(affinity) = themis::current_thread_affinity() {
        let started = Instant::now();
        let mut count = 0usize;
        for _ in 0..ITERATIONS {
            count += black_box(affinity.processors().count());
        }
        println!(
            "affinity_processors_iter: {} ns/iter (total {count})",
            started.elapsed().as_nanos() / ITERATIONS as u128
        );
    }

    if let Some(detected) = CpuTopology::detect() {
        let started = Instant::now();
        let mut eff_hits = 0usize;
        for _ in 0..QUERY_ITERATIONS {
            if black_box(detected.is_in_highest_class(0)).is_some() {
                eff_hits += 1;
            }
            if black_box(detected.smt().map(themis::CpuSmtView::physical_core_count)).is_some() {
                eff_hits += 1;
            }
        }
        println!(
            "efficiency_smt_query: {} ns/iter (hits {eff_hits})",
            started.elapsed().as_nanos() / QUERY_ITERATIONS as u128
        );
    }
}
