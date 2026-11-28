// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the speed and size sheets do beyond a click: start a speed test
//! (refusing what the model's rule forbids, whatever the toggle said), and
//! let the size slider follow the pointer while it is held. And what every
//! sheet does when the disks change under it: one opened about a drive or
//! volume that is no longer there, or no longer the same one, closes.

use super::DisksWindow;
use crate::sheet::Sheet;
use nova_disks::ObjectId;
use std::time::Instant;

impl DisksWindow {
    /// Measure `drive`; failures to start become a message.
    pub(super) fn measure(&mut self, drive: &ObjectId, write: bool, free: bool) {
        let snap = self.session.snap.clone();
        let Some(d) = snap.drive(drive).or_else(|| self.session.images.iter().find(|i| &i.id == drive)) else { return };
        if let Err(e) = self.speed.measure(&snap, d, write, free) {
            self.session.toasts.fail(crate::words::error(&e), Instant::now());
        }
    }

    /// The disks were read again. A sheet names its drive or volume by an
    /// id that is a device's name (`…/block_devices/sdb1`), and the next
    /// disk plugged in gets the name of the one pulled out: «Форматировать»
    /// would then erase a disk the sheet never showed. So a sheet whose
    /// target is not what it was when it opened closes, saying why.
    pub(super) fn sheet_stands(&mut self) {
        if !self.sheet_open {
            return;
        }
        let Some((id, was)) = &self.sheet_of else { return };
        if self.session.snap.identity(id) == *was {
            return;
        }
        self.close_sheet();
        self.session.toasts.fail("Диск изменился, пока окно было открыто: выберите его заново", Instant::now());
    }

    /// The held slider at the pointer's `pos`; whether its value changed.
    pub(super) fn slide(&mut self, pos: (f32, f32)) -> bool {
        let Some(track) = self.sliding else { return false };
        let Some(Sheet::Resize(r)) = self.live_sheet() else { return false };
        let before = r.field.text().to_string();
        r.held = true;
        r.slide(nova_paint::slider::value_at(pos.0, track));
        r.field.text() != before || before.is_empty()
    }

