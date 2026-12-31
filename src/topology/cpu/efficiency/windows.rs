//! Windows core efficiency-class discovery.
//!
//! Reads `GetLogicalProcessorInformationEx(RelationProcessorCore)`, whose
//! `PROCESSOR_RELATIONSHIP` records carry the `EfficiencyClass` byte alongside
//! the `GROUP_AFFINITY` of each core. Walking and assembling those bytes is
//! [`super::records`] and [`super::classes_from_processor_records`]; this file
//! is only the call that produces them.

use super::records::RELATION_PROCESSOR_CORE;
use crate::topology::cpu::detect::windows::{query_logical_processor_info, AlignedQueryBuffer};

/// The raw `RelationProcessorCore` buffer, read once per caller.
///
/// Shared with the SMT axis, which walks the same records for their group
/// masks rather than their class byte.
pub(in crate::topology::cpu) fn core_records() -> Option<AlignedQueryBuffer> {
    query_logical_processor_info(RELATION_PROCESSOR_CORE)
}
