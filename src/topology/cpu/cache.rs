//! CPU cache hierarchy discovery.

#[cfg(all(feature = "std", any(windows, target_os = "linux")))]
use super::super::types::CacheLevel;

#[cfg(all(feature = "std", any(target_os = "linux", test)))]
mod linux;
#[cfg(all(feature = "std", any(windows, test)))]
mod windows;

#[cfg(all(feature = "std", target_os = "linux"))]
pub(crate) fn detect_cache_levels_from(cpu_root: &std::path::Path) -> Option<Box<[CacheLevel]>> {
    linux::detect(cpu_root)
}

#[cfg(all(feature = "std", windows))]
pub(crate) fn detect_cache_levels(_logical_processors: usize) -> Option<Box<[CacheLevel]>> {
    windows::detect()
}
