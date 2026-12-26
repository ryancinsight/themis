use melinoe::sync::SyncRegionToken;
use melinoe::{CellSliceExt, MelinoeMut, MelinoeRef};

use super::cell::{ConstPinnedCell, ConstPinnedSlice, NumaPinnedSlice, PinnedCell, PinnedSlice};
use super::static_cell::ConstNumaPinnedSlice;

/// A node-specific placement capability.
pub struct NumaNodePlacement<'brand> {
    pub(super) node_id: crate::NumaNodeId,
    pub(super) token: SyncRegionToken<'brand>,
}

impl<'brand> NumaNodePlacement<'brand> {
    /// Returns the assigned NUMA node ID.
    #[must_use]
    pub const fn node_id(&self) -> crate::NumaNodeId {
        self.node_id
    }

    /// Reads state from a cell pinned to the same NUMA node.
    #[inline]
    pub fn read<'a, C, T>(&'a self, cell: &'a C) -> Option<MelinoeRef<'a, 'brand, T>>
    where
        C: PinnedCell<'brand, T> + ?Sized,
    {
        if self.node_id == cell.node_id() {
            Some(cell.cell().borrow(&self.token))
        } else {
            None
        }
    }

    /// Writes state to a cell pinned to the same NUMA node.
    #[inline]
    pub fn write<'a, C, T>(&'a mut self, cell: &'a C) -> Option<MelinoeMut<'a, 'brand, T>>
    where
        C: PinnedCell<'brand, T> + ?Sized,
    {
        if self.node_id == cell.node_id() {
            Some(cell.cell().borrow_mut(&mut self.token))
        } else {
            None
        }
    }

    /// Reads a slice pinned to the same NUMA node.
    #[inline]
    pub fn read_slice<'a, S, T>(&'a self, slice: &'a S) -> Option<&'a [T]>
    where
        S: PinnedSlice<'brand, T> + ?Sized,
    {
        if self.node_id == slice.node_id() {
            Some(slice.cells().borrow_slice(&self.token))
        } else {
            None
        }
    }

    /// Writes to a slice pinned to the same NUMA node.
    #[inline]
    pub fn write_slice<'a, S, T>(&'a mut self, slice: &'a S) -> Option<&'a mut [T]>
    where
        S: PinnedSlice<'brand, T> + ?Sized,
    {
        if self.node_id == slice.node_id() {
            Some(slice.cells().borrow_slice_mut(&mut self.token))
        } else {
            None
        }
    }

    /// Mutate disjoint portions of a matching, uniquely owned pinned slice
    /// through Melinoe's parallel partition driver.
    ///
    /// The mutable slice borrow establishes unique ownership; this permit adds
    /// the dynamic NUMA-node validation before Melinoe executes the shards.
    ///
    /// # Execution is delegated, and the driver is chosen process-wide
    ///
    /// Themis owns the locality law and explicitly does not own scheduling, so
    /// the work is handed to Melinoe's partition driver and *where it runs* is
    /// decided by whichever executor is registered process-wide at call time.
    /// Two cases:
    ///
    /// - **An executor is registered** (for example because the scheduling
    ///   layer has been initialized): the shards run on that pool and no OS
    ///   threads are created per call. This is the intended path for
    ///   NUMA-placement workloads, which are fine-grained enough that
    ///   per-call thread creation dominates.
    /// - **No executor is registered**: Melinoe falls back to spawning and
    ///   joining `min(parts, len) − 1` OS threads, at roughly 30 µs per shard,
    ///   with no affinity applied. The parallel call is then usually slower
    ///   than the serial equivalent for small regions, and binding decisions
    ///   are not honoured, so this path is not a substitute for the pool.
    ///
    /// Registration is process-global and read per call, and scheduling layers
    /// typically register lazily on first access — so initialize the scheduler
    /// before partitioning rather than relying on it being primed by luck.
    /// See `melinoe::sync::register_parallel_executor`.
    #[cfg(feature = "std")]
    #[inline]
    pub fn partition_for_each_mut_with<T, F>(
        &mut self,
        slice: &mut NumaPinnedSlice<'brand, T>,
        plan: impl melinoe::sync::PartitionPolicy,
        f: F,
    ) -> Option<()>
    where
        T: Send,
        F: Fn(usize, &mut [T]) + Sync,
    {
        if self.node_id != slice.node_id() {
            return None;
        }
        melinoe::sync::partition_for_each_with(slice.cells_mut(), plan, |start, mut shard| {
            f(start, shard.as_mut_slice());
        });
        Some(())
    }

