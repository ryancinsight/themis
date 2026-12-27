# Changelog

## Unreleased

### Added

- **`Provenance` and `Graded<T>`.** Values can now carry how they were
  obtained — `Measured`, `Cached`, `Derived`, `Observed`, `Bounded`,
  `Asserted` or `Defaulted` — with a weakening algebra (`weaken`,
  `combine`) that never raises a grade and a consumer gate
  (`require`). Applied where an ungraded accessor merged a platform
  report with a fallback: `CpuTopology::graded_distance` (with
  `CpuTopology::try_distance` for unknown-node absence),
  `effective_parallelism()` (the named width query: affinity at
  `Measured`, std's derivation at `Derived`, serial at `Defaulted`),
  and `graded_current_numa_node` / `graded_refresh_current_numa_node`
  (cache hits at `Cached`, the node-zero fallback at `Defaulted` and
  no longer cached into an upgrade). All additive; existing signatures
  and values are unchanged.
- **`EfficiencyTier`.** `CpuEfficiencyView::tier` and `processor_tier` name a
  class as performance (highest of several), efficiency (rank 0 of several),
  intermediate (between) or uniform (the only class of a homogeneous host);
  `Display` prints those words. A class above the highest represented one has
  no tier. Consumers no longer re-derive the ranking from `rank()` and
  `class_count()`.

### Changed

- Linux cache discovery reads a shared cache once instead of once per sharing
  processor. On a 128-thread layout (SMT pairs, one last-level cache per 16
  threads) `CpuTopology::detect` makes 1453 `openat` calls instead of
  2701. Only the first of several caches at one level and type of a processor
  is kept, as sysfs lists them: hosts whose processors disagree on a shared
  set, or list two untyped caches at one level, now report one record.

### Fixed

- **#167**: Windows `parse_cache_record` now treats `CACHE_RELATIONSHIP`
  `GroupCount == 0` (pre-Windows 11 / Server 2022 build 20348 layout) as a
  single `GroupMask` at offset 40, matching hwloc.
- **#166**: Linux `CpuTopology::detect` now sizes `logical_processors` and its
  per-processor-id tables from sysfs `possible` / `present` (and NUMA cpulist
  max id + 1), matching Windows and remaining correct under `taskset`/cgroup
  affinity and quota limits.

## 0.11.6 — Unreleased

### Added

- Expose the thread-affinity primitives with default features disabled. The
  native backends and restoration tokens remain allocation-free.

## 0.11.5 — 2026-11-05

### Fixed

- Linux efficiency classes reject malformed CPU-type reports instead of
  publishing the classes inferred from their valid tokens. Valid empty types,
  complete partitions, homogeneous reports and the ARM capacity fallback retain
  their behavior. Pure efficiency parsers now run in macOS unit tests as well
  as Linux and Windows tests; production backend availability is unchanged.

## 0.11.4 — Unreleased

### Fixed

- Reject malformed Linux cache-sharing reports as typed absence instead of
  publishing a cache over only the valid CPU-list prefix. Decimal ranges must
  be ordered, disjoint and within the existing processor bound. Other valid
  cache records survive; tolerant NUMA, SMT and efficiency parsing is preserved.

### Verification

- Exercise the production Linux filesystem reader with isolated sysfs-shaped
  fixtures on every test host. Add malformed-prefix, sparse-list, independent
  record, allocation-boundary and exhaustive small-bitmap regressions.

## 0.11.3 — Unreleased

### Fixed

- Reject symmetric but non-transitive Linux SMT sibling reports as typed
  absence. Siblings must report equal sets; reordered entries, duplicates,
  valid core ordinals and public APIs retain their existing behavior.

### Verification

- Add overlapping-set regressions, a nonuniform partition with reordered and
  duplicate entries, and an exhaustive relation-law oracle that checks accepted
  core-table membership against the reported partition.

## 0.11.2 — Unreleased

### Fixed

- Restore the already-declared testing helpers on macOS and other targets:
  their definitions and inner export now honor the testing feature. The
  platform-only default production guards and helper behavior are unchanged.

### Changed

- Refresh the Melinoe 0.10.0 Git pin to current default; the provider diff only
  changes its hooks and lockfile. All external package versions stay unchanged.

### Verification

- Add macOS to the existing complete CI matrix. Preserve the pre-fix E0432
  reproduction, unchanged integration/property/compile-fail tests and API
  controls; retain the separate Cargo 1.81 dev-manifest limitation without
  changing the compiler floor or downgrading dependencies.

## 0.11.1 - 2026-10-02

### Changed

- Correct the `getcpu` comments: musl exports no `getcpu` wrapper in any
  release, so the Linux locality probe issues the syscall directly. No behavior
  change.

## 0.11.0 - 2026-09-30

### Added

- **Thread binding.** `bind_current_thread(processor)` confines the calling
  thread to one logical processor (Windows `SetThreadGroupAffinity`, Linux
  `sched_setaffinity`) for the thread's life, and `BindError` (`Unsupported`,
  `OutOfRange`, `Os { code }`) reports every refusal, so a scheduler can fail
  closed instead of publishing an unenforced assignment. `std` feature only
  (ADR 0006).
