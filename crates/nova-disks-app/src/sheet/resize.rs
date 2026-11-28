// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The size sheet: a slider and a size field from the smallest to the
//! largest size the model allows, one line saying what will happen, and a
//! confirmation before shrinking. The field's text is what counts; the
//! slider writes it (keeping its exact ends) and follows what is typed.

use super::fields::Fields;
use super::{FieldId, Plan, Step};
use crate::{model::names, words};
use nova_disks::resize::{self, Closed, Limits, Refusal, Way};
use nova_disks::{ObjectId, Op, Snapshot, Volume};
use nova_edit::Field;

/// What the chosen size does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Grow(u64),
    Shrink(u64),
    Same,
    /// The field holds no size.
    Bad,
}

#[derive(Debug, Clone)]
pub struct Resize {
    pub volume: ObjectId,
    /// «ServerData · сейчас 16,0 ТБ».
    pub about: String,
    /// The volume's name and its filesystem's, for the texts.
    pub name: String,
    pub fs: String,
    /// Nothing recognised on it: only the partition changes.
    pub empty: bool,
    /// Why it cannot be resized at all.
    pub refusal: Option<String>,
    pub limits: Limits,
    pub field: Field,
    /// The text the slider wrote and the exact size it meant.
    exact: (String, u64),
    /// «Изменить» found no size in the field.
    pub bad: bool,
    /// The slider is held: its tip shows.
    pub held: bool,
    /// Asking before shrinking.
    pub confirming: bool,
}

pub(crate) fn refusal(r: &Refusal) -> String {
    match r {
        Refusal::System => "С этого раздела работает Ubuntu: его размер не меняют.".into(),
        Refusal::Lvm => "Это физический том LVM: его размер меняют средствами LVM.".into(),
        Refusal::Encrypted => "Том зашифрован: «Диски» пока не меняют размер таких томов.".into(),
        Refusal::Unsupported(kind) => format!("{} не умеет менять размер.", words::fs_name(kind)),
        Refusal::Container => "Это расширенный раздел MBR: меняйте размер разделов внутри него.".into(),
        Refusal::NotPartition | Refusal::NotFound => "Это не раздел: менять нечего.".into(),
    }
}

impl Resize {
    /// The sheet for partition `part`, whose filesystem is `vol`.
    pub fn new(snap: &Snapshot, part: &Volume, vol: &Volume) -> Resize {
        let name = names::part_name(part);
        let fs = words::fs_name(&names::content_kind(vol));
        let current = part.partition.as_ref().map_or(part.size, |p| p.size);
        let (limits, refusal) = match resize::limits(snap, &part.id) {
            Ok(l) => (l, None),
            Err(r) => (Limits { current, min: current, max: current, shrink: Err(Closed::NoRoom), grow: Err(Closed::NoRoom), used: None }, Some(refusal(&r))),
        };
        let text = nova_words::size(current);
        let mut field = Field::new(&text);
        field.select_all();
        Resize {
            volume: part.id.clone(),
            about: format!("{name} · сейчас {}", nova_words::size(current)),
            name,
            fs,
            empty: matches!(vol.content, nova_disks::Content::Empty),
            refusal,
            limits,
            field,
            exact: (text, current),
            bad: false,
            held: false,
            confirming: false,
        }
    }

    /// The size chosen, within the limits; `None` when the field holds none.
    pub fn size(&self) -> Option<u64> {
        let text = self.field.text();
        if text == self.exact.0 {
            return Some(self.exact.1);
        }
        resize::parse(text).map(|s| self.limits.fit(s))
    }

    pub fn change(&self) -> Change {
        match self.size() {
            None => Change::Bad,
            Some(s) if s > self.limits.current => Change::Grow(s - self.limits.current),
            Some(s) if s < self.limits.current => Change::Shrink(self.limits.current - s),
            Some(_) => Change::Same,
        }
    }

    /// Where the slider stands, 0 to 1.
    pub fn value(&self) -> f32 {
        let l = &self.limits;
        let s = self.size().unwrap_or(l.current);
        if l.max <= l.min { 0.5 } else { ((s.saturating_sub(l.min)) as f64 / (l.max - l.min) as f64).clamp(0.0, 1.0) as f32 }
    }

