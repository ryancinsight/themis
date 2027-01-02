//! Platform CPU-locality probes.

use crate::law::NumaNodeId;
use crate::topology::MAX_NUMA_NODE_IDS;

/// Returns the current processor when the platform exposes it.
///
/// Independent of the NUMA-node lookup: a processor whose node the platform
/// cannot report, or reports beyond the crate's node bound, is still reported.
/// Available without the `std` feature.
#[must_use]
#[inline]
pub fn current_processor() -> Option<u32> {
    query_processor_os()
}

/// Queries the calling thread's NUMA node without caching, returning `None`
/// when the platform does not expose the information.
///
/// Unlike [`crate::current_numa_node`], which falls back to node 0 for callers
/// that need a placement decision regardless, this preserves the stack-wide
/// "unreported = `None`, never fabricated" contract for consumers that must
/// distinguish "node 0" from "unknown" (e.g. locality verification).
#[must_use]
#[inline]
pub fn try_current_numa_node() -> Option<NumaNodeId> {
    query_numa_node_os()
}

#[inline]
pub(super) fn query_numa_node_or_default() -> NumaNodeId {
    try_current_numa_node().unwrap_or(NumaNodeId::ZERO)
}

fn query_processor_os() -> Option<u32> {
    query_os(ProbeScope::ProcessorOnly).map(|raw| raw.processor)
}

fn query_numa_node_os() -> Option<NumaNodeId> {
    let node = query_os(ProbeScope::ProcessorAndNode)?.node?;
    usize::try_from(node)
        .is_ok_and(|node| node < MAX_NUMA_NODE_IDS)
        .then(|| NumaNodeId::new(node))
}

/// What one OS probe is asked to report.
#[derive(Clone, Copy)]
enum ProbeScope {
    /// The running processor only; the node lookup is not issued.
    ProcessorOnly,
    /// The running processor and the node the platform assigns to it.
    ProcessorAndNode,
}

/// The OS report before the node bound is applied; `node` is `None` unless
/// requested and reported.
struct RawLocality {
    processor: u32,
    node: Option<u32>,
}

/// Whether the crate reports `processor`: below the bound every topology
/// detection path enforces (`crate::topology::MAX_PROCESSOR_ID`).
#[cfg(all(any(target_os = "linux", windows), not(miri)))]
fn within_processor_bound(processor: u32) -> bool {
    usize::try_from(processor).is_ok_and(|processor| processor < crate::topology::MAX_PROCESSOR_ID)
}

// Miri does not emulate the raw `getcpu` syscall or
// `GetCurrentProcessorNumberEx` ("unsupported operation"); under Miri neither
// OS-specific arm below compiles, falling through to the "unsupported platform"
// `None` arm -- consistent with this module's contract (unreported locality is
// `None`, never fabricated), and Miri is not a real platform to report
// locality for.
#[cfg(all(target_os = "linux", not(miri)))]
#[inline(never)]
fn query_os(scope: ProbeScope) -> Option<RawLocality> {
    #[cfg(any(target_env = "gnu", target_env = "musl"))]
    if matches!(scope, ProbeScope::ProcessorOnly) {
        // `sched_getcpu` is exported by both glibc and musl and executes in
        // userspace via the Linux vDSO / `rseq` instead of trapping into the
        // kernel via `SYS_getcpu`.
        //
        // SAFETY: `sched_getcpu` takes no pointers and returns a non-negative
        // CPU id or `-1` on error.
        let cpu = unsafe { libc::sched_getcpu() };
        if cpu < 0 {
            return None;
        }
        let cpu = u32::try_from(cpu).ok()?;
        return within_processor_bound(cpu).then_some(RawLocality {
            processor: cpu,
            node: None,
        });
    }

    let mut cpu: core::ffi::c_uint = 0;
    let mut node: core::ffi::c_uint = 0;
    let node_out = match scope {
        ProbeScope::ProcessorOnly => core::ptr::null_mut(),
        ProbeScope::ProcessorAndNode => core::ptr::addr_of_mut!(node),
    };

    #[cfg(all(target_env = "gnu", not(target_feature = "crt-static")))]
    let status = {
        use core::sync::atomic::{AtomicPtr, Ordering};
        type GetcpuFn = unsafe extern "C" fn(
            *mut core::ffi::c_uint,
            *mut core::ffi::c_uint,
        ) -> core::ffi::c_int;
        static UNAVAILABLE: u8 = 0;
        static GETCPU_FN: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(core::ptr::null_mut());

        let unavailable = core::ptr::addr_of!(UNAVAILABLE)
            .cast::<core::ffi::c_void>()
            .cast_mut();
        let mut sym = GETCPU_FN.load(Ordering::Acquire);
        if sym.is_null() {
            // SAFETY: `RTLD_DEFAULT` and a NUL-terminated static symbol name
            // are valid arguments to `dlsym`; failure returns null.
            let resolved = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"getcpu".as_ptr()) };
            sym = if resolved.is_null() {
                unavailable
            } else {
                resolved
            };
            GETCPU_FN.store(sym, Ordering::Release);
        }
        if core::ptr::eq(sym, unavailable) {
            // SAFETY: `SYS_getcpu` takes `(unsigned *cpu, unsigned *node,
            // struct getcpu_cache *unused)`. `cpu` and `node_out` are valid,
            // aligned locals (or null); the third argument is ignored since
            // Linux 2.6.24.
            unsafe {
                libc::syscall(
                    libc::SYS_getcpu,
                    core::ptr::addr_of_mut!(cpu),
                    node_out,
                    core::ptr::null_mut::<core::ffi::c_void>(),
                )
            }
        } else {
            // SAFETY: `sym` was returned by `dlsym(RTLD_DEFAULT, "getcpu")`
            // and published with `Release` / loaded with `Acquire`, preserving
            // its provenance. The resolved symbol matches glibc's 2-argument
            // wrapper `int getcpu(unsigned int *cpu, unsigned int *node)`
            // (added in glibc 2.29; distinct from the 3-argument `SYS_getcpu`
            // kernel syscall) and routes through vDSO. `cpu` and `node_out`
            // are valid, aligned `c_uint` locals (or null for `node_out`).
            let getcpu: GetcpuFn =
                unsafe { core::mem::transmute::<*mut core::ffi::c_void, GetcpuFn>(sym) };
            unsafe { core::ffi::c_long::from(getcpu(core::ptr::addr_of_mut!(cpu), node_out)) }
        }
    };

    #[cfg(not(all(target_env = "gnu", not(target_feature = "crt-static"))))]
    // The kernel entry point, not a libc `getcpu` wrapper: musl exports
    // none (its `sched_getcpu` reads the vDSO or issues this syscall
    // internally and reports no node), so a library declaring `getcpu`
    // fails to load on every musllinux image ("symbol not found" at
    // import). The syscall exists on every Linux kernel since 2.6.19 and
    // under every libc.
    //
    // SAFETY: `SYS_getcpu` takes `(unsigned *cpu, unsigned *node,
    // struct getcpu_cache *unused)`. `cpu` is a valid, writable, aligned
    // `u32` local; `node_out` is either the same kind of local or null, which
    // the kernel accepts for an unwanted node; the kernel writes one `u32`
    // through each non-null pointer and retains none, and the third argument
    // has been ignored by the kernel since 2.6.24 and is null.
    let status = unsafe {
        libc::syscall(
            libc::SYS_getcpu,
            core::ptr::addr_of_mut!(cpu),
            node_out,
            core::ptr::null_mut::<core::ffi::c_void>(),
        )
    };
    (status == 0 && within_processor_bound(cpu)).then_some(RawLocality {
        processor: cpu,
        node: matches!(scope, ProbeScope::ProcessorAndNode).then_some(node),
    })
}

