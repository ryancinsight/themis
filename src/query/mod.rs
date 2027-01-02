//! Current processor and NUMA-node query functions.

mod cache;
mod platform;

#[cfg(test)]
mod tests;

#[cfg(all(test, any(target_os = "linux", windows), not(miri), feature = "std"))]
pub(crate) use cache::cached_node;
pub(crate) use cache::invalidate_current_numa_node;
pub use cache::{current_numa_node, refresh_current_numa_node};
pub use platform::{current_processor, try_current_numa_node};
