//! Query unit tests.

#[cfg(all(any(target_os = "linux", windows), not(miri)))]
mod pin;

#[cfg(feature = "std")]
use super::graded_refresh_current_numa_node;
use super::{
    current_numa_node, effective_parallelism, graded_current_numa_node, refresh_current_numa_node,
    try_current_numa_node,
};
use crate::{current_thread_affinity, NumaNodeId, Provenance};

#[test]
fn refresh_and_try_report_the_same_os_node() {
    on_pinned_thread(|| {
        let reported = try_current_numa_node();
        assert_eq!(
            refresh_current_numa_node(),
            reported.unwrap_or(NumaNodeId::ZERO)
        );
    });
}

// With `std`, the placement query is the thread's cached OS node; without it
// there is no cache and the query is node 0 whatever the OS reports (ADR 0006,
// Consequences).
#[cfg(feature = "std")]
#[test]
fn cached_node_follows_the_reported_node() {
    on_pinned_thread(|| {
        let reported = try_current_numa_node();
        assert_eq!(
            current_numa_node(),
            reported.unwrap_or(NumaNodeId::ZERO),
            "an unset cache is filled from the OS report"
        );

        let refreshed = refresh_current_numa_node();
        assert_eq!(refreshed, reported.unwrap_or(NumaNodeId::ZERO));
        assert_eq!(current_numa_node(), refreshed);
    });
}

#[cfg(not(feature = "std"))]
#[test]
fn placement_node_is_zero_whatever_the_os_reports() {
    on_pinned_thread(|| {
        let reported = try_current_numa_node();
        assert_eq!(
            refresh_current_numa_node(),
            reported.unwrap_or(NumaNodeId::ZERO),
            "a refresh still reads the OS"
        );
        assert_eq!(current_numa_node(), NumaNodeId::ZERO);
    });
}

#[test]
fn effective_parallelism_matches_the_affinity_width() {
    let graded = effective_parallelism();
    assert!(*graded.value() >= 1, "a width is at least one");
    if let Ok(affinity) = current_thread_affinity() {
        // The affinity mask was read by this call: measured, and the
        // width is its length — under a restricted mask (taskset, a
        // cpuset) this is the restricted width, not the host span.
        assert_eq!(graded.grade(), Provenance::Measured);
        assert_eq!(*graded.value(), affinity.len() as usize);
    }
}

// The graded node query separates what `current_numa_node` merges: the
// first call on a thread probes, later calls serve the cache, and the
// node-zero fallback for an unreported node is graded as the default it
// is — and is not cached into a later `Cached`.
#[cfg(feature = "std")]
#[test]
fn graded_node_reports_probe_then_cache() {
    on_pinned_thread(|| {
        let reported = try_current_numa_node();
        let first = graded_current_numa_node();
        assert_eq!(*first.value(), reported.unwrap_or(NumaNodeId::ZERO));
        if let Some(node) = reported {
            assert_eq!(first.grade(), Provenance::Measured);
            assert_eq!(*first.value(), node);
            let second = graded_current_numa_node();
            assert_eq!(second.grade(), Provenance::Cached);
            assert_eq!(second.value(), first.value());
        } else {
            assert_eq!(first.grade(), Provenance::Defaulted);
            assert_eq!(
                graded_refresh_current_numa_node().grade(),
                Provenance::Defaulted,
                "the fallback is re-probed, not served from a cache it filled"
            );
        }
    });
}

#[cfg(feature = "std")]
#[test]
fn graded_refresh_never_reports_cached() {
    on_pinned_thread(|| {
        let reported = try_current_numa_node();
        // Fill the cache first: a refresh must still probe, not serve it.
        let _ = graded_current_numa_node();
        let refreshed = graded_refresh_current_numa_node();
        assert_eq!(*refreshed.value(), reported.unwrap_or(NumaNodeId::ZERO));
        assert_eq!(
            refreshed.grade(),
            if reported.is_some() {
                Provenance::Measured
            } else {
                Provenance::Defaulted
            }
        );
    });
}

#[cfg(not(feature = "std"))]
#[test]
fn graded_node_is_defaulted_zero_without_std() {
    let graded = graded_current_numa_node();
    assert_eq!(*graded.value(), NumaNodeId::ZERO);
    assert_eq!(graded.grade(), Provenance::Defaulted);
}

/// Runs `check` on a fresh thread confined to one processor, so every probe
/// inside it reads one node and the harness thread is never left pinned.
fn on_pinned_thread(check: fn()) {
    std::thread::spawn(move || {
        #[cfg(all(any(target_os = "linux", windows), not(miri)))]
        if let Some(&processor) = pin::allowed_processors().first() {
            pin::pin_to(processor);
        }
        check();
    })
    .join()
    .expect("invariant: the assertions run inside the closure and are joined here");
}

#[cfg(all(feature = "std", any(target_os = "linux", windows), not(miri)))]
#[test]
fn query_reports_the_processor_a_pinned_thread_runs_on() {
    use super::current_processor;
    use crate::{bind_current_thread, current_thread_affinity};

    // A fresh thread, so the harness thread is never left pinned. The expected
    // processor comes from the OS affinity API, not from `current_processor`.
    std::thread::spawn(|| {
        let running = current_processor().expect("the OS reports the running processor");
        let allowed = current_thread_affinity().expect("a running thread reports its affinity");
        assert!(allowed.contains(running));
        assert_eq!(bind_current_thread(running), Ok(()));

        // Pinned to one processor, every later report is that processor.
        for _ in 0..64 {
            assert_eq!(current_processor(), Some(running));
        }
    })
    .join()
    .expect("invariant: the assertions run inside the closure and are joined here");
}

#[cfg(all(feature = "std", target_os = "linux", not(miri)))]
#[test]
fn linux_query_reports_the_node_the_topology_assigns_to_a_pinned_processor() {
    use super::current_processor;
    use crate::{bind_current_thread, CpuTopology};

    std::thread::spawn(|| {
        let running = current_processor().expect("the getcpu syscall reports the running cpu");
        assert_eq!(bind_current_thread(running), Ok(()));

        let node = try_current_numa_node().expect("a reported processor carries its node");
        if let Some(expected) =
            CpuTopology::detect().and_then(|topology| topology.processor_to_numa_node(running))
        {
            assert_eq!(node, expected);
        }
    })
    .join()
    .expect("invariant: the assertions run inside the closure and are joined here");
}
