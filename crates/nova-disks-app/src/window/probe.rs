// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! For check scripts (`NOVA_DISKS_PROBE=<file>`): what the window shows,
//! written to the file whenever it changes — each region with what it does
//! (topmost first, in surface coordinates), the sheet and the menu, every
//! message so far. A thread of its own writes the file, started only when
//! the variable is set; otherwise this is nothing at all.

use crate::sheet::Sheet;
use crate::toast::Toast;
use crate::ui::Hit;
use std::sync::mpsc::{channel, Sender};

#[derive(Default)]
pub(super) struct Probe {
    tx: Option<Sender<String>>,
    /// The last text sent, and the messages seen.
    last: String,
    toasts: Vec<String>,
    seen: Option<Toast>,
}

impl Probe {
    pub fn from_env() -> Probe {
        let Some(path) = std::env::var_os("NOVA_DISKS_PROBE") else { return Probe::default() };
        let (tx, rx) = channel::<String>();
        let spawned = std::thread::Builder::new().name("nova-disks probe".into()).spawn(move || {
            for text in rx {
                if nova_paths::file::write_atomic(std::path::Path::new(&path), text.as_bytes()).is_err() {
                    break;
                }
            }
        });
        Probe { tx: spawned.ok().map(|_| tx), ..Probe::default() }
    }

    /// Writes what the window shows now, if it changed.
    pub fn show(&mut self, hits: &[Hit], sheet: Option<&Sheet>, menu: bool, toast: Option<&Toast>) {
        let Some(tx) = &self.tx else { return };
        if let Some(t) = toast.filter(|t| self.seen.as_ref() != Some(*t)) {
            self.toasts.push(format!("toast {} {}", if t.failed { "failed" } else { "ok" }, t.text));
            self.seen = Some(t.clone());
        }
        let text = describe(hits, sheet, menu, &self.toasts);
        if text != self.last {
            self.last = text.clone();
            let _ = tx.send(text);
        }
    }
}

/// The sheet's kind, as the script names it.
fn sheet_name(s: &Sheet) -> &'static str {
    match s {
        Sheet::Format(_) => "format",
        Sheet::Partition(_) => "partition",
        Sheet::Confirm(_) => "confirm",
        Sheet::Check { .. } => "check",
        Sheet::Smart { .. } => "smart",
        Sheet::Image(_) => "image",
        Sheet::Resize(_) => "resize",
        Sheet::Bench(_) => "bench",
        Sheet::Rename(_) => "rename",
    }
}

fn describe(hits: &[Hit], sheet: Option<&Sheet>, menu: bool, toasts: &[String]) -> String {
    let mut out = format!("sheet {}\nmenu {menu}\n", sheet.map_or("none", sheet_name));
    for t in toasts {
        out.push_str(t);
        out.push('\n');
    }
    for h in hits {
        let r = h.rect;
        out.push_str(&format!("hit {:.1} {:.1} {:.1} {:.1} {:?}\n", r.x, r.y, r.w, r.h, h.act));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Act;
    use nova_anim::RectF;

    #[test]
    fn says_where_each_region_is_and_what_it_does() {
        let hits = [Hit { rect: RectF::new(10.0, 20.0, 30.0, 40.0), act: Act::Format, glass: true }];
        let text = describe(&hits, None, false, &["toast ok Готово".into()]);
        assert_eq!(text, "sheet none\nmenu false\ntoast ok Готово\nhit 10.0 20.0 30.0 40.0 Format\n");
        // Unset: no thread, nothing written.
        let mut p = Probe::default();
        p.show(&hits, None, false, None);
        assert!(p.last.is_empty());
    }
}
