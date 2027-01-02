//! Uncached observations of the NUMA nodes backing a virtual address range.

use crate::law::NumaNodeId;

/// Result of a read-only native page residency observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MemoryResidency {
    /// Every intersecting page was reported on the requested node.
    Local,
    /// At least one intersecting page was reported on a different node.
    Remote,
    /// Residency could not be established (including invalid ranges or absent pages).
    Unknown,
    /// No native backend is available, or its node representation is insufficient.
    Unsupported,
}

impl MemoryResidency {
    /// Whether every intersecting page was observed on the requested node.
    #[must_use]
    pub const fn is_verified_local(self) -> bool {
        matches!(self, Self::Local)
    }
}

/// Observe physical residency for a byte range in the calling process.
///
/// An empty range is local without an OS call. Null or overflowing nonempty
/// ranges and invalid node identities return [`MemoryResidency::Unknown`].
/// Unknown page statuses never establish locality. No pages are dereferenced,
/// faulted in deliberately, or migrated. This function is available without
/// `std`, allocates no heap memory, and does not cache its observations.
///
/// This is a best-effort observation, not an atomic snapshot, a lifetime
/// guarantee, or a promise that subsequent accesses will remain local.
#[must_use]
pub fn query_memory_residency(
    ptr: *const u8,
    size: usize,
    expected_node: NumaNodeId,
) -> MemoryResidency {
    if size == 0 {
        return MemoryResidency::Local;
    }
    let start = ptr as usize;
    if start == 0 || start.checked_add(size).is_none() || !expected_node.is_valid() {
        return MemoryResidency::Unknown;
    }
    query_os(start, size, expected_node)
}

#[cfg(any(test, all(not(miri), any(target_os = "linux", windows))))]
fn page_span(start: usize, size: usize, page_size: usize) -> Option<(usize, usize)> {
    if page_size == 0 || size == 0 || start == 0 {
        return None;
    }
    let end = start.checked_add(size)?;
    let first = start / page_size;
    let last = (end - 1) / page_size;
    Some((first * page_size, last - first + 1))
}

#[cfg(any(test, all(not(miri), any(target_os = "linux", windows))))]
fn classify_node(node: Option<u32>, expected: NumaNodeId) -> MemoryResidency {
    match node {
        Some(node) if node == expected.get() => MemoryResidency::Local,
        Some(_) => MemoryResidency::Remote,
        None => MemoryResidency::Unknown,
    }
}

#[cfg(any(test, all(not(miri), any(target_os = "linux", windows))))]
fn combine(left: MemoryResidency, right: MemoryResidency) -> MemoryResidency {
    use MemoryResidency::{Local, Remote, Unknown, Unsupported};
    match (left, right) {
        (Remote, _) | (_, Remote) => Remote,
        (Unknown, _) | (_, Unknown) => Unknown,
        (Unsupported, _) | (_, Unsupported) => Unsupported,
        (Local, Local) => Local,
    }
}

#[cfg(any(test, all(target_os = "linux", not(miri))))]
fn linux_status(status: i32, expected: NumaNodeId) -> MemoryResidency {
    classify_node(u32::try_from(status).ok(), expected)
}

#[cfg(any(test, all(windows, not(miri))))]
fn windows_status(flags: usize, expected: NumaNodeId) -> MemoryResidency {
    // Valid (bit 0), Node (bits 16..21), Bad (bit 31).
    let node = if flags & 1 != 0 && flags & (1 << 31) == 0 {
        u32::try_from((flags >> 16) & 0x3f).ok()
    } else {
        None
    };
    classify_node(node, expected)
}

#[cfg(all(target_os = "linux", not(miri)))]
fn query_os(start: usize, size: usize, expected: NumaNodeId) -> MemoryResidency {
    use core::ffi::c_void;

    const CHUNK: usize = 64;
    // SAFETY: sysconf reads a system property and requires no pointer arguments.
    let Ok(page_size) = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }) else {
        return MemoryResidency::Unknown;
    };
    let Some((first, count)) = page_span(start, size, page_size) else {
        return MemoryResidency::Unknown;
    };
    let mut pages = [core::ptr::null_mut::<c_void>(); CHUNK];
    let mut statuses = [i32::MIN; CHUNK];
    let mut result = MemoryResidency::Local;
    let mut checked = 0;
    while checked < count {
        let len = (count - checked).min(CHUNK);
        for (offset, address) in pages[..len].iter_mut().enumerate() {
            *address = (first + (checked + offset) * page_size) as *mut c_void;
        }
        statuses[..len].fill(i32::MIN);
        // SAFETY: the buffers cover len entries; pid 0 selects this process.
        // Null nodes and flags 0 request observation rather than migration.
        // The kernel interprets the addresses and retains neither buffer.
        let status = unsafe {
            libc::syscall(
                libc::SYS_move_pages,
                0_i32,
                len as libc::c_ulong,
                pages.as_ptr(),
                core::ptr::null::<libc::c_int>(),
                statuses.as_mut_ptr(),
                0_i32,
            )
        };
        if status != 0 {
            return MemoryResidency::Unknown;
        }
        for &status in &statuses[..len] {
            result = combine(result, linux_status(status, expected));
            if result == MemoryResidency::Remote {
                return result;
            }
        }
        checked += len;
    }
    result
}

