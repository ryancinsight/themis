//! The process's effective parallelism, graded by how it was obtained.

use crate::law::Graded;
use crate::topology::current_thread_affinity;

/// Returns how wide this process may run: the number of processors the
/// calling thread's affinity mask admits, graded by how the number was
/// obtained.
///
/// The derivation chain, strongest grade first:
///
/// - the calling thread's affinity, read from the operating system by
///   this call, is [`Provenance::Measured`], and its length is the
///   width;
/// - where the target has no affinity backend, the standard library's
///   `available_parallelism` is [`Provenance::Derived`]: std computes it
///   from platform state (affinity and cgroup quota) rather than
///   reporting a value themis read itself;
/// - where neither is available the width is one, at
///   [`Provenance::Defaulted`] — a serial fallback, not a report.
///
/// This is the named query for a question consumers previously answered
/// by reading [`CpuTopology::logical_processors`] as a width. That
/// count is a snapshot property (on Linux, the host's processor span);
/// under a restricted affinity it overstates the width the process may
/// actually use, which is how pools came to be sized for processors the
/// process cannot run on. A caller-supplied width is the caller's own
/// assertion: wrap it with [`Graded::asserted`] rather than expecting
/// this query to invent it.
///
/// The width is stated for the calling thread's mask. A process that
/// gives different threads different masks should ask on each worker.
///
/// [`CpuTopology::logical_processors`]: crate::CpuTopology::logical_processors
/// [`Provenance::Measured`]: crate::Provenance::Measured
/// [`Provenance::Derived`]: crate::Provenance::Derived
/// [`Provenance::Defaulted`]: crate::Provenance::Defaulted
#[must_use]
pub fn effective_parallelism() -> Graded<usize> {
    if let Ok(affinity) = current_thread_affinity() {
        return Graded::measured(affinity.len() as usize);
    }
    #[cfg(feature = "std")]
    if let Ok(count) = std::thread::available_parallelism() {
        return Graded::derived(usize::from(count));
    }
    Graded::defaulted(1)
}