    /// Map disjoint portions of a matching, uniquely owned pinned slice
    /// through Melinoe's parallel partition driver, returning per-shard results
    /// in partition order.
    #[cfg(feature = "std")]
    #[inline]
    pub fn partition_map_mut_with<T, R, F>(
        &mut self,
        slice: &mut NumaPinnedSlice<'brand, T>,
        plan: impl melinoe::sync::PartitionPolicy,
        f: F,
    ) -> Option<std::vec::Vec<R>>
    where
        T: Send,
        R: Send,
        F: Fn(usize, &mut [T]) -> R + Sync,
    {
        if self.node_id != slice.node_id() {
            return None;
        }
        Some(melinoe::sync::partition_map_with(
            slice.cells_mut(),
            plan,
            |start, mut shard| f(start, shard.as_mut_slice()),
        ))
    }

    /// Mutate disjoint portions of a matching, uniquely owned pinned slice
    /// directly on the statically known [`ParallelExecutor`](melinoe::sync::ParallelExecutor)
    /// `E`, bypassing global executor lookup.
    #[cfg(feature = "std")]
    #[inline]
    pub fn partition_for_each_mut_on<E, T, F>(
        &mut self,
        slice: &mut NumaPinnedSlice<'brand, T>,
        plan: impl melinoe::sync::PartitionPolicy,
        f: F,
    ) -> Option<()>
    where
        E: melinoe::sync::ParallelExecutor,
        T: Send,
        F: Fn(usize, &mut [T]) + Sync,
    {
        if self.node_id != slice.node_id() {
            return None;
        }
        melinoe::sync::partition_for_each_on::<E, _, _>(
            slice.cells_mut(),
            plan,
            |start, mut shard| {
                f(start, shard.as_mut_slice());
            },
        );
        Some(())
    }

    /// Map disjoint portions of a matching, uniquely owned pinned slice
    /// directly on the statically known [`ParallelExecutor`](melinoe::sync::ParallelExecutor)
    /// `E`, returning per-shard results in partition order.
    #[cfg(feature = "std")]
    #[inline]
    pub fn partition_map_mut_on<E, T, R, F>(
        &mut self,
        slice: &mut NumaPinnedSlice<'brand, T>,
        plan: impl melinoe::sync::PartitionPolicy,
        f: F,
    ) -> Option<std::vec::Vec<R>>
    where
        E: melinoe::sync::ParallelExecutor,
        T: Send,
        R: Send,
        F: Fn(usize, &mut [T]) -> R + Sync,
    {
        if self.node_id != slice.node_id() {
            return None;
        }
        Some(melinoe::sync::partition_map_on::<E, _, _, _>(
            slice.cells_mut(),
            plan,
            |start, mut shard| f(start, shard.as_mut_slice()),
        ))
    }
}

/// A node-specific placement capability, verified at compile time.
pub struct ConstNumaNodePlacement<'brand, const NODE_ID: u32> {
    pub(super) token: SyncRegionToken<'brand>,
}

impl<'brand, const NODE_ID: u32> ConstNumaNodePlacement<'brand, NODE_ID> {
    /// Returns the assigned NUMA node ID.
    #[must_use]
    pub const fn node_id(&self) -> u32 {
        NODE_ID
    }

    /// Reads state from a cell pinned statically to the same NUMA node.
    #[inline]
    pub fn read<'a, C, T>(&'a self, cell: &'a C) -> MelinoeRef<'a, 'brand, T>
    where
        C: ConstPinnedCell<'brand, NODE_ID, T> + ?Sized,
    {
        cell.cell().borrow(&self.token)
    }

    /// Writes state to a cell pinned statically to the same NUMA node.
    #[inline]
    pub fn write<'a, C, T>(&'a mut self, cell: &'a C) -> MelinoeMut<'a, 'brand, T>
    where
        C: ConstPinnedCell<'brand, NODE_ID, T> + ?Sized,
    {
        cell.cell().borrow_mut(&mut self.token)
    }

