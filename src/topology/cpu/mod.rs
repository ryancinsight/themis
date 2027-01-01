//! CPU topology snapshot and accessors.

#[cfg(all(windows, not(target_pointer_width = "64")))]
compile_error!("themis-topology supports 64-bit Windows targets only");

#[cfg(any(windows, all(test, feature = "std")))]
mod affinity;
mod binding;
mod cache;
// Shared by the Linux NUMA and cache backends and by the Intel hybrid CPU-type
// parser. Filesystem fixtures exercise the Linux cache reader on every host.
#[cfg(all(feature = "std", any(target_os = "linux", test)))]
mod cpulist;
mod detect;
#[cfg(all(feature = "std", any(windows, target_os = "linux", test)))]
mod efficiency;
mod efficiency_view;
#[cfg(all(feature = "std", any(windows, target_os = "linux")))]
mod smt;
mod smt_view;
mod tables;
mod topology;

// Both detection helpers exist only where a backend reads them; on a target
// with neither they would be dead code under the lint floor.
#[cfg(windows)]
pub use affinity::{ProcessorAffinityGroups, ProcessorGroupAffinity};
pub use binding::{
    bind_current_thread, bind_current_thread_to, current_thread_affinity, AffinityChange,
    BindError, ThreadAffinity,
};
#[cfg(all(feature = "std", windows))]
pub(crate) use cache::detect_cache_levels;
#[cfg(all(feature = "std", windows))]
use efficiency::detect_efficiency_classes_from_entries;
pub use efficiency_view::{CpuEfficiencyView, EfficiencyTier};
#[cfg(all(feature = "std", windows))]
use smt::detect_core_ids_from_entries;
pub use smt_view::CpuSmtView;
// Integration tests consume the library without cfg(test). The explicit
// testing feature exposes only these portable builders on other targets;
// default production builds retain the existing host-backend gates.
#[cfg(any(
    test,
    feature = "testing",
    all(feature = "std", any(windows, target_os = "linux"))
))]
pub use tables::{
    build_adjacent_nodes, build_default_distance_row, build_node_to_index, build_processor_to_node,
};
pub use tables::{LOCAL_DISTANCE, REMOTE_DISTANCE};
pub(crate) use topology::logical_processor_count;
pub use topology::CpuTopology;

// Efficiency detection is `std`-gated; `CpuEfficiencyView`, the efficiency
// queries and `CpuTopology::detect` compile without `std`. These tests
// allocate, so they build with `std` rather than under bare `cfg(test)`.
#[cfg(all(test, feature = "std"))]
mod tests;