- **SMT siblings.** `CpuTopology::smt()` returns a presence-proven
  `CpuSmtView` over a per-processor `CoreId` table: which processors share a
  physical core, whether two are siblings, and one processor per core for
  pinned instruments and compute-bound pools. Windows reads it from the same
  `RelationProcessorCore` records the efficiency class already walks; Linux
  from `cpuN/topology/thread_siblings_list`. A host without SMT is a present
  table with one processor per core; a platform that reports nothing usable,
  or a table that does not cover every processor, is `None` (ADR 0005).

### Fixed

- **Linux locality probe no longer links the libc `getcpu` wrapper.**
  `current_processor` and `try_current_numa_node` issue the `SYS_getcpu` syscall
  through the `libc` crate. musl exports the wrapper only from 1.2.5, so a
  shared object linking it failed to load on musllinux_1_2 with `getcpu: symbol
  not found`; the syscall exists on every Linux kernel since 2.6.19 and under
  every libc. The return contract is unchanged.

- **Cache levels exclude instruction and trace caches.** Both providers read a
  cache's type and report only data-holding caches (Windows
  `PROCESSOR_CACHE_TYPE` Unified/Data; Linux sysfs `type` Data/Unified). A
  split-L1 core exposes its instruction and data caches with the *same*
  `CacheLevel::level`, and the type was the only field distinguishing them, so a
  consumer reducing levels by `level` silently resolved L1 to whichever entry it
  scanned last. On a hybrid Arrow Lake host this reported 48 KiB (P-core L1d),
  32 KiB (E-core L1d) and 64 KiB (L1i) all as level 1, and a downstream
  consumer's published L1 figure — meant for data blocking — resolved to the
  64 KiB instruction cache. Detection on that host now returns 37 levels instead
  of 61, with no instruction cache among them. Linux treats absent or unreadable
  `type` as data-holding, so a kernel that does not expose it keeps every level
  rather than losing all of them.

### Added

- **Group-aware Windows processor affinity masks.** `ProcessorAffinityGroups` reduces
  flattened logical processor ids to sorted `(group, native mask)` partitions,
  retains processors that cannot fit the target representation, and selects a
  deterministic largest group for one-group Windows APIs. Consumers no longer
  need to repeat Themis's `group * 64 + bit` convention or silently drop a
  checked-shift failure.

- **Presence-proven efficiency queries.** `CpuTopology::efficiency` returns a
  borrowed `CpuEfficiencyView` whose class count, hybrid status, highest class,
  processors, and affinity groups are total after platform absence is
  discharged once. Existing optional accessors delegate to the same view.

- **`CpuTopology::is_in_highest_class`.** Answers "is this processor in the top
  performance tier" without the absence trap. The natural spelling,
  `processor_efficiency_class(p) == highest_efficiency_class()`, compares two
  `Option`s: on a host that reported no classes both are `None`, so it answers
  `true` for every processor including out-of-range ones — fabricated platform
  data arriving through `PartialEq`. The predicate returns `None` for both
  absence cases instead.

- **Core efficiency class.** `CpuTopology` now models the performance/efficiency
  distinction on hybrid CPUs. `EfficiencyClass` is a dense ordinal — higher is
  more performant, three-tier parts are representable — reached through
  `efficiency_classes`, `processor_efficiency_class`, `efficiency_class_count`,
  `is_hybrid`, `highest_efficiency_class`, and
  `processors_in_efficiency_class`. Windows reads the `EfficiencyClass` byte of
  each `GetLogicalProcessorInformationEx(RelationProcessorCore)` record; Linux
  reads the Intel hybrid CPU-type `cpulist`s and then ARM `cpu_capacity`; every
  other target reports absence, as does any host whose data does not cover every
  logical processor. A host is never inferred to be hybrid from core counts,
  processor ids, or model strings. `efficiency_class_count` is the absence
  oracle: `None` is "not reported", `Some(1)` is a homogeneous host. This
  retires the machine-specific performance-core constants hand-rolled in apollo's
  pinned probes and mnemosyne's benchmark harness, both of which mislabelled the
  developer host. See
  [ADR 0004](docs/adr/0004-efficiency-class-is-an-ordinal.md).

