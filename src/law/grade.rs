//! Epistemic grades: how a reported value was obtained.
//!
//! Themis's absence discipline answers "did the platform say?" with
//! `Option`: `None` is typed absence, never a fabricated value. Presence
//! alone does not say *how* a value was obtained, and the crate's defect
//! history is a sequence of values wearing a stronger origin than they
//! had — a default distance matrix read as a measured latency, a
//! hardcoded width read as a processor count. [`Provenance`] names the
//! origin, and [`Graded`] carries it next to the value so a consumer can
//! refuse an origin too weak for its decision instead of discovering the
//! substitution downstream.
//!
//! Grades form a weakening order, strongest first: [`Measured`] is read
//! from the platform, [`Cached`] was measured by an earlier call and
//! retained, [`Derived`] is computed from other reported facts,
//! [`Observed`] is measured empirically at runtime, [`Bounded`] is a
//! one-sided bound, [`Asserted`] is supplied by the embedding
//! application, and [`Defaulted`] is this crate's own synthetic fallback
//! convention, which no platform report and no application assertion
//! stands behind. Combining two graded values weakens to the weaker
//! grade; no operation in this module raises a grade.
//!
//! [`Measured`]: Provenance::Measured
//! [`Cached`]: Provenance::Cached
//! [`Derived`]: Provenance::Derived
//! [`Observed`]: Provenance::Observed
//! [`Bounded`]: Provenance::Bounded
//! [`Asserted`]: Provenance::Asserted
//! [`Defaulted`]: Provenance::Defaulted

use core::cmp::Ordering;

/// Which side a [`Provenance::Bounded`] value bounds.
///
/// `Either` records that a bound applied to the inputs of a combination
/// but the combination did not preserve which side it constrains; a
/// consumer must not rely on the direction of an `Either` bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoundDirection {
    /// The value is an upper bound on the quantity.
    AtMost,
    /// The value is a lower bound on the quantity.
    AtLeast,
    /// A bound applied, but its direction did not survive composition.
    Either,
}

/// How a value was obtained: its epistemic grade.
///
/// Grades are ordered by strength through [`Self::weaken`] and
/// [`Self::meets`], not by `Ord`: two [`Bounded`] grades of different
/// directions have equal strength but are not interchangeable, so the
/// type offers a partial order only.
///
/// [`Bounded`]: Provenance::Bounded
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provenance {
    /// Read from the platform by the call (or the detection) that
    /// produced the value: a sysfs SLIT row, an affinity mask, a `getcpu`
    /// report.
    Measured,
    /// Read from the platform by an earlier call and retained in a
    /// cache. The value was [`Measured`] when taken; a `Cached` grade
    /// carries no freshness bound, because themis has no live
    /// [`TopologyEpoch`](super::TopologyEpoch) source to invalidate
    /// against — see the book's topology-epoch chapter.
    ///
    /// [`Measured`]: Provenance::Measured
    Cached,
    /// Computed from other reported facts by a stated rule: a count of a
    /// measured affinity set, a standard-library derivation from
    /// platform state.
    Derived,
    /// Measured empirically at runtime — observed behaviour such as a
    /// timing probe — rather than reported by the platform.
    Observed,
    /// Only a one-sided bound on the quantity is known.
    Bounded(BoundDirection),
    /// Supplied by the embedding application: a builder parameter, a
    /// configuration value, a test fixture. Themis cannot vouch for it;
    /// the application asserted it.
    Asserted,
    /// This crate's synthetic fallback convention — the `10`/`20`
    /// distance matrix, node zero, a width of one — produced when no
    /// platform report and no application assertion supplied a value.
    Defaulted,
}

impl Provenance {
    /// Strength rank, higher is stronger. The ranks are the weakening
    /// order; the gaps carry no meaning.
    const fn strength(self) -> u8 {
        match self {
            Self::Measured => 7,
            Self::Cached => 6,
            Self::Derived => 5,
            Self::Observed => 4,
            Self::Bounded(_) => 3,
            Self::Asserted => 2,
            Self::Defaulted => 1,
        }
    }

    /// The weaker of two grades: the grade a value computed from both
    /// inputs may honestly carry.
    ///
    /// Equal-strength grades combine to themselves, except two
    /// [`Bounded`] grades, whose directions merge: the same direction
    /// survives, differing directions degrade to
    /// [`BoundDirection::Either`], and `Either` absorbs. Weakening is
    /// commutative, associative and idempotent, and never produces a
    /// grade stronger than either input.
    ///
    /// [`Bounded`]: Provenance::Bounded
    #[must_use]
    pub const fn weaken(self, other: Self) -> Self {
        if self.strength() < other.strength() {
            return self;
        }
        if other.strength() < self.strength() {
            return other;
        }
        match (self, other) {
            (Self::Bounded(have), Self::Bounded(want)) => Self::Bounded(have.merge(want)),
            _ => self,
        }
    }