    /// Reads a slice pinned statically to the same NUMA node.
    #[inline]
    pub fn read_slice<'a, S, T>(&'a self, slice: &'a S) -> &'a [T]
    where
        S: ConstPinnedSlice<'brand, NODE_ID, T> + ?Sized,
    {
        slice.cells().borrow_slice(&self.token)
    }

    /// Writes to a slice pinned statically to the same NUMA node.
    #[inline]
    pub fn write_slice<'a, S, T>(&'a mut self, slice: &'a S) -> &'a mut [T]
    where
        S: ConstPinnedSlice<'brand, NODE_ID, T> + ?Sized,
    {
        slice.cells().borrow_slice_mut(&mut self.token)
    }

    /// Mutate disjoint portions of a statically matching, uniquely owned
    /// pinned slice through Melinoe's parallel partition driver.
    ///
    /// The mutable slice borrow establishes unique ownership; the const-generic
    /// permit supplies the compile-time NUMA placement identity.
    ///
    /// As with [`NumaNodePlacement::partition_for_each_mut_with`], execution is
    /// delegated: with a process-wide executor registered the shards run on
    /// that pool, and without one Melinoe falls back to per-call OS-thread
    /// creation (~30 µs per shard, no affinity), which is usually slower than
    /// serial work for small regions. Initialize the scheduler before
    /// partitioning rather than relying on registration having happened.
    #[cfg(feature = "std")]
    #[inline]
    pub fn partition_for_each_mut_with<T, F>(
        &mut self,
        slice: &mut ConstNumaPinnedSlice<'brand, NODE_ID, T>,
        plan: impl melinoe::sync::PartitionPolicy,
        f: F,
    ) where
        T: Send,
        F: Fn(usize, &mut [T]) + Sync,
    {
        melinoe::sync::partition_for_each_with(slice.cells_mut(), plan, |start, mut shard| {
            f(start, shard.as_mut_slice());
        });
    }

    /// Map disjoint portions of a statically matching, uniquely owned pinned
    /// slice through Melinoe's parallel partition driver, returning per-shard
    /// results in partition order.
    #[cfg(feature = "std")]
    #[inline]
    pub fn partition_map_mut_with<T, R, F>(
        &mut self,
        slice: &mut ConstNumaPinnedSlice<'brand, NODE_ID, T>,
        plan: impl melinoe::sync::PartitionPolicy,
        f: F,
    ) -> std::vec::Vec<R>
    where
        T: Send,
        R: Send,
        F: Fn(usize, &mut [T]) -> R + Sync,
    {
        melinoe::sync::partition_map_with(slice.cells_mut(), plan, |start, mut shard| {
            f(start, shard.as_mut_slice())
        })
    }

    /// Mutate disjoint portions of a statically matching, uniquely owned pinned
    /// slice directly on the statically known
    /// [`ParallelExecutor`](melinoe::sync::ParallelExecutor) `E`.
    #[cfg(feature = "std")]
    #[inline]
    pub fn partition_for_each_mut_on<E, T, F>(
        &mut self,
        slice: &mut ConstNumaPinnedSlice<'brand, NODE_ID, T>,
        plan: impl melinoe::sync::PartitionPolicy,
        f: F,
    ) where
        E: melinoe::sync::ParallelExecutor,
        T: Send,
        F: Fn(usize, &mut [T]) + Sync,
    {
        melinoe::sync::partition_for_each_on::<E, _, _>(
            slice.cells_mut(),
            plan,
            |start, mut shard| {
                f(start, shard.as_mut_slice());
            },
        );
    }

    /// Map disjoint portions of a statically matching, uniquely owned pinned
    /// slice directly on the statically known
    /// [`ParallelExecutor`](melinoe::sync::ParallelExecutor) `E`, returning
    /// per-shard results in partition order.
    #[cfg(feature = "std")]
    #[inline]
    pub fn partition_map_mut_on<E, T, R, F>(
        &mut self,
        slice: &mut ConstNumaPinnedSlice<'brand, NODE_ID, T>,
        plan: impl melinoe::sync::PartitionPolicy,
        f: F,
    ) -> std::vec::Vec<R>
    where
        E: melinoe::sync::ParallelExecutor,
        T: Send,
        R: Send,
        F: Fn(usize, &mut [T]) -> R + Sync,
    {
        melinoe::sync::partition_map_on::<E, _, _, _>(
            slice.cells_mut(),
            plan,
            |start, mut shard| f(start, shard.as_mut_slice()),
        )
    }
}