    /// The slider moved to `v`: a round size in the field (the exact ends
    /// at the ends, the current size near where it was).
    pub fn slide(&mut self, v: f32) {
        let l = self.limits;
        if !l.any() {
            return;
        }
        let raw = l.min as f64 + (l.max - l.min) as f64 * f64::from(v.clamp(0.0, 1.0));
        let size = if v <= 0.0 {
            l.min
        } else if v >= 1.0 {
            l.max
        } else if (raw - l.current as f64).abs() < (l.max - l.min) as f64 / 400.0 {
            l.current
        } else {
            // Rounded the way the window writes sizes, so the field reads well —
            // unless rounding turns a move one way into a change the other way:
            // then the size as it is (aligned), or no change.
            let rounded = resize::parse(&nova_words::size(raw as u64)).map_or(raw as u64, |s| l.fit(s));
            let crosses = |s: u64| s != l.current && (raw < l.current as f64) != (s < l.current);
            [rounded, l.fit(raw as u64)].into_iter().find(|&s| !crosses(s)).unwrap_or(l.current)
        };
        let text = nova_words::size(size);
        self.field = Field::new(&text);
        self.exact = (text, size);
        self.bad = false;
    }

    /// The one line under the slider: what will happen.
    pub fn summary(&self) -> String {
        let unmount = |w: Result<Way, Closed>| if w == Ok(Way::Unmount) { " На время том отмонтируется." } else { "" };
        match self.change() {
            Change::Grow(d) if self.empty => format!("Раздел вырастет на {}.", nova_words::size(d)),
            Change::Grow(d) => format!("Раздел вырастет на {}, файловая система — следом, данные останутся.{}", nova_words::size(d), unmount(self.limits.grow)),
            Change::Shrink(d) => format!("Сначала файловая система сожмётся на {}, затем раздел.{}", nova_words::size(d), unmount(self.limits.shrink)),
            Change::Same => "Сдвиньте ползунок или впишите размер.".into(),
            Change::Bad => "Впишите размер: «500 ГБ», «1,5 ТБ» или «750G».".into(),
        }
    }

    /// Why a direction is closed, when one is.
    pub fn notes(&self) -> Vec<String> {
        let fs = &self.fs;
        let mut out = Vec::new();
        match self.limits.shrink {
            Err(Closed::UsageUnknown) => out.push("Уменьшить можно смонтированный том: так видно, сколько он занимает.".to_string()),
            Err(Closed::Filesystem) => out.push(format!("{fs} не уменьшается.")),
            Err(Closed::MountFirst) => out.push(format!("{fs} уменьшается только смонтированным.")),
            Err(Closed::NoRoom) => out.push("Данные занимают почти весь раздел: уменьшать некуда.".into()),
            Ok(_) => {}
        }
        match self.limits.grow {
            Err(Closed::NoRoom) => out.push("Справа от раздела нет свободного места.".into()),
            Err(Closed::Filesystem) => out.push(format!("{fs} не увеличивается.")),
            Err(Closed::MountFirst) => out.push(format!("{fs} увеличивается только смонтированным.")),
            Err(Closed::UsageUnknown) | Ok(_) => {}
        }
        out
    }

    /// The main button: «Изменить», then «Уменьшить» after asking.
    pub fn next(&mut self) -> Step {
        if self.refusal.is_some() {
            return Step::Close;
        }
        match self.change() {
            Change::Bad => {
                self.bad = true;
                Step::Stay
            }
            Change::Same => Step::Stay,
            Change::Shrink(_) if !self.confirming => {
                self.confirming = true;
                Step::Stay
            }
            Change::Grow(_) | Change::Shrink(_) => match self.size() {
                Some(size) => Step::Run(Plan::Run(Op::ResizePartition { volume: self.volume.clone(), size })),
                None => Step::Stay,
            },
        }
    }

    /// «Назад» from the confirmation.
    pub fn back(&mut self) {
        self.confirming = false;
    }
}