    /// The pointer let go: the slider is no longer held.
    pub(super) fn let_go(&mut self) {
        if self.sliding.take().is_some() {
            if let Some(Sheet::Resize(r)) = self.sheet.as_mut() {
                r.held = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::act::tests::{settle, window};
    use crate::sheet::Sheet;
    use crate::speed::State;
    use crate::ui::Act;
    use nova_anim::RectF;
    use nova_app::Cx;

    #[test]
    fn the_bench_sheet_measures_the_empty_drive_and_its_tile_keeps_the_result() {
        let mut w = window();
        let mut cx = Cx::default();
        let wd = w.session.snap.drives[3].clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(wd.id.clone())));
        w.act(&mut cx, Act::Bench);
        let Some(Sheet::Bench(b)) = &w.sheet else { panic!("the sheet") };
        assert!(b.write, "nothing is mounted on it: writing is tested too");
        w.act(&mut cx, Act::SheetNext);
        assert!(w.sheet_open, "the sheet stays to show the run");
        settle(&mut w, |w| w.speed.run_of(&wd.id).is_some_and(|r| r.state != State::Running));
        let run = w.speed.run_of(&wd.id).unwrap();
        assert_eq!(run.state, State::Done);
        assert_eq!(run.result.write.len(), 100);
        assert!(w.speed.last(&wd).is_some());
    }

    #[test]
    fn a_sheet_closes_when_another_disk_takes_its_drives_name() {
        // #931: the confirmation kept the id (`…/sdb1`) across new
        // snapshots, and would have formatted whatever had that name.
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].id.clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(sea)));
        w.act(&mut cx, Act::Format);
        w.act(&mut cx, Act::SheetNext);
        assert!(matches!(w.sheet, Some(Sheet::Confirm(_))) && w.sheet_open);
        // Unmounted meanwhile: still the same volume, the question stays.
        let mut snap = (*w.session.snap).clone();
        snap.drives[1].volumes[0].mount_points.clear();
        w.session.snap = std::sync::Arc::new(snap.clone());
        w.sheet_stands();
        assert!(w.sheet_open, "the same disk: nothing closes");
        // Pulled out, and another disk plugged in gets the same names.
        snap.drives[1].serial = "ANOTHER-0001".into();
        snap.drives[1].volumes[0].uuid = "0000-0001".into();
        w.session.snap = std::sync::Arc::new(snap);
        w.sheet_stands();
        assert!(!w.sheet_open, "not the disk the question was about");
        assert!(w.session.toasts.last().is_some_and(|t| t.failed && t.text.starts_with("Диск изменился")));
    }

    #[test]
    fn closing_the_sheet_stops_the_run() {
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(sea.id.clone())));
        w.act(&mut cx, Act::Bench);
        let Some(Sheet::Bench(b)) = &w.sheet else { panic!() };
        assert!(!b.write && b.no_write.is_none() && b.frees.is_some(), "mounted: off, but it may be switched on");
        // Writing without leave to unmount: the model refuses before anything runs.
        w.measure(&sea.id, true, false);
        assert!(w.session.toasts.last().unwrap().failed);
        w.act(&mut cx, Act::SheetCancel);
        assert!(!w.sheet_open);
    }

    #[test]
    fn writing_to_the_mounted_seagate_unmounts_it_for_the_run_and_mounts_it_back() {
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].clone();
        let id = sea.volumes[0].id.clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(sea.id.clone())));
        w.act(&mut cx, Act::Bench);
        w.act(&mut cx, Act::Toggle(crate::sheet::Toggle::Write));
        let Some(Sheet::Bench(b)) = &w.sheet else { panic!() };
        assert!(b.write && b.frees_line().is_some(), "on, with the line of what it unmounts");
        w.act(&mut cx, Act::SheetNext);
        settle(&mut w, |w| w.speed.run_of(&sea.id).is_some_and(|r| r.state != State::Running));
        let run = w.speed.run_of(&sea.id).unwrap();
        assert_eq!((run.state.clone(), run.result.write.len()), (State::Done, 100));
        assert_eq!(run.restored.as_ref().unwrap().mounted, ["/srv/storage"]);
        settle(&mut w, |w| w.session.snap.volume(&id).is_some_and(|v| v.is_mounted()));
        assert_eq!(w.session.snap.volume(&id).unwrap().mount_points, ["/srv/storage"]);
    }

    #[test]
    fn the_system_drives_write_toggle_is_dead_and_says_why() {
        let mut w = window();
        let mut cx = Cx::default();
        let sys = w.session.snap.drives[0].clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(sys.id.clone())));
        w.act(&mut cx, Act::Bench);
        let Some(Sheet::Bench(b)) = &w.sheet else { panic!() };
        let why = b.no_write.clone().unwrap();
        w.act(&mut cx, Act::Why(why.clone()));
        let t = w.session.toasts.last().unwrap();
        assert!(t.why && t.text == why, "a click on the dead toggle is never silent");
    }

    #[test]
    fn shrinking_asks_runs_on_the_fake_and_mounts_again() {
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].clone();
        let id = sea.volumes[0].id.clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(sea.id.clone())));
        w.act(&mut cx, Act::Resize);
        let Some(Sheet::Resize(r)) = w.live_sheet() else { panic!() };
        r.slide(0.5);
        let size = r.size().unwrap();
        w.act(&mut cx, Act::SheetNext);
        assert!(matches!(&w.sheet, Some(Sheet::Resize(r)) if r.confirming), "asks before shrinking");
        w.act(&mut cx, Act::SheetNext);
        assert!(!w.sheet_open);
        settle(&mut w, |w| !w.session.busy(&id) && w.session.snap.volume(&id).is_some_and(|v| v.size == size && v.is_mounted()));
        let v = w.session.snap.volume(&id).unwrap();
        assert_eq!((v.size, v.is_mounted()), (size, true));
        assert!(w.session.toasts.last().unwrap().text.starts_with("Размер «ServerData» — "));
    }

    #[test]
    fn the_slider_follows_the_pointer() {
        let mut w = window();
        let mut cx = Cx::default();
        // Room after the Seagate's partition: halve it first in the fake.
        let sea = w.session.snap.drives[1].clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(sea.id.clone())));
        w.act(&mut cx, Act::Resize);
        let Some(Sheet::Resize(r)) = &w.sheet else { panic!("the size sheet") };
        let start = r.field.text().to_string();
        let track = RectF::new(100.0, 200.0, 400.0, 22.0);
        w.press(&mut cx, Act::Slide(track), (100.0, 211.0), 1, false);
        let Some(Sheet::Resize(r)) = &w.sheet else { panic!() };
        assert!(r.held);
        assert_eq!(r.size(), Some(r.limits.min), "the left end is the smallest size");
        assert_ne!(r.field.text(), start);
        assert!(w.drag((300.0, 211.0)));
        w.let_go();
        let Some(Sheet::Resize(r)) = &w.sheet else { panic!() };
        assert!(!r.held && r.size().unwrap() > r.limits.min);
    }
}