#[cfg(all(windows, not(miri)))]
fn query_os(start: usize, size: usize, expected: NumaNodeId) -> MemoryResidency {
    use core::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WorkingSetEntry {
        address: *mut c_void,
        attributes: usize,
    }

    // The first member of SYSTEM_INFO is a four-byte union.
    #[repr(C)]
    struct SystemInfo {
        processor: u32,
        page_size: u32,
        minimum_address: *mut c_void,
        maximum_address: *mut c_void,
        active_processor_mask: usize,
        number_of_processors: u32,
        processor_type: u32,
        allocation_granularity: u32,
        processor_level: u16,
        processor_revision: u16,
    }

    extern "system" {
        fn GetSystemInfo(info: *mut SystemInfo);
        fn GetNumaHighestNodeNumber(highest: *mut u32) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn K32QueryWorkingSetEx(process: *mut c_void, entries: *mut c_void, bytes: u32) -> i32;
    }

    const CHUNK: usize = 64;
    let mut highest = 0;
    // SAFETY: the API writes one ULONG through the exclusive out-pointer.
    if unsafe { GetNumaHighestNodeNumber(&mut highest) } == 0 {
        return MemoryResidency::Unknown;
    }
    if highest > 63 {
        // PSAPI only represents six node bits. Never certify ambiguous IDs.
        return MemoryResidency::Unsupported;
    }

    let mut info = core::mem::MaybeUninit::<SystemInfo>::uninit();
    // SAFETY: the repr(C) structure matches SYSTEM_INFO; the API fills it.
    unsafe { GetSystemInfo(info.as_mut_ptr()) };
    // SAFETY: the preceding call initializes the structure.
    let page_size = unsafe { info.assume_init() }.page_size as usize;
    let Some((first, count)) = page_span(start, size, page_size) else {
        return MemoryResidency::Unknown;
    };
    let mut entries = [WorkingSetEntry {
        address: core::ptr::null_mut(),
        attributes: 0,
    }; CHUNK];
    let mut result = MemoryResidency::Local;
    let mut checked = 0;
    while checked < count {
        let len = (count - checked).min(CHUNK);
        for (offset, entry) in entries[..len].iter_mut().enumerate() {
            entry.address = (first + (checked + offset) * page_size) as *mut c_void;
            entry.attributes = 0;
        }
        let Ok(bytes) = u32::try_from(len * core::mem::size_of::<WorkingSetEntry>()) else {
            return MemoryResidency::Unknown;
        };
        // SAFETY: the process pseudo-handle is valid, and entries contains len
        // initialized ABI-compatible records. The OS writes their attributes.
        let status = unsafe {
            K32QueryWorkingSetEx(GetCurrentProcess(), entries.as_mut_ptr().cast(), bytes)
        };
        if status == 0 {
            return MemoryResidency::Unknown;
        }
        for entry in &entries[..len] {
            result = combine(result, windows_status(entry.attributes, expected));
            if result == MemoryResidency::Remote {
                return result;
            }
        }
        checked += len;
    }
    result
}