impl Fields for Resize {
    fn focus(&self) -> FieldId {
        FieldId::Size
    }
    fn set_focus(&mut self, _: FieldId) {}
    fn field_mut(&mut self, _: FieldId) -> &mut Field {
        self.bad = false;
        &mut self.field
    }
    fn tab(&mut self, _: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;
    use nova_disks::Usage;

    const GB: u64 = 1_000_000_000;

    fn seagate(half: bool) -> (Snapshot, Resize) {
        let mut s = server();
        if half {
            let size = 8_000_000_000_000;
            let v = &mut s.drives[1].volumes[0];
            v.size = size;
            v.partition.as_mut().unwrap().size = size;
            v.usage = Some(Usage { total: size, free: size - 2_911 * GB, available: size - 3_000 * GB });
        }
        let v = s.drives[1].volumes[0].clone();
        let r = Resize::new(&s, &v, &v);
        (s, r)
    }

    #[test]
    fn opens_at_the_current_size() {
        let (_, r) = seagate(false);
        assert_eq!(r.about, "ServerData · сейчас 16,0 ТБ");
        assert_eq!((r.field.text(), r.change()), ("16,0 ТБ", Change::Same));
        assert_eq!(r.value(), 1.0, "it cannot grow: the knob is at the right end");
        assert!(r.refusal.is_none());
        assert_eq!(r.notes(), ["Справа от раздела нет свободного места."]);
    }

    #[test]
    fn the_slider_writes_round_sizes_and_exact_ends() {
        let (_, mut r) = seagate(true);
        r.slide(0.0);
        assert_eq!(r.size(), Some(r.limits.min));
        r.slide(1.0);
        assert_eq!(r.size(), Some(r.limits.max));
        r.slide(0.5);
        let mid = r.size().unwrap();
        assert!(mid > r.limits.min && mid < r.limits.max);
        assert_eq!(r.field.text(), nova_words::size(mid));
        assert!((r.value() - 0.5).abs() < 0.02);
    }

    /// A step of the slider to the left shrinks, even where the round size
    /// it would write («1,10 ТБ» for a 1 TiB partition) is above the current.
    #[test]
    fn the_slider_left_never_grows() {
        const TIB: u64 = 1 << 40;
        let mut s = server();
        let d = &mut s.drives[1];
        d.size = 1_200 * GB;
        let v = &mut d.volumes[0];
        v.size = TIB;
        let p = v.partition.as_mut().unwrap();
        p.offset = 1 << 20;
        p.size = TIB;
        v.usage = Some(Usage { total: TIB, free: TIB - 900 * GB, available: TIB - 900 * GB });
        let v = s.drives[1].volumes[0].clone();
        let mut r = Resize::new(&s, &v, &v);
        let l = r.limits;
        assert!(l.min < l.current && l.current < l.max, "{l:?}");
        let at = |size: u64| ((size - l.min) as f64 / (l.max - l.min) as f64) as f32;
        r.slide(at(l.current - 2 * GB));
        assert!(matches!(r.change(), Change::Shrink(_)), "{:?}: «{}»", r.change(), r.summary());
        r.slide(at(l.current + 2 * GB));
        assert!(matches!(r.change(), Change::Grow(_)), "{:?}: «{}»", r.change(), r.summary());
    }

    #[test]
    fn typing_moves_the_slider_and_says_what_happens() {
        let (_, mut r) = seagate(true);
        r.field_mut(FieldId::Size).select_all();
        r.field_mut(FieldId::Size).type_text("10 ТБ");
        // Whole MiB, as near as can be.
        let ten = r.size().unwrap();
        assert!(ten % (1 << 20) == 0 && ten.abs_diff(10_000 * GB) < 1 << 20);
        assert_eq!(r.change(), Change::Grow(ten - 8_000 * GB));
        assert_eq!(r.summary(), "Раздел вырастет на 2,00 ТБ, файловая система — следом, данные останутся.");
        r.field_mut(FieldId::Size).select_all();
        r.field_mut(FieldId::Size).type_text("5000G");
        assert!(matches!(r.change(), Change::Shrink(d) if d.abs_diff(3_000 * GB) < 1 << 20));
        assert!(r.summary().contains("На время том отмонтируется"), "ext4 shrinks unmounted");
        // Too small: the smallest size the data allows.
        r.field_mut(FieldId::Size).select_all();
        r.field_mut(FieldId::Size).type_text("1 ТБ");
        assert_eq!(r.size(), Some(r.limits.min));
        r.field_mut(FieldId::Size).select_all();
        r.field_mut(FieldId::Size).type_text("много");
        assert_eq!(r.change(), Change::Bad);
        assert_eq!(r.next(), Step::Stay);
        assert!(r.bad);
    }

    #[test]
    fn growing_runs_at_once_shrinking_asks_first() {
        let (_, mut r) = seagate(true);
        r.slide(1.0);
        let max = r.limits.max;
        assert_eq!(r.next(), Step::Run(Plan::Run(Op::ResizePartition { volume: r.volume.clone(), size: max })));
        r.slide(0.0);
        assert_eq!(r.next(), Step::Stay);
        assert!(r.confirming);
        r.back();
        assert!(!r.confirming);
        r.next();
        let Step::Run(Plan::Run(Op::ResizePartition { size, .. })) = r.next() else { panic!("shrinks after asking") };
        assert_eq!(size % (1 << 20), 0);
    }

    #[test]
    fn refused_volumes_say_why() {
        let s = server();
        let pv = s.drives[0].volumes[2].clone();
        let mut r = Resize::new(&s, &pv, &pv);
        assert!(r.refusal.as_deref().unwrap().contains("Ubuntu"));
        assert_eq!(r.next(), Step::Close);
        let efi = s.drives[2].volumes[0].clone();
        assert_eq!(Resize::new(&s, &efi, &efi).refusal.as_deref(), Some("FAT32 не умеет менять размер."));
    }
}
