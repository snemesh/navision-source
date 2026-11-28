// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What nova-hold says: on the console it runs on, as always, and in
//! `nova-hold.log` next to the compositor's log — the console's text is gone
//! once someone logs in on it again, and a seat that went wrong is found out
//! later, from the next session (2026-10-27: no trace was left).

use std::{
    fs::File,
    io::Write,
    path::Path,
    sync::{Mutex, OnceLock},
};

static FILE: OnceLock<Mutex<(File, u64)>> = OnceLock::new();

/// A session's worth of lines is a few per restart; past this something
/// repeats in a loop, and the rest is left to the console.
const MAX_BYTES: u64 = 1 << 20;

/// Start the file for this session (the one before is replaced).
pub fn open(path: &Path) {
    match File::create(path) {
        Ok(file) => {
            let _ = FILE.set(Mutex::new((file, 0)));
        }
        Err(err) => eprintln!("nova-hold: cannot write {}: {err}", path.display()),
    }
}

/// Say `line` on the console and, stamped, in the file.
pub fn say(line: &str) {
    eprintln!("{line}");
    let Some(file) = FILE.get() else { return };
    let Ok(mut guard) = file.lock() else { return };
    let (file, written) = &mut *guard;
    let entry = format!("{} {line}\n", stamp());
    if *written + entry.len() as u64 <= MAX_BYTES && file.write_all(entry.as_bytes()).is_ok() {
        *written += entry.len() as u64;
    }
}

/// `2026-10-27T20:14:01.883Z`, as the compositor's log stamps its lines.
fn stamp() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    utc(now.as_secs() as i64, now.subsec_millis())
}

fn utc(secs: i64, millis: u32) -> String {
    let t = secs as libc::time_t;
    // SAFETY: gmtime_r fills the tm it is given; both live across the call.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::gmtime_r(&t, &mut tm) };
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{millis:03}Z", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

/// `note!("…", …)`: [`say`] a formatted line.
macro_rules! note {
    ($($arg:tt)*) => {
        $crate::note::say(&format!($($arg)*))
    };
}
pub(crate) use note;

#[cfg(test)]
mod tests {
    #[test]
    fn lines_are_stamped_as_the_compositor_stamps_its_own() {
        assert_eq!(super::utc(1_761_595_441, 883), "2025-10-27T20:04:01.883Z");
        assert_eq!(super::utc(0, 5), "1970-01-01T00:00:00.005Z");
    }
}
