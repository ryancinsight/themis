//! CPU, GPU, TPU, NPU, and custom accelerator topology representations.

mod accelerator;
mod cpu;
mod gpu;
mod npu;
mod tpu;
mod types;

/// Exclusive upper bound on NUMA node ids across every backend.
///
/// Processor ids are `u32`, and a NUMA node id is bounded far below that: the
/// dense index tables, the adjacency tables, and the placement-region tag
/// bitmap all size themselves from this cap, so a malformed platform report can
/// never drive an allocation past it. Every consumer of the number — the table
/// builders, all three detection backends, and the locality probes — shares
/// this one value.
pub(crate) const MAX_NUMA_NODE_IDS: usize = 1024;

/// Exclusive upper bound on logical processor ids across every backend.
///
/// Processor ids are `u32` throughout the crate; this is the tighter bound the
/// detection paths and the locality probes enforce so a malformed platform
/// mask cannot size an allocation and no path reports an id the others
/// reject.
#[cfg(any(
    all(feature = "std", any(windows, target_os = "linux", test)),
    all(any(windows, target_os = "linux"), not(miri))
))]
pub(crate) const MAX_PROCESSOR_ID: usize = 32_768;

pub use accelerator::{AcceleratorTopology, CustomAcceleratorTopology};
pub use cpu::{
    bind_current_thread, bind_current_thread_to, current_thread_affinity, AffinityChange,
    BindError, ThreadAffinity,
};
pub use cpu::{CpuEfficiencyView, CpuSmtView, CpuTopology, EfficiencyTier};
#[cfg(windows)]
pub use cpu::{ProcessorAffinityGroups, ProcessorGroupAffinity};
pub use gpu::GpuTopology;
pub use npu::NpuTopology;
pub use tpu::TpuTopology;
pub use types::{
    CacheLevel, CoreId, CustomAcceleratorProperties, EfficiencyClass, GpuDeviceProperties,
    NpuDeviceProperties, NumaNode, TpuDeviceProperties,
};

// Test-only re-export of CPU table builders so the crate root can surface them
// via `pub use topology::{build_*}` under the `testing` feature. The builders
// are `pub` at `cpu::tables::*` but `cpu` is a private module at `topology`.
#[cfg(any(test, feature = "testing"))]
pub use cpu::{
    build_adjacent_nodes, build_default_distance_row, build_node_to_index, build_processor_to_node,
};
