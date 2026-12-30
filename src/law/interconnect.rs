//! Peer-to-peer interconnect classification and relative transfer distances.

/// Physical interconnect path between two compute devices.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PeerInterconnect {
    /// Source and destination are the same physical device.
    SameDevice,
    /// Devices share coherent unified memory (CPU, iGPU, on-die NPU, Apple Silicon).
    UnifiedCoherent,
    /// Direct peer-to-peer fabric (e.g. `NVLink`, xGMI, ICI).
    DirectPeer,
    /// Host-staged transfer across `PCIe` or an equivalent I/O bus.
    PcieHostStaged,
    /// Multi-node network fabric (e.g. RDMA, RoCE, InfiniBand).
    NetworkFabric,
}

/// Relative distance and cost descriptor for moving data between two devices.
///
/// Ordered by `(relative_cost, hops, kind)` so cheaper paths always compare
/// less than more expensive paths regardless of interconnect class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct InterconnectDistance {
    /// Coarse physical interconnect class.
    pub kind: PeerInterconnect,
    /// Logical hop count across the fabric (0 for same device / unified).
    pub hops: u8,
    /// Relative transfer cost rank (`0` is cheapest).
    pub relative_cost: u16,
}

impl Ord for InterconnectDistance {
    #[inline]
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        (self.relative_cost, self.hops, self.kind).cmp(&(
            other.relative_cost,
            other.hops,
            other.kind,
        ))
    }
}

impl PartialOrd for InterconnectDistance {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl InterconnectDistance {
    /// Distance between a device and itself.
    pub const SAME_DEVICE: Self = Self {
        kind: PeerInterconnect::SameDevice,
        hops: 0,
        relative_cost: 0,
    };

    /// Distance between two devices sharing coherent unified memory.
    pub const UNIFIED_COHERENT: Self = Self {
        kind: PeerInterconnect::UnifiedCoherent,
        hops: 0,
        relative_cost: 10,
    };

    /// Distance across a direct peer-to-peer link with `hops` fabric hops.
    #[must_use]
    pub const fn direct_peer(hops: u8) -> Self {
        Self {
            kind: PeerInterconnect::DirectPeer,
            hops,
            relative_cost: 20u16.saturating_add((hops as u16).saturating_mul(10)),
        }
    }

    /// Distance across a host-staged `PCIe` path, distinguishing same-NUMA and
    /// cross-NUMA transfers.
    #[must_use]
    pub const fn pcie_host_staged(same_numa: bool) -> Self {
        Self {
            kind: PeerInterconnect::PcieHostStaged,
            hops: if same_numa { 1 } else { 2 },
            relative_cost: if same_numa { 50 } else { 100 },
        }
    }

    /// Distance across a multi-node network fabric with `hops` switches/hops.
    #[must_use]
    pub const fn network_fabric(hops: u8) -> Self {
        Self {
            kind: PeerInterconnect::NetworkFabric,
            hops,
            relative_cost: 200u16.saturating_add((hops as u16).saturating_mul(50)),
        }
    }
}