#[cfg(not(all(not(miri), any(target_os = "linux", windows))))]
fn query_os(_start: usize, _size: usize, _expected: NumaNodeId) -> MemoryResidency {
    MemoryResidency::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;
    use MemoryResidency::{Local, Remote, Unknown, Unsupported};

    #[test]
    fn query_respects_empty_and_invalid_ranges() {
        assert_eq!(
            query_memory_residency(core::ptr::null(), 0, NumaNodeId::ZERO),
            Local
        );
        assert_eq!(
            query_memory_residency(core::ptr::null(), 1, NumaNodeId::ZERO),
            Unknown
        );
        assert_eq!(
            query_memory_residency((usize::MAX - 7) as *const u8, 16, NumaNodeId::ZERO),
            Unknown
        );
        assert_eq!(
            query_memory_residency(1 as *const u8, 1, NumaNodeId::INVALID),
            Unknown
        );
    }

    #[test]
    fn page_spans_are_checked() {
        for page in [4096, 16384, 65536] {
            assert_eq!(page_span(page + 1, page - 1, page), Some((page, 1)));
            assert_eq!(page_span(page + 1, page, page), Some((page, 2)));
            assert_eq!(page_span(page, page * 65, page), Some((page, 65)));
            assert_eq!(page_span(usize::MAX - 7, 16, page), None);
        }
        assert_eq!(page_span(1, 1, 0), None);
    }

    #[test]
    fn native_statuses_do_not_fabricate_locality() {
        let node = NumaNodeId::ZERO;
        assert_eq!(linux_status(0, node), Local);
        assert_eq!(linux_status(1, node), Remote);
        for status in [-2, -14, i32::MIN] {
            assert_eq!(linux_status(status, node), Unknown);
        }
        assert_eq!(windows_status(1, node), Local);
        assert_eq!(windows_status(0, node), Unknown);
        assert_eq!(windows_status(1 << 16, node), Unknown);
        assert_eq!(windows_status((1 << 16) | 1, node), Remote);
        assert_eq!(windows_status((1 << 31) | 1, node), Unknown);
    }

    #[test]
    fn range_classification_is_order_independent() {
        for left in [Local, Remote, Unknown, Unsupported] {
            for right in [Local, Remote, Unknown, Unsupported] {
                assert_eq!(combine(left, right), combine(right, left));
                assert_eq!(
                    combine(left, right).is_verified_local(),
                    left == Local && right == Local
                );
            }
        }
        assert_eq!(combine(Unknown, Remote), Remote);
    }

    // These tests require permission to query real native residency. Keep them
    // separate from the deterministic decoder tests so restricted hosts cannot
    // be mistaken for a qualified backend.
    #[cfg(all(target_os = "linux", not(miri)))]
    #[test]
    #[ignore = "requires a host permitting move_pages residency queries"]
    fn native_linux_first_touch() {
        use core::ffi::c_void;

        struct Mapping {
            address: *mut c_void,
            size: usize,
        }
        impl Drop for Mapping {
            fn drop(&mut self) {
                // SAFETY: this guard owns the mapped address and length.
                unsafe { libc::munmap(self.address, self.size) };
            }
        }

        // SAFETY: sysconf has no pointer arguments or caller preconditions.
        let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) })
            .expect("native page size");
        assert!(page > 0);
        let size = page * 2;
        // SAFETY: anonymous private mapping, with no file or fixed address.
        let address = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(address, libc::MAP_FAILED);
        let mapping = Mapping { address, size };
        let bytes = mapping.address.cast::<u8>();
        let node = crate::try_current_numa_node().expect("native thread node");
        assert_eq!(query_memory_residency(bytes, size, node), Unknown);
        // SAFETY: the mapping is live and writable for two pages.
        unsafe { bytes.write_volatile(1) };
        let first = query_memory_residency(bytes, page, node);
        assert!(
            matches!(first, Local | Remote),
            "native query was unavailable"
        );
        assert_ne!(query_memory_residency(bytes, size, node), Local);
        // SAFETY: this address is the first byte of the second mapped page.
        unsafe { bytes.add(page).write_volatile(1) };
        assert!(matches!(
            query_memory_residency(bytes, size, node),
            Local | Remote
        ));
    }

    #[cfg(all(windows, not(miri)))]
    #[test]
    #[ignore = "requires a native Windows working-set query"]
    fn native_windows_commit_and_touch() {
        use core::ffi::c_void;

        extern "system" {
            fn VirtualAlloc(
                address: *mut c_void,
                size: usize,
                allocation_type: u32,
                protect: u32,
            ) -> *mut c_void;
            fn VirtualFree(address: *mut c_void, size: usize, free_type: u32) -> i32;
        }

        struct Reservation(*mut c_void);
        impl Drop for Reservation {
            fn drop(&mut self) {
                // SAFETY: the guard owns the original reservation.
                unsafe { VirtualFree(self.0, 0, 0x8000) };
            }
        }

        // MEM_RESERVE and PAGE_READWRITE; no committed storage yet.
        // SAFETY: null address asks the OS to select a reservation.
        let address = unsafe { VirtualAlloc(core::ptr::null_mut(), 1, 0x2000, 0x04) };
        assert!(!address.is_null());
        let reservation = Reservation(address);
        let bytes = reservation.0.cast::<u8>();
        let node = crate::try_current_numa_node().expect("native thread node");
        assert_eq!(query_memory_residency(bytes, 1, node), Unknown);
        // MEM_COMMIT in the existing reservation.
        // SAFETY: address identifies the owned reservation, and size fits.
        let committed = unsafe { VirtualAlloc(reservation.0, 1, 0x1000, 0x04) };
        assert_eq!(committed, reservation.0);
        // SAFETY: the first byte is committed and writable.
        unsafe { bytes.write_volatile(1) };
        assert!(matches!(
            query_memory_residency(bytes, 1, node),
            Local | Remote
        ));
    }

    #[cfg(not(all(not(miri), any(target_os = "linux", windows))))]
    #[test]
    fn absent_backend_is_explicit() {
        let data = [0_u8; 1];
        assert_eq!(
            query_memory_residency(data.as_ptr(), data.len(), NumaNodeId::ZERO),
            Unsupported
        );
    }
}
