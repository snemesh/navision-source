// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What clicks do: choose a drive or a piece of its bar, open the menu and
//! the sheets, run operations through the session (refusing what the
//! running system stands on, whatever the buttons said), open Files or
//! Помощник at a mount point.

use super::DisksWindow;
use crate::model::actions::{self, MenuItem};
use crate::model::names;
use crate::sheet::{BenchSheet, Form, Plan, Resize, Sheet, Step};
use crate::ui::Act;
use crate::words;
use nova_app::Cx;
use nova_disks::{Op, Volume};
use std::time::Instant;

/// What is chosen, cloned out of the snapshot: the drive, its partition,
/// the volume the card shows and the free space.
#[derive(Default)]
pub(super) struct Chosen {
    pub drive: Option<nova_disks::Drive>,
    pub part: Option<Volume>,
    pub vol: Option<Volume>,
    pub free: Option<(u64, u64)>,
}

impl DisksWindow {
    /// The chosen drive, partition and volume, cloned out of the snapshot;
    /// the drive named as the window shows it (the user's name or the
    /// friendly one), so the sheets say what the sidebar says.
    pub(super) fn chosen(&mut self) -> Chosen {
        let snap = self.session.snap.clone();
        let images = self.session.images.clone();
        match self.sel.show(&snap, &images) {
            Some(s) => {
                let mut drive = s.drive.clone();
                if !s.image {
                    drive.model = self.session.aliases.display(s.drive);
                    drive.vendor.clear();
                }
                Chosen { drive: Some(drive), part: s.part().cloned(), vol: s.volume(&snap).cloned(), free: s.free().map(|f| (f.offset, f.size)) }
            }
            None => Chosen::default(),
        }
    }

    /// With the shown bar: choose in it.
    fn choose(&mut self, how: impl FnOnce(&mut crate::model::Selection, &crate::model::Shown)) {
        let snap = self.session.snap.clone();
        let images = self.session.images.clone();
        let mut sel = self.sel.clone();
        if let Some(shown) = sel.show(&snap, &images) {
            let mut next = sel.clone();
            how(&mut next, &shown);
            self.sel = next;
        }
    }

    /// A press that is not on a glass button.
    pub(super) fn press(&mut self, cx: &mut Cx, act: Act, pos: (f32, f32), clicks: u32, extend: bool) {
        if let Act::Field(id) = act {
            let at = self.fields.at(id, pos.0);
            if let Some(f) = self.live_sheet().and_then(Sheet::editing) {
                f.set_focus(id);
                let field = f.field_mut(id);
                match (clicks, at) {
                    (2.., _) => field.select_all(),
                    (_, Some(at)) => field.place(at, extend),
                    _ => {}
                }
                self.dragging = Some(id);
            }
            return;
        }
        if let Act::Slide(track) = act {
            self.sliding = Some(track);
            self.slide(pos);
            return;
        }
        if act == Act::Title {
            if clicks >= 2 {
                self.rename_volume();
            }
            return;
        }
        self.act(cx, act);
    }

    /// The pointer moved to `pos` while a field is being selected.
    pub(super) fn drag(&mut self, pos: (f32, f32)) -> bool {
        if self.sliding.is_some() {
            return self.slide(pos);
        }
        let Some(id) = self.dragging else { return false };
        let at = self.fields.at(id, pos.0);
        match (at, self.live_sheet().and_then(Sheet::editing)) {
            (Some(at), Some(f)) => {
                let field = f.field_mut(id);
                let before = field.selection();
                field.place(at, true);
                field.selection() != before
            }
            _ => false,
        }
    }

    pub(super) fn say(&mut self, text: impl Into<String>) {
        self.session.toasts.say(text, Instant::now());
    }

    /// Run `plan` unless it touches what the running system stands on (a
    /// name the boot does not look for aside).
    pub(super) fn run(&mut self, plan: Plan) {
        let ops = match &plan {
            Plan::Run(op) => vec![op.clone()],
            Plan::Each(ops) => ops.clone(),
            Plan::TableThenPartition { drive, kind, erase, .. } => vec![Op::CreateTable { drive: drive.clone(), kind: kind.clone(), erase: *erase }],
        };
        if !ops.iter().all(|op| self.allowed(op)) {
            self.session.toasts.fail("С этого диска работает Ubuntu: «Диски» его не меняют", Instant::now());
            return;
        }
        self.session.run(plan);
    }

    pub(super) fn step(&mut self, step: Step) {
        match step {
            Step::Stay => {}
            Step::Close => self.close_sheet(),
            Step::Run(plan) => {
                self.close_sheet();
                self.run(plan);
            }
            Step::Say(text) => {
                self.close_sheet();
                self.say(text);
            }
            Step::Probe(path) => self.files.check(path),
            Step::Measure { drive, write, free } => self.measure(&drive, write, free),
            Step::Alias { drive, name } => {
                self.close_sheet();
                self.name_drive(&drive, &name);
            }
        }
    }

