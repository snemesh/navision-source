// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What udisks2 does not say, asked of the kernel: the devices a
//! device-mapper device or a software RAID is built on (sysfs), and free space on a mounted
//! filesystem (statvfs).

use crate::model::Usage;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;

/// Kernel names of the devices under `/sys/block/<name>/slaves`.
pub fn slaves(name: &str) -> Vec<String> {
    if name.contains('/') || name.starts_with('.') {
        return Vec::new();
    }
    let Ok(dir) = std::fs::read_dir(format!("/sys/block/{name}/slaves")) else { return Vec::new() };
    let mut out: Vec<String> = dir.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    out.sort();
    out
}

/// Space on the filesystem mounted at `at`.
pub fn usage(at: &str) -> Option<Usage> {
    let path = CString::new(std::path::Path::new(at).as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct for the kernel to fill.
    if unsafe { libc::statvfs(path.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let unit = st.f_frsize as u64;
    Some(Usage { total: st.f_blocks as u64 * unit, free: st.f_bfree as u64 * unit, available: st.f_bavail as u64 * unit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_has_space() {
        let u = usage("/").expect("statvfs /");
        assert!(u.total > 0 && u.free <= u.total && u.available <= u.free);
        assert!(usage("/no/such/mount").is_none());
    }

    #[test]
    fn slaves_reject_odd_names() {
        assert!(slaves("../etc").is_empty());
        assert!(slaves("no-such-device").is_empty());
    }
}
