// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::draft::DraftView;
use crate::select::Selection;
use crate::ui::{brain_body, BrainAction, Body, FieldSpots, Marks, ProjectAction, TranscriptRows};
use nova_app::Measure;
use nova_brain::project::{Form, Project};
use nova_brain::{Autonomy, BrainApp, NewChat, Provider};
use nova_paint::TextStyle;
use nova_theme::{Mode, Theme};

struct Mono;
impl Measure for Mono {
    fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
        text.chars().count() as f32 * style.size * 0.55
    }
}

fn app(name: &str) -> BrainApp {
    let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
    BrainApp::new(format!("/nonexistent/nova-brain-project-ui-{name}.sock").into(), chat, std::sync::Arc::new(|| {}))
}

fn frame(a: &mut BrainApp, size: (f32, f32), mode: Mode) -> Body {
    let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
    let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
    let marks = Marks { selection: &mut sel, draft: &mut draft, copied: None, form: &mut spots, rows: &mut rows, drop: false, pressed: &[], thumbs: None, rich: None, hover: None, pulse: 0.0, tip: None, strip: None, keyed: None, read: Default::default() };
    brain_body(a, marks, size, &theme, mode, true, &mut Mono)
}

fn hit(body: &Body, action: ProjectAction) -> Option<nova_anim::RectF> {
    body.hits.iter().find(|h| h.action == BrainAction::Project(action.clone())).map(|h| h.rect)
}

#[test]
fn a_short_window_scrolls_the_page_and_no_further_than_its_end() {
    let mut a = app("scroll");
    let base = Project { id: "p1".into(), name: "Веб".into(), folders: (0..6).map(|i| format!("/srv/web{i}")).collect(), instructions: "строка\n".repeat(20), ..Project::default() };
    a.edit_project("p1");
    a.projects.form = Some(Form::new(base));
    a.projects.status = None;
    let body = frame(&mut a, (1100.0, 520.0), Mode::Light);
    let delete = hit(&body, ProjectAction::Delete);
    assert!(delete.is_none(), "below the window: cut away, not pressable");
    assert!(hit(&body, ProjectAction::RemoveFolder(0)).is_some());
    a.projects.scroll = 10_000.0;
    let body = frame(&mut a, (1100.0, 520.0), Mode::Dark);
    let delete = hit(&body, ProjectAction::Delete).expect("scrolled to the end");
    assert!(delete.y + delete.h <= 520.0 && a.projects.scroll < 10_000.0, "the scroll stops at the end: {}", a.projects.scroll);
}

#[test]
fn a_new_project_has_no_delete_and_asks_before_deleting_one_kept() {
    let mut a = app("delete");
    a.new_project(None);
    let body = frame(&mut a, (1100.0, 900.0), Mode::Light);
    assert!(hit(&body, ProjectAction::Delete).is_none() && hit(&body, ProjectAction::Save).is_some());
    a.projects.form = Some(Form::new(Project { id: "p1".into(), name: "Веб".into(), folders: vec!["/srv".into()], ..Project::default() }));
    a.projects.confirm = true;
    let body = frame(&mut a, (1100.0, 1100.0), Mode::Light);
    assert!(hit(&body, ProjectAction::Keep).is_some() && hit(&body, ProjectAction::Delete).is_some(), "«Оставить» and «Удалить»");
}

#[test]
fn the_archive_card_has_its_command_and_its_switch() {
    let mut a = app("archive");
    let mut base = Project { id: "p1".into(), name: "Веб".into(), folders: vec!["/srv".into()], ..Project::default() };
    base.archive.command = "cargo clean".into();
    a.edit_project("p1");
    a.projects.form = Some(Form::new(base));
    a.projects.status = None;
    let body = frame(&mut a, (1100.0, 1100.0), Mode::Dark);
    let texts: Vec<&str> = body.prims.iter().filter_map(|p| if let nova_paint::Prim::Text { text, .. } = p { Some(text.as_str()) } else { None }).collect();
    assert!(texts.contains(&"При архиве чата") && texts.contains(&"cargo clean"), "{texts:?}");
    let switch = hit(&body, ProjectAction::RemovePushed).expect("the switch");
    let field = hit(&body, ProjectAction::Field(nova_brain::project::Field::OnArchive)).expect("the command's field");
    assert!(field.y < switch.y && switch.y + switch.h < hit(&body, ProjectAction::Delete).unwrap().y, "the command, the switch, then «Удалить проект…»");
}