    fn menu_item(&mut self, cx: &mut Cx, item: MenuItem) {
        self.menu = false;
        let Some(drive) = self.chosen().drive else { return };
        match item {
            MenuItem::RenameDrive => self.rename_drive(&drive.id),
            MenuItem::FormatDisk => self.open_sheet(Sheet::Partition(Form::partition(&self.session.snap, &drive))),
            MenuItem::MakeImage | MenuItem::Restore | MenuItem::PartImage | MenuItem::PartRestore | MenuItem::Detach => self.image_item(item, &drive),
            MenuItem::Bench => self.act(cx, Act::Bench),
            MenuItem::Smart => self.open_sheet(Sheet::Smart { drive: drive.id.clone() }),
            MenuItem::SelfTest => self.run(Plan::Run(actions::self_test(&drive))),
            MenuItem::Eject => self.run(Plan::Run(Op::Eject { drive: drive.id.clone() })),
            MenuItem::PowerOff => self.run(Plan::Run(Op::PowerOff { drive: drive.id.clone() })),
        }
    }

    /// What `act` does (pressed, or let go over, for a glass button).
    pub(super) fn act(&mut self, cx: &mut Cx, act: Act) {
        let Chosen { drive, part, vol, free } = self.chosen();
        match act {
            Act::Row(t) => {
                self.sel.choose(t);
                self.menu = false;
                self.scroll = 0.0;
            }
            Act::Piece(i) => self.choose(|sel, shown| sel.choose_piece(shown, i)),
            Act::Holder(i) => self.choose(|sel, shown| sel.choose_holder(shown, i)),
            Act::More => self.menu = !self.menu,
            Act::Menu(item) => self.menu_item(cx, item),
            Act::Mount => {
                if let Some(v) = vol {
                    self.run(Plan::Run(Op::Mount { volume: v.id }));
                }
            }
            Act::Unmount => {
                if let Some(v) = vol {
                    self.run(Plan::Run(Op::Unmount { volume: v.id }));
                }
            }
            Act::Check => {
                if let (Some(p), Some(v)) = (part, vol) {
                    let about = format!("{} · {}", names::part_name(&p), words::fs_name(&names::content_kind(&v)));
                    self.open_sheet(Sheet::Check { volume: v.id.clone(), about, system: v.system, mounted: v.is_mounted(), repair: false });
                }
            }
            Act::Format => {
                if let (Some(p), Some(v)) = (part, vol) {
                    self.open_sheet(Sheet::Format(Form::format(&p, &v, drive.as_ref())));
                }
            }
            Act::Resize => {
                if let (Some(p), Some(v)) = (part, vol) {
                    self.open_sheet(Sheet::Resize(Resize::new(&self.session.snap, &p, &v)));
                }
            }
            Act::Rename => self.rename_volume(),
            // A single click on the name; the double one is a press.
            Act::Title => {}
            Act::Why(why) => {
                self.menu = false;
                self.session.toasts.why(why, Instant::now());
            }
            Act::Ask => {
                if let Some(at) = vol.and_then(|v| v.mount_points.first().cloned()) {
                    let brain = nova_launch::sibling("nova-brain").into_os_string();
                    cx.launch(vec![brain, "--cwd".into(), at.clone().into(), "--ask".into(), format!("Что занимает место в {at}?").into()]);
                }
            }
            Act::Open => {
                if let Some(at) = vol.and_then(|v| v.mount_points.first().cloned()) {
                    cx.launch(vec![nova_launch::sibling("nova-files").into_os_string(), "--folder".into(), at.into()]);
                }
            }
            Act::Partition => {
                if let Some(d) = drive {
                    self.open_sheet(Sheet::Partition(Form::partition(&self.session.snap, &d)));
                }
            }
            Act::NewPartition => {
                if let (Some(d), Some(free)) = (drive, free) {
                    self.open_sheet(Sheet::Partition(Form::new_partition(&d, free)));
                }
            }
            Act::CancelJob(job) => self.session.run(Plan::Run(Op::CancelJob { job })),
            Act::Attach => self.open_sheet(Sheet::Image(crate::sheet::ImageSheet::attach())),
            Act::PickFile => self.pick_file(),
            Act::Smart => {
                if let Some(d) = drive {
                    self.open_sheet(Sheet::Smart { drive: d.id });
                }
            }
            Act::Bench => {
                if let Some(d) = drive {
                    self.open_sheet(Sheet::Bench(BenchSheet::new(&self.session.snap, &d, self.speed.can_free())));
                }
            }
            Act::BenchStop => self.speed.stop(),
            Act::Slide(_) => {}
            Act::SheetCancel | Act::Dismiss => {
                self.close_sheet();
                self.menu = false;
            }
            Act::SheetNext => {
                if let Some(step) = self.live_sheet().map(Sheet::next) {
                    self.step(step);
                }
            }
            Act::SheetBack => {
                if let Some(s) = self.live_sheet() {
                    s.back();
                }
            }
            Act::SmartUpdate => {
                if let Some(d) = drive {
                    // Asked for: a sleeping disk spins up for it.
                    self.run(Plan::Run(Op::SmartUpdate { drive: d.id, wake: true }));
                }
            }
            Act::SelfTest => {
                self.close_sheet();
                if let Some(d) = drive {
                    self.run(Plan::Run(actions::self_test(&d)));
                }
            }
            Act::Choose(c) => {
                if let Some(s) = self.live_sheet() {
                    s.choose(c);
                }
            }
            Act::Toggle(t) => {
                if let Some(s) = self.live_sheet() {
                    s.toggle(t);
                }
            }
            Act::Field(id) => {
                if let Some(f) = self.live_sheet().and_then(Sheet::editing) {
                    f.set_focus(id);
                }
            }
            Act::Nothing => {}
        }
    }