    /// Whether this grade is at least as strong as `minimum`.
    ///
    /// A [`Bounded`] grade meets a [`Bounded`] minimum only when its
    /// direction satisfies the requirement: an `AtMost` bound does not
    /// meet an `AtLeast` minimum, and an `Either` bound meets only an
    /// `Either` minimum. A stronger non-`Bounded` grade meets any
    /// `Bounded` minimum, because a known value is also a bound on
    /// itself.
    ///
    /// [`Bounded`]: Provenance::Bounded
    #[must_use]
    pub const fn meets(self, minimum: Self) -> bool {
        if self.strength() < minimum.strength() {
            return false;
        }
        match (self, minimum) {
            (Self::Bounded(have), Self::Bounded(want)) => matches!(
                (have, want),
                (_, BoundDirection::Either)
                    | (BoundDirection::AtMost, BoundDirection::AtMost)
                    | (BoundDirection::AtLeast, BoundDirection::AtLeast)
            ),
            _ => true,
        }
    }
}

impl BoundDirection {
    /// The direction a combination of two bounded inputs may claim.
    const fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::AtMost, Self::AtMost) => Self::AtMost,
            (Self::AtLeast, Self::AtLeast) => Self::AtLeast,
            _ => Self::Either,
        }
    }
}

impl PartialOrd for Provenance {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        // Strength only: `Bounded(AtMost)` and `Bounded(AtLeast)` compare
        // equal here while differing as grades, so no total `Ord` is
        // offered.
        Some(self.strength().cmp(&other.strength()))
    }
}

/// A value together with the [`Provenance`] it was obtained at.
///
/// `Graded` is the carrier for accessors whose ungraded form cannot
/// distinguish a platform report from a fallback: the value is the same
/// number the ungraded accessor returns, and the grade says how it was
/// obtained. Absence is unchanged — a graded accessor that can fail to
/// produce a value still returns `Option`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Graded<T> {
    value: T,
    grade: Provenance,
}

impl<T> Graded<T> {
    /// Wraps `value` at an explicit `grade`.
    #[must_use]
    pub const fn new(value: T, grade: Provenance) -> Self {
        Self { value, grade }
    }

    /// Wraps `value` as [`Provenance::Measured`].
    #[must_use]
    pub const fn measured(value: T) -> Self {
        Self::new(value, Provenance::Measured)
    }

    /// Wraps `value` as [`Provenance::Derived`].
    #[must_use]
    pub const fn derived(value: T) -> Self {
        Self::new(value, Provenance::Derived)
    }

    /// Wraps `value` as [`Provenance::Asserted`]: the caller supplies
    /// the value and stands behind it.
    #[must_use]
    pub const fn asserted(value: T) -> Self {
        Self::new(value, Provenance::Asserted)
    }

    /// Wraps `value` as [`Provenance::Defaulted`]: the crate's fallback
    /// convention produced it.
    #[must_use]
    pub const fn defaulted(value: T) -> Self {
        Self::new(value, Provenance::Defaulted)
    }

    /// Returns the wrapped value.
    #[must_use]
    pub const fn value(&self) -> &T {
        &self.value
    }

    /// Unwraps the value, discarding the grade.
    #[must_use]
    pub fn into_value(self) -> T {
        self.value
    }

    /// Returns how the value was obtained.
    #[must_use]
    pub const fn grade(&self) -> Provenance {
        self.grade
    }

    /// Re-represents the value, preserving the grade.
    ///
    /// `map` is for representation changes only — wrapping, unit
    /// conversion — where the mapped value *is* the reported quantity in
    /// another form. A computation that produces a new quantity from
    /// this one is a derivation: use [`Self::combine`] or cap the result
    /// at [`Provenance::Derived`] explicitly.
    #[must_use]
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Graded<U> {
        Graded::new(f(self.value), self.grade)
    }

    /// Combines two graded values into one, weakening the grade to the
    /// weaker of the two inputs. The result never carries a grade
    /// stronger than either input's.
    #[must_use]
    pub fn combine<U, V>(self, other: Graded<U>, f: impl FnOnce(T, U) -> V) -> Graded<V> {
        Graded::new(f(self.value, other.value), self.grade.weaken(other.grade))
    }

    /// Caps the grade at `ceiling`, weakening it if it is stronger.
    /// Grades are only ever lowered through this module; there is no
    /// operation that raises one.
    #[must_use]
    pub fn weaken_to(self, ceiling: Provenance) -> Self {
        Self {
            value: self.value,
            grade: self.grade.weaken(ceiling),
        }
    }

    /// Whether the grade is at least as strong as `minimum`.
    #[must_use]
    pub const fn meets(&self, minimum: Provenance) -> bool {
        self.grade.meets(minimum)
    }

    /// Returns the value when its grade meets `minimum`, and `None`
    /// when the value was obtained too weakly for the caller's
    /// decision. This is the consumer-side gate: the weak value is not
    /// silently promoted, it is refused.
    #[must_use]
    pub fn require(self, minimum: Provenance) -> Option<T> {
        self.meets(minimum).then_some(self.value)
    }

