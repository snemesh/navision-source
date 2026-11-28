// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The speed test sheet: which drive, whether to test writing. Writing is
//! off for good, with the reason, where the model's rule forbids it (the
//! system, swap, LVM, read-only); where only a mount (or an unlocked LUKS
//! volume) stands in the way, the toggle works and, on, the run unmounts
//! them for its time and mounts them back ([`nova_disks::bench::free`]).
//! The run itself — its progress and result — lives in `crate::speed`, so
//! the sheet stays a plain choice.

use super::Step;
use crate::speed::words;
use nova_disks::bench::{free, write_test};
use nova_disks::{Drive, ObjectId, Snapshot};

/// What writing would take away for the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frees {
    /// Mount points unmounted and mounted back.
    pub at: Vec<String>,
    /// LUKS volumes locked (they stay locked).
    pub locks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BenchSheet {
    pub drive: ObjectId,
    /// «WD_BLACK SN7100 2TB · 100 замеров по 10 МБ».
    pub about: String,
    /// Test writing too.
    pub write: bool,
    /// Why writing is off for good, when it must be.
    pub no_write: Option<String>,
    /// Writing unmounts these for the run.
    pub frees: Option<Frees>,
}

impl BenchSheet {
    /// The sheet for `d`; `can_free`: the source can unmount for a run.
    pub fn new(snap: &Snapshot, d: &Drive, can_free: bool) -> BenchSheet {
        let (no_write, frees) = match free::plan(snap, d) {
            Ok(None) => (None, None),
            Ok(Some(f)) if can_free => (None, Some(Frees { at: f.at, locks: f.locks })),
            Ok(Some(_)) => (write_test(snap, d).err().map(|why| words::no_write(&why)), None),
            Err(why) => (Some(words::no_write(&why)), None),
        };
        let write = no_write.is_none() && frees.is_none();
        BenchSheet { drive: d.id.clone(), about: format!("{} · 100 замеров по 10 МБ", d.name()), write, no_write, frees }
    }

    /// The toggle; it does not move while writing is forbidden.
    pub fn toggle_write(&mut self) {
        if self.no_write.is_none() {
            self.write = !self.write;
        }
    }

    /// The toggle's small print.
    pub fn small(&self) -> String {
        match (&self.no_write, &self.frees, self.write) {
            (Some(why), ..) => why.clone(),
            (None, Some(f), false) => format!("Выключено: смонтирован {}. Можно включить.", f.at.first().map_or("том", String::as_str)),
            _ => "Пишет и сразу возвращает прежние данные.".into(),
        }
    }

    /// What writing will do to the volumes, while it is on and they must
    /// be freed: the line under the toggle.
    pub fn frees_line(&self) -> Option<String> {
        let f = self.frees.as_ref().filter(|_| self.write && self.no_write.is_none())?;
        let mut line = format!("Тома на диске отмонтируются на время теста и смонтируются обратно: {}. Система может спросить пароль администратора.", f.at.join(", "));
        for l in &f.locks {
            line.push_str(&format!(" Зашифрованный {l} запрётся — откройте его потом паролем."));
        }
        Some(line)
    }

    /// «Начать» and «Ещё раз».
    pub fn next(&self) -> Step {
        let write = self.write && self.no_write.is_none();
        Step::Measure { drive: self.drive.clone(), write, free: write && self.frees.is_some() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    #[test]
    fn writing_follows_the_rule() {
        let s = server();
        let mut sys = BenchSheet::new(&s, &s.drives[0], true);
        assert_eq!((sys.write, sys.no_write.as_deref()), (false, Some("Для системного диска выключено.")));
        sys.toggle_write();
        assert!(!sys.write, "a forbidden toggle stays off");
        assert_eq!(sys.small(), "Для системного диска выключено.");
        let mut wd = BenchSheet::new(&s, &s.drives[3], true);
        assert!(wd.write && wd.no_write.is_none() && wd.frees.is_none());
        assert_eq!(wd.about, "WD_BLACK SN7100 2TB · 100 замеров по 10 МБ");
        assert_eq!(wd.next(), Step::Measure { drive: s.drives[3].id.clone(), write: true, free: false });
        wd.toggle_write();
        assert_eq!(wd.next(), Step::Measure { drive: s.drives[3].id.clone(), write: false, free: false });
    }

    #[test]
    fn a_mounted_data_disk_can_be_freed_for_the_run() {
        let s = server();
        let mut sea = BenchSheet::new(&s, &s.drives[1], true);
        assert!(!sea.write && sea.no_write.is_none(), "off, but it moves");
        assert_eq!(sea.small(), "Выключено: смонтирован /srv/storage. Можно включить.");
        assert!(sea.frees_line().is_none());
        sea.toggle_write();
        assert_eq!(sea.next(), Step::Measure { drive: s.drives[1].id.clone(), write: true, free: true });
        assert!(sea.frees_line().unwrap().starts_with("Тома на диске отмонтируются на время теста и смонтируются обратно: /srv/storage."));
        let stuck = BenchSheet::new(&s, &s.drives[1], false);
        assert_eq!(stuck.no_write.as_deref(), Some("Выключено: том смонтирован в /srv/storage."), "a source that cannot unmount");
    }
}
