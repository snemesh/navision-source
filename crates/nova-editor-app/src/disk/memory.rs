// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a file fits in memory before it is read. There is no limit by
//! size: a file of gigabytes opens when the machine has room for it. The
//! room is what the kernel says can be taken without swapping
//! (`MemAvailable` of `/proc/meminfo`), asked at the moment of opening.
//!
//! What a file costs: its bytes become the text without a copy, then a
//! rope of the text (its size and a little more); a file of `\r\n` lines
//! is copied once more while its line ends are turned to `\n`; its rows
//! on screen take some 40 bytes each. So up to three times its size at
//! the peak, a little over once after.

use std::fs;

/// How many times its size a file may take while it is taken in (see
/// the module): the peak of a `\r\n` file, with what its rows need.
const PEAK: u64 = 3;

/// Ok when a file of `size` bytes fits in the memory there is now; else
/// what the window says. When the kernel does not say, it is tried.
pub fn room_for(size: u64) -> Result<(), String> {
    let Some(free) = fs::read_to_string("/proc/meminfo").ok().as_deref().and_then(available) else { return Ok(()) };
    judge(size, free)
}

fn judge(size: u64, free: u64) -> Result<(), String> {
    let need = size.saturating_mul(PEAK);
    if need <= free {
        return Ok(());
    }
    Err(format!("Файлу {} нужно около {} памяти, а свободно {}: закройте что-нибудь и откройте снова", words(size), words(need), words(free)))
}

/// `MemAvailable` in bytes.
fn available(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemAvailable:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// A size as people say it.
fn words(bytes: u64) -> String {
    const GB: f64 = (1u64 << 30) as f64;
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} ГБ", b as f64 / GB).replace('.', ","),
        b => format!("{} МБ", (b >> 20).max(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_opens_when_there_is_room_for_it() {
        let info = "MemTotal:       32000000 kB\nMemFree:  100 kB\nMemAvailable:    8388608 kB\n";
        assert_eq!(available(info), Some(8 << 30));
        assert_eq!(available("MemTotal: 1 kB\n"), None);
        assert!(judge(2 << 30, 8 << 30).is_ok(), "2 GB in 8 GB free");
        let no = judge(4 << 30, 8 << 30).unwrap_err();
        assert!(no.contains("4,0 ГБ") && no.contains("12,0 ГБ") && no.contains("8,0 ГБ"), "{no}");
        assert!(room_for(1).is_ok(), "a small file on this machine");
    }
}