    /// Returns the graded value when its grade meets `minimum`, keeping
    /// the grade for further combination.
    #[must_use]
    pub fn require_graded(self, minimum: Provenance) -> Option<Self> {
        self.meets(minimum).then_some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{BoundDirection, Graded, Provenance};
    use proptest::prelude::*;

    const ALL_GRADES: [Provenance; 9] = [
        Provenance::Measured,
        Provenance::Cached,
        Provenance::Derived,
        Provenance::Observed,
        Provenance::Bounded(BoundDirection::AtMost),
        Provenance::Bounded(BoundDirection::AtLeast),
        Provenance::Bounded(BoundDirection::Either),
        Provenance::Asserted,
        Provenance::Defaulted,
    ];

    fn arb_grade() -> impl Strategy<Value = Provenance> {
        proptest::sample::select(&ALL_GRADES[..])
    }

    #[test]
    fn weakening_never_strengthens_and_keeps_the_weaker() {
        for &a in &ALL_GRADES {
            for &b in &ALL_GRADES {
                let weakened = a.weaken(b);
                assert!(weakened.meets(Provenance::Defaulted));
                assert_eq!(
                    weakened.strength(),
                    a.strength().min(b.strength()),
                    "weaken({a:?}, {b:?}) must keep the weaker strength"
                );
                assert!(a.meets(weakened) || a == weakened);
            }
        }
    }

    #[test]
    fn same_direction_bounds_compose_to_that_direction() {
        assert_eq!(
            Provenance::Bounded(BoundDirection::AtMost)
                .weaken(Provenance::Bounded(BoundDirection::AtMost)),
            Provenance::Bounded(BoundDirection::AtMost)
        );
        assert_eq!(
            Provenance::Bounded(BoundDirection::AtLeast)
                .weaken(Provenance::Bounded(BoundDirection::AtLeast)),
            Provenance::Bounded(BoundDirection::AtLeast)
        );
    }

    #[test]
    fn differing_direction_bounds_lose_the_direction() {
        let composed = Provenance::Bounded(BoundDirection::AtMost)
            .weaken(Provenance::Bounded(BoundDirection::AtLeast));
        assert_eq!(composed, Provenance::Bounded(BoundDirection::Either));
        // The direction is gone for good: no later combination restores it.
        assert_eq!(
            composed.weaken(Provenance::Bounded(BoundDirection::AtMost)),
            Provenance::Bounded(BoundDirection::Either)
        );
        // And an `Either` bound does not meet a directed minimum.
        assert!(!composed.meets(Provenance::Bounded(BoundDirection::AtMost)));
        assert!(composed.meets(Provenance::Bounded(BoundDirection::Either)));
    }

    #[test]
    fn meets_follows_the_strength_order() {
        assert!(Provenance::Measured.meets(Provenance::Defaulted));
        assert!(Provenance::Measured.meets(Provenance::Measured));
        assert!(!Provenance::Defaulted.meets(Provenance::Asserted));
        assert!(!Provenance::Asserted.meets(Provenance::Bounded(BoundDirection::Either)));
        // A known value is a bound on itself: a stronger non-bounded
        // grade meets a bounded minimum of any direction.
        assert!(Provenance::Derived.meets(Provenance::Bounded(BoundDirection::AtLeast)));
    }

    #[test]
    fn require_refuses_a_value_below_the_minimum() {
        assert_eq!(
            Graded::measured(4usize).require(Provenance::Derived),
            Some(4)
        );
        assert_eq!(Graded::defaulted(4usize).require(Provenance::Derived), None);
        assert_eq!(
            Graded::asserted(4usize)
                .require_graded(Provenance::Asserted)
                .map(Graded::into_value),
            Some(4)
        );
    }

    #[test]
    fn combine_weakens_to_the_weaker_input() {
        let combined = Graded::measured(2u32).combine(Graded::asserted(3u32), |a, b| a + b);
        assert_eq!(combined.value(), &5);
        assert_eq!(combined.grade(), Provenance::Asserted);
    }

    proptest! {
        #[test]
        fn weaken_is_commutative_associative_and_idempotent(
            a in arb_grade(), b in arb_grade(), c in arb_grade()
        ) {
            prop_assert_eq!(a.weaken(b), b.weaken(a));
            prop_assert_eq!(a.weaken(b).weaken(c), a.weaken(b.weaken(c)));
            prop_assert_eq!(a.weaken(a), a);
        }

        #[test]
        fn weaken_never_raises_strength(a in arb_grade(), b in arb_grade()) {
            let weakened = a.weaken(b);
            prop_assert!(weakened.strength() <= a.strength());
            prop_assert!(weakened.strength() <= b.strength());
            prop_assert_eq!(weakened.strength(), a.strength().min(b.strength()));
        }

        #[test]
        fn combine_never_raises_the_grade(a in arb_grade(), b in arb_grade()) {
            let combined = Graded::new(1u32, a).combine(Graded::new(2u32, b), |x, y| x + y);
            prop_assert_eq!(combined.grade(), a.weaken(b));
            prop_assert!(combined.grade().strength() <= a.strength().min(b.strength()));
        }

        #[test]
        fn weakening_is_monotone(a in arb_grade(), b in arb_grade(), c in arb_grade()) {
            // Weakening one input further never strengthens the result.
            let before = a.weaken(b).strength();
            let after = a.weaken(b.weaken(c)).strength();
            prop_assert!(after <= before);
        }
    }
}