### Fixed

- **Soundness.** `SyncRegionPlacement::split_static` duplicated the brand's
  single Melinoe write token and relied on the NUMA node tag to keep the copies
  apart, but the tag was attached to a cell by the caller. Labelling one cell
  with two node ids produced two live `&mut T` to the same location from
  entirely safe code (confirmed under Miri as a Stacked Borrows violation). A
  cell's tag now comes from a construction path that proves it. See
  [ADR 0002](docs/adr/0002-placement-tags-are-proof-carrying.md).

### Breaking

- The four `from_unique` constructors are no longer `const fn`: Rust 1.81
  rejects `&mut` parameters in `const fn`. Their runtime behavior is unchanged.
- Removed `NumaPinnedCellRef::new`, `NumaPinnedSliceRef::new`,
  `ConstNumaPinnedCellRef::new`, and `ConstNumaPinnedSliceRef::new`. These
  accepted a shared cell reference plus a caller-chosen node tag, which is the
  aliasing hole. Replace with `from_unique`, which takes `&mut` — the exclusive
  borrow is the placement proof — or with `as_pinned_ref` on the owning pinned
  type, which inherits the owner's tag.
- `NumaPinnedCell`, `NumaPinnedCellRef`, `NumaPinnedSlice`, `NumaPinnedSliceRef`,
  and their `Const` counterparts are type aliases of one generic pinned storage
  rather than distinct structs, so the paths keep resolving but the items are no
  longer structs.
- `PinnedCell`, `ConstPinnedCell`, `PinnedSlice`, and `ConstPinnedSlice` are now
  `unsafe` traits. They are the dispatch surface the placement `write` methods
  use, so implementors must guarantee their cell is unreachable under any other
  node tag. Existing implementors add `unsafe` to the `impl`.

### Changed

- Require Melinoe 0.10.0. The pinned-storage construction this release uses
  (`BrandedVec::from_fn`, `into_boxed_cells`) is absent from Melinoe 0.9.0.
- Declare Rust 1.81 as the library MSRV and verify it on Linux and Windows.
- `SyncRegionPlacement::project_static` is no longer `unsafe`. It consumes the
  region and returns a single capability, so it never duplicates the token and
  imposes no obligation on the caller.
- `split` and `split_with` assert pairwise-distinct NUMA node ids, discharging
  locally the precondition their `unsafe` token duplication depends on.
- Added a `ci.yml` workflow: fmt, clippy under `-D warnings` across both feature
  configurations, nextest, doctests, `cargo doc`, a nightly doctest pass that
  enforces `compile_fail` error codes (stable rustdoc ignores them), and Miri
  over `src/branded/`.
- Added a `[lints]` floor: `clippy::pedantic` plus `clippy::unwrap_used`.
- Add a GitHub Release workflow that validates crate identity and package
  contents before publishing through crates.io Trusted Publishing.

## 0.10.1 - 2026-08-02

### Changed

- Publish under the collision-free `themis-topology` package name while
  retaining `themis` as the Rust library crate name.
- Resolve the optional Melinoe dependency from its default source, removing the
  revision identity that duplicated the provider graph in Atlas consumers.

## 0.10.0 - 2026-07-14

### Changed

- Updated the optional Melinoe contract to 0.9.0 so placement-law consumers
  share the validated parallel-executor capability version. Themis does not use
  the changed registration API, so its public surface is unchanged.
- Replaced fabricated CPU cache defaults with provider-reported cache levels.
  Linux reads sysfs cache indices and Windows reads the native logical
  processor cache relationship; unavailable or malformed data is typed absence.
  `CpuTopology::cache_levels` now returns `Option`, and each reported level
  carries an optional provider line size.

### Breaking

- `CpuTopology::cache_levels()` returns `Option<&[CacheLevel]>`; consumers must
  handle unavailable cache topology instead of reading synthetic defaults.

### Migration