    /// Text typed by dictation or pasted, into the field with the keyboard.
    pub(super) fn type_in(&mut self, text: &str) -> bool {
        let Some(f) = self.live_sheet().and_then(Sheet::editing) else { return false };
        let id = f.focus();
        let line: String = text.chars().filter(|c| !c.is_control()).collect();
        f.field_mut(id).paste(&line);
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sheet::FieldId;
    use crate::session::tests::PATIENCE;
    use crate::window::DisksWindow;
    use nova_disks::fake::Fake;
    use std::time::Duration;

    /// A window over the fake server with its first snapshot in.
    pub(crate) fn window() -> DisksWindow {
        let mut w = DisksWindow::new(Box::new(Fake::new()), || {});
        settle(&mut w, |w| w.session.read);
        w
    }

    /// Takes the service's answers in until `until` holds; fails after
    /// [`PATIENCE`].
    pub(crate) fn settle(w: &mut DisksWindow, until: impl Fn(&DisksWindow) -> bool) {
        let t0 = Instant::now();
        while !until(w) {
            assert!(t0.elapsed() < PATIENCE, "the fake server did not settle in {PATIENCE:?}");
            w.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_seagate_is_formatted_through_the_sheet_and_its_confirmation() {
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].id.clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(sea)));
        w.act(&mut cx, Act::Format);
        assert!(matches!(w.sheet, Some(Sheet::Format(_))));
        w.act(&mut cx, Act::Choose(crate::sheet::Choice::Fs(2)));
        w.act(&mut cx, Act::SheetNext);
        assert!(matches!(w.sheet, Some(Sheet::Confirm(_))), "asks before erasing");
        w.act(&mut cx, Act::SheetNext);
        assert!(!w.sheet_open);
        let id = w.session.snap.drives[1].volumes[0].id.clone();
        settle(&mut w, |w| !w.session.busy(&id) && w.session.snap.volume(&id).is_some_and(|v| v.content.filesystem() == Some("exfat")));
        assert_eq!(w.session.snap.volume(&id).unwrap().content.filesystem(), Some("exfat"));
        assert!(w.session.toasts.last().unwrap().text.contains("exFAT"));
    }

    #[test]
    fn smart_not_read_is_read_from_the_tile_and_shows() {
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].id.clone();
        w.act(&mut cx, Act::Row(crate::model::Target::Drive(sea.clone())));
        assert!(w.session.snap.drives[1].health.is_none());
        w.act(&mut cx, Act::SmartUpdate);
        settle(&mut w, |w| w.session.snap.drive(&sea).is_some_and(|d| d.health.is_some()) && !w.session.busy(&sea));
        let d = w.session.snap.drive(&sea).unwrap();
        assert_eq!((d.smart, d.health.as_ref().and_then(|h| h.temperature_c)), (nova_disks::Smart::Read, Some(36.0)));
        assert!(actions::menu(&w.session.snap, d, false)[1].contains(&(MenuItem::Smart, true, "")), "«SMART…» comes alive");
        assert_eq!(w.session.toasts.last().unwrap().text, "SMART «Seagate ST16000NT001-3MC» считан");
    }

    #[test]
    fn the_system_volume_is_refused_whatever_asks() {
        let mut w = window();
        let pv = w.session.snap.drives[0].volumes[2].id.clone();
        w.run(Plan::Run(Op::Format { volume: pv, spec: nova_disks::FormatSpec::new("ext4", "x") }));
        let t = w.session.toasts.last().unwrap();
        assert!(t.failed && t.text.contains("Ubuntu"));
    }

    #[test]
    fn open_and_ask_go_to_files_and_the_assistant() {
        let mut w = window();
        let mut cx = Cx::default();
        w.act(&mut cx, Act::Open);
        w.act(&mut cx, Act::Ask);
        let launched: Vec<String> = cx.requests().iter().filter_map(|r| if let nova_app::Request::Launch(a) = r { Some(a.iter().map(|s| s.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ")) } else { None }).collect();
        assert!(launched[0].ends_with("nova-files --folder /"), "{launched:?}");
        assert!(launched[1].contains("nova-brain --cwd / --ask Что занимает место в /?"), "{launched:?}");
    }

    #[test]
    fn a_field_takes_clicks_and_dictation() {
        let mut w = window();
        let mut cx = Cx::default();
        w.act(&mut cx, Act::Partition);
        assert!(w.type_in("Архив\n"));
        let Some(Sheet::Partition(f)) = &w.sheet else { panic!("the sheet") };
        assert_eq!(f.name.text(), "Архив", "the selected name is typed over");
        assert_eq!(f.focus, FieldId::Name);
    }
}
