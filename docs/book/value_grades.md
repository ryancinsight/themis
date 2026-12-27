# 9. Value Grades

The absence discipline answers one question — *did the platform say?* —
with `Option`. It does not answer the next one: when a value is present,
*how was it obtained?* A distance read from a SLIT table and the
synthetic `10`/`20` matrix that replaces an unreadable one are both
`u32`s; a processor count read from an affinity mask and a hardcoded
fallback are both `usize`s. Themis's defect history is values of the
second kind wearing the first kind's clothes, so the origin is now part
of the type: `Provenance` names it, and `Graded<T>` carries it next to
the value. Both live in `src/law/grade.rs`.

## The grades

```rust,ignore
pub enum Provenance {
    Measured,            // read from the platform
    Cached,              // measured earlier, retained; no freshness bound
    Derived,             // computed from other reported facts
    Observed,            // measured empirically at runtime
    Bounded(BoundDirection), // a one-sided bound: AtMost, AtLeast, Either
    Asserted,            // supplied by the embedding application
    Defaulted,           // themis's own synthetic fallback convention
}
```

The order above is the strength order. `Defaulted` is the weakest
grade: no platform report and no application assertion stands behind
the value — it is the crate's convention for producing *some* answer
(the `10`/`20` matrix, node zero, a width of one), labelled so it can
no longer pass for a report.

## Weakening

Grades only ever weaken. `Provenance::weaken` returns the weaker of two
grades, and `Graded::combine` applies it to a value computed from two
graded inputs, so a derived result can never inherit a stronger origin
than its weakest input. Two `Bounded` grades of the same direction
compose to that direction; differing directions degrade to
`BoundDirection::Either`, a bound whose side composition did not
preserve. There is no operation that raises a grade.

A consumer gates on the grade instead of trusting the value:

```rust
# extern crate themis;
# use themis::{CpuTopology, NumaNodeId, Provenance};
let topology = CpuTopology::single_node(4);
let graded = topology.graded_distance(NumaNodeId::ZERO, NumaNodeId::ZERO);
assert_eq!(*graded.value(), 10);
assert_eq!(graded.grade(), Provenance::Defaulted);
// A placement decision that needs a measured latency refuses the
// synthetic matrix instead of weighting by it.
assert_eq!(graded.require(Provenance::Measured), None);
```

## The graded surfaces

Grades are introduced where an ungraded accessor merges cases a
consumer must separate; the ungraded accessors are unchanged, and a
graded value is always the number the ungraded accessor returns.

- **Distance.** `CpuTopology::graded_distance` grades each value by its
  row's origin, recorded at detection: a SLIT row is `Measured`, the
  synthetic matrix is `Defaulted`, a fixture row is `Asserted`, and an
  entry the default rule filled in — or a node outside the snapshot —
  is `Defaulted` whatever the row's grade. `CpuTopology::try_distance`
  is the companion for absence: `None` for a node outside the snapshot,
  where `distance` answers with the synthetic matrix.
- **Effective parallelism.** `effective_parallelism()` is the named
  query for the width a process may run: the calling thread's affinity
  length at `Measured`, the standard library's derivation at `Derived`,
  a serial width of one at `Defaulted`. It replaces the pattern of
  reading a snapshot's `logical_processors` as a width, which overstates
  the width under a restricted affinity. A width the application itself
  supplies is wrapped with `Graded::asserted`.
- **Current NUMA node.** `graded_current_numa_node()` separates a fresh
  probe (`Measured`) from a thread-local cache hit (`Cached`) and from
  the node-zero fallback (`Defaulted`, which is not cached, so it can
  never be served later as `Cached`). `graded_refresh_current_numa_node()`
  always probes and never returns `Cached`.

`Cached` deserves its caveat in the open: it asserts the value *was*
measured, and nothing about when. The [epoch](topology_epoch.md) that
would invalidate it is maintained outside themis, and no live epoch
source exists yet, so a `Cached` grade carries no freshness bound. A
consumer for whom staleness matters must refresh and take the
`Measured` value, or refuse grades below `Measured` — the grade makes
that a decision the consumer states, rather than an assumption the
cache makes silently.

## Consumer migration

The width derivations in moirai, coeus and consus — each a private copy
of "topology count, else `available_parallelism`, cached for the
process" — collapse to `effective_parallelism()`, keeping the result's
grade instead of erasing it at the cache. A no-`std` width that is
today a hardcoded constant becomes an `Asserted` builder parameter, or
`Defaulted` one where the application has nothing to assert.
Distance-weighted placement in mnemosyne gates on
`graded_distance(..).require(Provenance::Measured)` and falls back to
its own policy — visibly, in the consumer — when the platform reported
no distances.