- Match on `cache_levels()` before deriving cache-aware tiling or locality
  policy. `CacheLevel::line_bytes` is optional because providers may omit line
  size even when they report cache capacity.

## 0.9.17 - 2026-06-17

### Changed

- Added value-semantic coverage for conservative CPU cache defaults, including
  L1/L2 private rows and L3 shared-processor membership.

## 0.9.16 - 2026-06-17

### Fixed

- Aligned Linux current-locality cfg gates with the `getcpu` probe so non-x86_64
  Linux targets do not also compile the unsupported-platform fallback branch.

## 0.9.15 - 2026-06-15

### Changed

- Centralized the const-generic nonzero bucket invariant behind one private
  helper used by `NumaBucketIndex` construction and wrapping arithmetic.

## 0.9.14 - 2026-06-15

### Fixed

- Removed redundant pre-normalization in `NumaNodeId::bucket_index` so zero
  bucket counts use the documented domain panic and valid bucket counts perform
  one modulo operation.

## 0.9.13 - 2026-06-15

### Changed

- Named the default NUMA local and remote distance constants so topology code
  and tests share one internal source of truth for fallback distance values.

## 0.9.12 - 2026-06-15

### Fixed

- Centralized default NUMA distance-row construction so detector fallbacks use
  one `10` local / `20` remote distance law instead of duplicating the rule.

## 0.9.11 - 2026-06-14

### Changed

- Replaced topology smoke-test assertions with value-semantic checks for
  queryable NUMA node indices, self-distance, adjacency length, and explicit
  memory-tier host-allocation contracts.

## 0.9.10 - 2026-06-14

### Changed

- Documented the topology benchmark command and its evidence tier in the
  README so benchmark output is not mistaken for a statistical baseline.

## 0.9.9 - 2026-06-13

### Added

- Added a dependency-free topology benchmark target that measures real
  single-node topology construction and processor-to-node iterator traversal
  under `cargo bench`.

## 0.9.8 - 2026-06-13

### Changed

- Pre-sized Windows NUMA processor mapping buffers from the logical processor
  count and per-node processor masks, avoiding growth reallocations while
  preserving detected topology values.

## 0.9.7 - 2026-06-13

### Changed

- Marked `CpuTopology::processor_node_pairs()` as must-use so ignored lazy
  mapping traversals produce compiler feedback without changing topology
  storage or iteration semantics.

## 0.9.6 - 2026-06-12

### Changed

- Split CPU platform topology detection into `cpu/detect/{linux,windows}.rs`,
  keeping OS-specific sysfs and Windows API logic in separate leaf modules
  behind the existing `CpuTopology::detect()` entry point.

## 0.9.5 - 2026-06-12

### Changed

- Built fixed-size single-node NUMA rows and default cache-level rows as boxed
  arrays, removing temporary vector construction for fixed topology tables
  while preserving the same public topology values.

## 0.9.4 - 2026-06-12

### Changed

- Built `CpuTopology::single_node` processor-to-node storage directly as a
  dense boxed slice, removing the temporary processor/node pair allocation
  while preserving the same single-node topology semantics.

## 0.9.3 - 2026-06-12

### Changed

- Split branded placement scopes into
  `branded/{thread_local,sync_region,tests}.rs`, keeping thread-confined and
  thread-portable Melinoe capabilities in separate leaf modules without
  changing the feature-gated public API.

## 0.9.2 - 2026-06-12

### Changed

- Split topology tests into `topology/tests/{cpu,gpu,tpu}.rs`, keeping each
  topology family’s value-semantic assertions with its bounded context.

## 0.9.1 - 2026-06-12

### Changed

- Split placement law value types into `law/{identity,epoch,memory,placement}.rs`
  so ID newtypes, topology epoch, memory tiers, and placement hints have
  separate module ownership without changing the public API.

## 0.9.0 - 2026-06-12

### Added

- `TpuTopology` and `TpuDeviceProperties` provider-fed vocabulary for TPU core
  count and HBM capacity per core, plus saturating total-HBM capacity
  derivation.
- Default `parallel` and `mnemosyne-memory` feature markers for the placement
  law crate, keeping Atlas provider feature policy uniform without adding a
  runtime dependency or changing topology semantics.
- Committed `.config/nextest.toml` with the 30s slow-test and 60s termination
  gate used by the local verification policy.

### Changed

- Consolidated current CPU and NUMA OS probing through one internal locality
  query implementation, removing duplicate platform syscall/API code without
  changing the public query contract.
