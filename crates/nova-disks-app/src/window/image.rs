// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window does for disk images: the sheets the menu opens, the
//! desktop's chooser asked for a file, the file worker's answers taken
//! into the sheet, and a newly attached image chosen once it shows.

use super::DisksWindow;
use crate::files::{Answer, Pick};
use crate::model::actions::MenuItem;
use crate::model::Target;
use crate::sheet::image::Kind;
use crate::sheet::{ImageSheet, Plan, Sheet};
use nova_disks::{Drive, ImageOp, Op};

impl DisksWindow {
    /// A menu item about images, for `drive`.
    pub(super) fn image_item(&mut self, item: MenuItem, drive: &Drive) {
        let snap = self.session.snap.clone();
        let part = self.chosen().part;
        let sheet = match (item, part.as_ref()) {
            (MenuItem::MakeImage, _) => ImageSheet::create(&snap, drive, None),
            (MenuItem::Restore, _) => ImageSheet::restore(&snap, drive, None),
            (MenuItem::PartImage, Some(p)) => ImageSheet::create(&snap, drive, Some(p)),
            (MenuItem::PartRestore, Some(p)) => ImageSheet::restore(&snap, drive, Some(p)),
            (MenuItem::Detach, _) => return self.run(Plan::Run(Op::Image(ImageOp::Detach { device: drive.id.clone() }))),
            _ => return,
        };
        self.open_sheet(Sheet::Image(sheet));
    }

    /// «Выбрать…»: the desktop's chooser, starting where the field points.
    pub(super) fn pick_file(&mut self) {
        let Some(Sheet::Image(s)) = self.live_sheet() else { return };
        let file = s.file();
        let (folder, name) = match file.rfind('/') {
            Some(i) => (file[..i.max(1)].to_string(), file[i + 1..].to_string()),
            None => (s.home.clone(), file.clone()),
        };
        let how = match s.kind {
            Kind::Create(_) => Pick::Save { folder, name },
            Kind::Restore(_) | Kind::Attach => Pick::Open { folder },
        };
        self.files.pick(how);
    }

    /// Takes in the file worker's answers and follows an attached image to
    /// its row; whether anything changed.
    pub(super) fn file_answers(&mut self) -> bool {
        let answers = self.files.take();
        let mut changed = !answers.is_empty();
        for a in answers {
            match a {
                Answer::Checked(path, info) => {
                    let Some(Sheet::Image(s)) = self.live_sheet() else { continue };
                    let step = s.checked(&path, &info);
                    self.step(step);
                }
                Answer::Picked(Some(file)) => {
                    if let Some(Sheet::Image(s)) = self.live_sheet() {
                        s.set_file(&file);
                    }
                }
                Answer::Picked(None) => {}
                Answer::NoChooser(why) => {
                    tracing::warn!(%why, "no file chooser");
                    self.say("Окно выбора файлов недоступно: впишите путь в поле");
                }
                Answer::Tabs(tabs) => self.tabs_in(tabs),
            }
        }
        if let Some(id) = self.session.attached.clone() {
            if self.session.images.iter().any(|d| d.id == id) {
                self.session.attached = None;
                self.sel.choose(Target::Image(id));
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::act::tests::{settle, window};
    use crate::model::actions::MenuItem;
    use crate::model::Target;
    use crate::sheet::image::Stage;
    use crate::sheet::Sheet;
    use crate::ui::Act;
    use nova_app::Cx;

    #[test]
    fn an_image_of_the_seagate_is_made_and_a_file_attached() {
        let mut w = window();
        let mut cx = Cx::default();
        let sea = w.session.snap.drives[1].clone();
        w.act(&mut cx, Act::Row(Target::Drive(sea.id.clone())));
        w.act(&mut cx, Act::Menu(MenuItem::MakeImage));
        let Some(Sheet::Image(s)) = &w.sheet else { panic!("the sheet") };
        assert!(s.path.text().starts_with("~/Образы/Seagate-ST16000NT001-3MC-"), "named as the window names it: {}", s.path.text());
        // Somewhere of our own, so the check finds no file and room.
        let dir = std::env::temp_dir().join(format!("nova-disks-window-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sea.img").display().to_string();
        if let Some(Sheet::Image(s)) = w.live_sheet() {
            s.set_file(&file);
        }
        w.act(&mut cx, Act::SheetNext);
        settle(&mut w, |w| matches!(&w.sheet, Some(Sheet::Image(s)) if s.warned));
        let Some(Sheet::Image(s)) = &w.sheet else { panic!() };
        assert!(s.problem.as_deref().unwrap().starts_with("Там свободно"), "3 TB of data do not fit here");
        w.act(&mut cx, Act::SheetNext);
        settle(&mut w, |w| !w.sheet_open);
        assert!(!w.sheet_open, "the second press makes it anyway");
        settle(&mut w, |w| w.session.toasts.last().is_some_and(|t| t.text.contains("сохранён")));
        assert!(w.session.toasts.last().unwrap().text.contains("sea.img"));
        // The fake remembers it: attach it, and its row is chosen.
        w.act(&mut cx, Act::Attach);
        if let Some(Sheet::Image(s)) = w.live_sheet() {
            s.set_file(&file);
        }
        // The fake knows the image, the disk does not: no real file, so
        // the check would refuse it; run the attach as the sheet would.
        w.run(crate::sheet::Plan::Run(nova_disks::Op::Image(nova_disks::ImageOp::Attach { file: file.clone(), read_only: true })));
        w.close_sheet();
        settle(&mut w, |w| matches!(&w.sel.target, Some(Target::Image(_))));
        assert!(matches!(&w.sel.target, Some(Target::Image(_))), "the new image is chosen");
        assert_eq!(w.session.images[0].model, "sea.img");
        // Detach it from its menu.
        w.act(&mut cx, Act::Menu(MenuItem::Detach));
        settle(&mut w, |w| w.session.images.is_empty());
        assert!(w.session.images.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_restore_asks_before_erasing() {
        let mut w = window();
        let mut cx = Cx::default();
        let dir = std::env::temp_dir().join(format!("nova-disks-restore-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("small.img");
        std::fs::write(&img, vec![0u8; 4096]).unwrap();
        let sdb = w.session.snap.drives[2].id.clone();
        w.act(&mut cx, Act::Row(Target::Drive(sdb)));
        w.act(&mut cx, Act::Menu(MenuItem::Restore));
        if let Some(Sheet::Image(s)) = w.live_sheet() {
            s.set_file(&img.display().to_string());
        }
        w.act(&mut cx, Act::SheetNext);
        settle(&mut w, |w| matches!(&w.sheet, Some(Sheet::Image(s)) if s.stage == Stage::Confirm));
        let Some(Sheet::Image(s)) = &w.sheet else { panic!() };
        assert_eq!(s.stage, Stage::Confirm);
        assert!(s.rest().is_some(), "a small image leaves the rest");
        w.act(&mut cx, Act::SheetNext);
        assert!(!w.sheet_open);
        settle(&mut w, |w| w.session.toasts.last().is_some_and(|t| t.text.contains("восстановлен")));
        assert!(w.session.toasts.last().unwrap().text.contains("small.img"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
