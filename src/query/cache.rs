//! Thread-local NUMA-node query cache.

use super::platform::{query_numa_node_or_default, try_current_numa_node};
use crate::law::{Graded, NumaNodeId, Provenance};

#[cfg(feature = "std")]
melinoe::thread_cached! {
    pub(crate) mod cached_node: NumaNodeId;
}

/// Returns the cached NUMA node for the calling thread.
#[must_use]
#[inline]
pub fn current_numa_node() -> NumaNodeId {
    #[cfg(feature = "std")]
    {
        cached_node::get_or_init(query_numa_node_or_default)
    }

    #[cfg(not(feature = "std"))]
    {
        NumaNodeId::ZERO
    }
}

/// Refreshes and returns the calling thread's NUMA node.
#[must_use]
#[inline]
pub fn refresh_current_numa_node() -> NumaNodeId {
    let node = query_numa_node_or_default();
    #[cfg(feature = "std")]
    {
        cached_node::set(node);
    }
    node
}

/// Probes the calling thread's NUMA node and grades the outcome: the
/// platform's report is [`Provenance::Measured`], and the node-zero
/// fallback for an unreported node is [`Provenance::Defaulted`].
fn graded_probe() -> Graded<NumaNodeId> {
    match try_current_numa_node() {
        Some(node) => Graded::new(node, Provenance::Measured),
        None => Graded::new(NumaNodeId::ZERO, Provenance::Defaulted),
    }
}

/// Returns the calling thread's NUMA node with the [`Provenance`] it was
/// obtained at.
///
/// The value is always the value [`current_numa_node`] returns; the
/// grade separates the cases that accessor merges:
///
/// - a value served from the thread-local cache is
///   [`Provenance::Cached`]: it was measured when the cache was filled,
///   and the grade carries **no freshness bound** — themis has no live
///   [`TopologyEpoch`](crate::TopologyEpoch) source to invalidate
///   against, so a cached value is a past measurement of unknown age,
///   not a current one;
/// - a value this call probed because the cache was empty is
///   [`Provenance::Measured`], and the probe fills the cache;
/// - where the platform reports no node, the value is node zero at
///   [`Provenance::Defaulted`] — the same fallback
///   [`current_numa_node`] makes, now labelled — and the fallback is
///   *not* cached, so a later call probes again rather than upgrading
///   the default to `Cached`.
///
/// One seam remains: the ungraded accessors in this module cache the
/// node-zero fallback when they fill an empty cache, and a value cached
/// that way is indistinguishable from a measured one, so this accessor
/// reports it as `Cached`. Consumers that must never mistake the
/// fallback for a report use [`try_current_numa_node`] or
/// [`graded_refresh_current_numa_node`].
#[must_use]
#[inline]
pub fn graded_current_numa_node() -> Graded<NumaNodeId> {
    #[cfg(feature = "std")]
    {
        if let Some(node) = cached_node::get() {
            return Graded::new(node, Provenance::Cached);
        }
        let graded = graded_probe();
        if graded.grade() == Provenance::Measured {
            cached_node::set(*graded.value());
        }
        graded
    }

    #[cfg(not(feature = "std"))]
    {
        Graded::defaulted(NumaNodeId::ZERO)
    }
}

/// Refreshes and returns the calling thread's NUMA node with the
/// [`Provenance`] it was obtained at.
///
/// Unlike [`graded_current_numa_node`] this always probes, so the grade
/// is [`Provenance::Measured`] when the platform reports a node and
/// [`Provenance::Defaulted`] for the node-zero fallback; it never
/// returns [`Provenance::Cached`]. A measured result replaces the
/// thread-local cache, as [`refresh_current_numa_node`] does; the
/// fallback does not, for the reason given there.
#[must_use]
#[inline]
pub fn graded_refresh_current_numa_node() -> Graded<NumaNodeId> {
    let graded = graded_probe();
    #[cfg(feature = "std")]
    if graded.grade() == Provenance::Measured {
        cached_node::set(*graded.value());
    }
    graded
}
