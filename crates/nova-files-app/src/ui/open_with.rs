// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Открывать в программе» in «Свойства», as Finder's Get Info has it:
//! the program the file opens with on a pop-up button, its type's
//! programs under it while it is open (a tick at the current one), and
//! «Для всех файлов этого типа» when this file opens otherwise than its
//! type — or a line saying every such file opens the same.

use super::{FileAction, F};
use nova_anim::RectF;
use nova_app::Measure;
use nova_files::Props;
use nova_paint::Icon;

const POPUP: f32 = 30.0;
const ROW: f32 = 26.0;
const NOTE: f32 = 22.0;
/// The type of a file nothing more is known of.
const UNKNOWN: &str = "application/octet-stream";

/// How tall the section's body is (under its heading).
pub(super) fn height(p: &Props) -> f32 {
    let Some(w) = p.open_with.as_ref().filter(|w| !w.programs.is_empty()) else { return NOTE + 6.0 };
    let list = if p.programs_open { w.programs.len() as f32 * ROW + 8.0 } else { 0.0 };
    4.0 + POPUP + 6.0 + list + NOTE + 8.0
}

/// The section's body at `y`, between `x` and `x + w`.
pub(super) fn body(f: &mut F, p: &Props, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) {
    let small = f.ts(11.5, 400, f.text2());
    let value = f.ts(12.5, 500, f.text1());
    // Nothing to choose from: say why, not an empty pop-up.
    let none = match &p.open_with {
        None if p.open_with_read => Some("Тип файла не распознан".to_owned()),
        None => Some("Ищу программы…".to_owned()),
        Some(o) if o.programs.is_empty() && o.mime == UNKNOWN => Some("Тип файла не распознан".to_owned()),
        Some(o) if o.programs.is_empty() => Some(format!("Нет программ для файлов {}", o.mime)),
        Some(_) => None,
    };
    if let Some(note) = none {
        f.line(x + 24.0, y, NOTE, m.ellipsize(&note, w - 32.0, &small), small);
        return;
    }
    let Some(with) = &p.open_with else { return };
    let current = with.current();
    let pop = RectF::new(x + 24.0, y + 4.0, w - 32.0, POPUP);
    f.field_glass("ow-pop", pop, 9.0, p.programs_open);
    let shown = current.map(|id| with.name_of(id)).unwrap_or_else(|| "Не выбрана".into());
    f.line(pop.x + 12.0, pop.y, POPUP, m.ellipsize(&shown, pop.w - 40.0, &value), value);
    f.icon(RectF::new(pop.x + pop.w - 22.0, pop.y + (POPUP - 12.0) / 2.0, 12.0, 12.0), if p.programs_open { Icon::ChevronUp } else { Icon::ChevronDown }, f.text2());
    f.hit(pop, FileAction::Programs);
    let mut ry = pop.y + POPUP + 6.0;
    if p.programs_open {
        let list = RectF::new(pop.x, ry, pop.w, with.programs.len() as f32 * ROW + 8.0);
        f.well("ow-list", list, 10.0);
        for (i, h) in with.programs.iter().enumerate() {
            let row = RectF::new(list.x + 4.0, list.y + 4.0 + i as f32 * ROW, list.w - 8.0, ROW);
            f.lit("ow-row", row, 7.0);
            if current == Some(h.id.as_str()) {
                f.icon(RectF::new(row.x + 8.0, row.y + (ROW - 12.0) / 2.0, 12.0, 12.0), Icon::Check, f.accent[1]);
            }
            f.line(row.x + 28.0, row.y, ROW, m.ellipsize(&h.name, row.w - 36.0, &value), value);
            f.hit(row, FileAction::Program(i));
        }
        ry += list.h + 6.0;
    }
    if with.differs() {
        let link = f.ts(12.0, 600, f.accent[1]);
        let text = "Для всех файлов этого типа";
        let tw = m.text_width(text, &link);
        f.line(x + 24.0, ry, NOTE, text, link);
        f.hit(RectF::new(x + 20.0, ry, tw + 8.0, NOTE), FileAction::ProgramForAll);
    } else if with.mime == UNKNOWN {
        // Programs that take any bytes, but the type itself is not known.
        f.line(x + 24.0, ry, NOTE, "Тип файла не распознан", small);
    } else {
        let note = format!("Так открываются все файлы {}", with.mime);
        f.line(x + 24.0, ry, NOTE, m.ellipsize(&note, w - 32.0, &small), small);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{body as frame, texts};
    use super::*;
    use nova_files::{ops::OpenWith, FilesApp};
    use nova_launch::assoc::Handler;
    use std::fs;

    #[test]
    fn the_programs_pop_up_and_one_is_chosen() {
        let d = std::env::temp_dir().join(format!("nova-files-ui-openwith-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("photo.png"), "x").unwrap();
        let mut app = FilesApp::new(&d);
        app.wait_idle();
        app.panes[0].select_only(0);
        app.open_props();
        app.wait_idle();
        // Looked for, and the type is not known: said so, not searched for ever.
        app.set_open_with(None);
        assert!(texts(&frame(&mut app).prims).contains(&"Тип файла не распознан"));
        // Read as the type of any bytes, with nothing to open it: unknown too.
        app.set_open_with(Some(OpenWith { mime: "application/octet-stream".into(), programs: vec![], default: None, own: None }));
        assert!(texts(&frame(&mut app).prims).contains(&"Тип файла не распознан"));
        app.set_open_with(Some(OpenWith { mime: "font/ttf".into(), programs: vec![], default: None, own: None }));
        let t = frame(&mut app);
        assert!(texts(&t.prims).contains(&"Нет программ для файлов font/ttf"), "no empty pop-up");
        assert!(!t.hits.iter().any(|h| h.action == FileAction::Programs));
        let hex = Handler { id: "hex.desktop".into(), name: "Hex".into() };
        app.set_open_with(Some(OpenWith { mime: "application/octet-stream".into(), programs: vec![hex], default: None, own: None }));
        let t = texts(&frame(&mut app).prims).join("|");
        assert!(t.contains("Тип файла не распознан") && !t.contains("Так открываются все файлы"), "{t}");
        let h = |id: &str, name: &str| Handler { id: id.into(), name: name.into() };
        // What the read pool would find (it asks xdg-mime, which a test machine may lack).
        app.set_open_with(Some(OpenWith { mime: "image/png".into(), programs: vec![h("gimp.desktop", "GIMP"), h("nova-view.desktop", "Просмотр")], default: Some("nova-view.desktop".into()), own: None }));
        let b = frame(&mut app);
        let t = texts(&b.prims);
        assert!(t.contains(&"Открывать в программе") && t.contains(&"Просмотр") && t.contains(&"Так открываются все файлы image/png"), "{t:?}");
        assert!(!t.contains(&"GIMP"), "the list is closed");
        app.toggle_programs();
        let b = frame(&mut app);
        assert!(texts(&b.prims).contains(&"GIMP"));
        assert!(b.hits.iter().any(|h| h.action == FileAction::Program(0)));
        let mut w = app.props().unwrap().open_with.clone().unwrap();
        w.own = Some("gimp.desktop".into());
        app.set_open_with(Some(w));
        let b = frame(&mut app);
        assert!(texts(&b.prims).contains(&"Для всех файлов этого типа"), "this file opens otherwise");
        assert!(b.hits.iter().any(|h| h.action == FileAction::ProgramForAll));
        fs::remove_dir_all(d).unwrap();
    }
}