- Split current-locality queries into `query/{cache,platform,tests}.rs` so TLS
  caching, OS probing, and verification have separate module ownership without
  changing the public query API.
- Split CPU topology into `topology/cpu/{mod,detect,tables,cache}.rs`, keeping
  snapshot accessors, OS detection, dense lookup construction, and conservative
  cache defaults in separate leaf modules without changing the public topology
  API.
- Split topology structural types into `topology/types/{cpu,gpu,tpu}.rs`, so
  CPU, GPU, and TPU provider vocabulary have separate module ownership.
- Documented `CacheLevel` consumers: leto uses cache sizes for tiling hints,
  and moirai uses shared-processor rows for chunk-locality hints.

## 0.8.0 - 2026-06-12

### Changed

- Thread-local NUMA cache now uses the melinoe `thread_cached!` SSOT
  (0.7.0), deleting the crate-local nightly/stable TLS pair. melinoe is now
  an unconditional dependency (it is no_std, default-features off); the
  `melinoe` cargo feature continues to gate only the branded placement
  extras.

## 0.7.0 - 2026-06-12

### Added

- `try_current_numa_node() -> Option<NumaNodeId>`: uncached NUMA-node query
  preserving the stack-wide "unreported = None, never fabricated" contract for
  consumers that must distinguish node 0 from unknown (driver: hermes NUMA
  detection consolidation onto themis). `current_numa_node` keeps its cached
  node-0 fallback for placement decisions.

## 0.6.0 - 2026-06-11

### Added

- atlas ADR 0002 tier/topology vocabulary: `MemoryTier::{Gddr, HostPinned,
  Registers, SharedMem}`. `Registers`/`SharedMem` are budgeted, non-host-
  allocatable device tiers (GPU compilers assign registers; kernels declare
  shared memory) encoded by the new `MemoryTier::is_host_allocatable`.
- `GpuTopology` snapshot + `GpuDeviceProperties` provider struct: SM/CU count,
  warp width, max threads per unit, registers per unit, shared memory per
  unit, L2 size, global-memory tier and capacity, with a
  `max_resident_warps` occupancy helper. Provider-fed (hephaestus reports wgpu
  adapter limits / CUDA device attributes); themis stays stateless law.
  Unreported fields are zero, never fabricated.

## 0.5.0 - 2026-06-09

### Added

- Added `NumaBucketIndex<const BUCKETS: usize>` and `NumaNodeId::bucket_index` as the canonical fixed-table NUMA placement normalization API.

## 0.4.0 - 2026-06-09

### Changed

- Precomputed adjacent NUMA node order in `CpuTopology` so locality consumers can read steal order without per-call allocation or sorting.

### Breaking

- `CpuTopology::adjacent_nodes` now returns `&[NumaNodeId]` instead of allocating `Vec<NumaNodeId>`.

### Migration

- Iterate the returned slice directly or call `.to_vec()` at the outer boundary when owned storage is required.

## 0.3.0 - 2026-06-09

### Changed

- Moved `CpuTopology` storage behind accessor methods and boxed slice tables to reduce snapshot heap metadata and decouple consumers from dense-index representation.
- Converted `NumaNode` processor and distance rows plus cache shared-processor rows to boxed slices.

### Breaking

- `CpuTopology` fields are no longer public. Use `epoch()`, `numa_nodes()`, `cache_levels()`, `logical_processors()`, `processor_to_numa_node()`, `processor_node_pairs()`, `node_index()`, `distance()`, and `adjacent_nodes()`.
- `NumaNode::processors`, `NumaNode::distances`, and `CacheLevel::shared_processors` are `Box<[u32]>` instead of `Vec<u32>`.

### Migration

- Replace direct `CpuTopology` field access with accessor methods.

## 0.2.0 - 2026-06-09

### Changed

- Replaced `CpuTopology::processor_to_node` tree storage with a dense indexed table for O(1) processor lookup and lower per-entry allocation overhead on dense CPU IDs.
- Added `CpuTopology::node_to_index`, `CpuTopology::node_index`, and `CpuTopology::processor_node_pairs` as the canonical topology accessors for consumers.

### Breaking

- `CpuTopology::processor_to_node` is now `Vec<Option<NumaNodeId>>` instead of `BTreeMap<u32, NumaNodeId>`.

### Migration

- Replace direct map iteration with `CpuTopology::processor_node_pairs()`.
