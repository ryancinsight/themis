//! Topology structural types.

mod accelerator;
mod cpu;
mod gpu;
mod npu;
mod tpu;

pub use accelerator::CustomAcceleratorProperties;
pub use cpu::{CacheLevel, CoreId, EfficiencyClass, NumaNode};
pub use gpu::GpuDeviceProperties;
pub use npu::NpuDeviceProperties;
pub use tpu::TpuDeviceProperties;