#[cfg(all(windows, not(miri)))]
#[inline(never)]
fn query_os(scope: ProbeScope) -> Option<RawLocality> {
    #[repr(C)]
    struct ProcessorNumber {
        group: u16,
        number: u8,
        reserved: u8,
    }
    // SAFETY: the declarations match the Win32 signatures for these entry
    // points (`GetCurrentProcessorNumberEx`, `GetNumaProcessorNodeEx`,
    // `processthreadsapi.h` / `systemtopologyapi.h`): out-pointer to
    // `PROCESSOR_NUMBER`, `PROCESSOR_NUMBER` in-pointer with a `USHORT`
    // out-pointer, `BOOL` result. `ProcessorNumber` above is `#[repr(C)]`
    // with the same field order and widths.
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessorNumberEx(proc_number: *mut ProcessorNumber);
        fn GetNumaProcessorNodeEx(processor: *const ProcessorNumber, node_number: *mut u16) -> i32;
    }
    let mut proc_num = ProcessorNumber {
        group: 0,
        number: 0,
        reserved: 0,
    };
    // SAFETY: the call writes one `PROCESSOR_NUMBER` through a valid, exclusive
    // out-pointer and retains it never; it has no failure return.
    unsafe { GetCurrentProcessorNumberEx(core::ptr::addr_of_mut!(proc_num)) };
    let processor = u32::from(proc_num.group) * 64 + u32::from(proc_num.number);
    if !within_processor_bound(processor) {
        return None;
    }
    let node = match scope {
        ProbeScope::ProcessorOnly => None,
        ProbeScope::ProcessorAndNode => {
            let mut node = 0u16;
            // SAFETY: reads the `PROCESSOR_NUMBER` local above and writes one
            // node through a valid, exclusive out-pointer; neither pointer is
            // retained.
            let reported = unsafe {
                GetNumaProcessorNodeEx(core::ptr::addr_of!(proc_num), core::ptr::addr_of_mut!(node))
            };
            (reported != 0).then_some(u32::from(node))
        }
    };
    Some(RawLocality { processor, node })
}

#[cfg(not(any(all(target_os = "linux", not(miri)), all(windows, not(miri)))))]
fn query_os(_scope: ProbeScope) -> Option<RawLocality> {
    None
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::try_current_numa_node;
    use std::sync::{Arc, Barrier};

    #[test]
    fn concurrent_node_probes_succeed_consistently() {
        const THREADS: usize = 8;
        let barrier = Arc::new(Barrier::new(THREADS));
        let mut handles = Vec::with_capacity(THREADS);
        for _ in 0..THREADS {
            let barrier = Arc::clone(&barrier);
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                for _ in 0..64 {
                    let node = try_current_numa_node();
                    if let Some(node) = node {
                        assert!(
                            usize::try_from(node.get()).expect("node id fits usize")
                                < crate::topology::MAX_NUMA_NODE_IDS
                        );
                    }
                }
            }));
        }
        for handle in handles {
            handle.join().expect("probe thread finished cleanly");
        }
    }
}
