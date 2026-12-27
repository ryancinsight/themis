//! Current processor, NUMA-node and parallelism query functions.

mod cache;
mod parallelism;
mod platform;

#[cfg(test)]
mod tests;

pub use cache::{
    current_numa_node, graded_current_numa_node, graded_refresh_current_numa_node,
    refresh_current_numa_node,
};
pub use parallelism::effective_parallelism;
pub use platform::{current_processor, try_current_numa_node};
