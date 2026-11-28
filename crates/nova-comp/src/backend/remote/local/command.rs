// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The command bar as a part the client draws itself
//! (`nova_remote_protocol::scene::local::command`): where it is in the
//! scene (an empty place while it is closed, so the client knows where to
//! draw it on its way out) and what it shows, owned, with the icons of its
//! programs as the model's pictures (named by their hash in `parts`).
//! Ended, or open on another screen, it is [`CommandModel::ended`].

use super::port::{CommandNow, Shell};
use super::PartNow;
use nova_anim::RectF;
use nova_core::OutputId;
use nova_paint::Bitmap;
use nova_remote_protocol::scene::local::command::{Answer, Ask, AskFocus, AskOption, BarState, CommandModel, Face, Phase, Row, Step};
use nova_remote_protocol::scene::local::Model;
use nova_shell_ui::{AnswerPhase, AnswerView, CommandFace, Scene};

/// The command bar of `output`'s `scene`: always a slot, ended or open.
pub(super) fn gather(shell: &dyn Shell, output: OutputId, scene: &Scene) -> Option<PartNow> {
    let span = scene.parts.command.clone();
    let (screen, zone) = shell.place(output);
    let (model, pictures) = model(&shell.command(output), screen, zone);
    Some(PartNow { span, model: Model::Command(Box::new(model)), pictures })
}

/// What the bar shows, owned, on `screen` with the shell laid out in
/// `zone` (both in the layout's points), and its programs' icons in the
/// order of the model's picture slots.
fn model(now: &CommandNow, screen: RectF, zone: RectF) -> (CommandModel, Vec<Option<Bitmap>>) {
    let Some((view, keys)) = &now.open else {
        return (CommandModel::ended(if now.launched { BarState::Launched } else { BarState::Closed }), Vec::new());
    };
    let mut pictures = Vec::new();
    let rows = keys.iter().zip(view.rows).map(|(&key, r)| Row { key, title: r.title.clone(), tag: r.tag.clone(), face: face(&r.face, &mut pictures) });
    let model = CommandModel {
        state: BarState::Open,
        zone: RectF::new(zone.x - screen.x, zone.y - screen.y, zone.w, zone.h),
        screen: (screen.w, screen.h),
        pill: now.pill,
        motion: now.motion,
        text: view.text.to_owned(),
        caret: view.caret as u32,
        selection: view.selection.map(|(a, b)| (a as u32, b as u32)),
        rows: rows.collect(),
        selected: view.selected as u32,
        answer: view.answer.as_ref().map(answer),
    };
    (model, pictures)
}

/// A row's face; a program's icon goes to `pictures`, in the order of the
/// model's picture slots, named by its hash later (`parts`).
fn face(face: &CommandFace, pictures: &mut Vec<Option<Bitmap>>) -> Face {
    match face {
        CommandFace::App(id) => Face::App(id.clone()),
        CommandFace::Program { icon, app_id } => {
            pictures.push(icon.clone());
            Face::Program { icon: None, app_id: app_id.clone() }
        }
        CommandFace::Section(i) => Face::Section(*i as u32),
        CommandFace::Glyph(icon) => Face::Glyph(*icon),
        CommandFace::Nova => Face::Nova,
    }
}

fn answer(a: &AnswerView) -> Answer {
    Answer {
        text: a.text.to_owned(),
        steps: a.steps.iter().map(|s| Step { icon: s.icon, summary: s.summary.clone(), ok: s.ok }).collect(),
        approval: a.approval.map(str::to_owned),
        command: a.command,
        focus: a.focus as u32,
        phase: match a.phase {
            AnswerPhase::Asking => Phase::Asking,
            AnswerPhase::Working => Phase::Working,
            AnswerPhase::Done => Phase::Done,
            AnswerPhase::Failed(why) => Phase::Failed(why.to_owned()),
        },
        question: a.question.as_ref().map(|q| Ask {
            header: q.header.to_owned(),
            text: q.text.to_owned(),
            options: q.options.iter().map(|o| AskOption { label: o.label.clone(), description: o.description.clone(), picked: o.picked }).collect(),
            multi: q.multi,
            at: q.at as u32,
            of: q.of as u32,
            focus: match q.focus {
                nova_shell_ui::AskFocus::Option(i) => AskFocus::Option(i as u32),
                nova_shell_ui::AskFocus::Reply => AskFocus::Reply,
                nova_shell_ui::AskFocus::Deny => AskFocus::Deny,
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::Icon;
    use nova_shell_ui::{CommandBarView, CommandRow};

    #[test]
    fn the_bar_goes_with_its_keys_and_its_programs_icons_in_order() {
        let icon = Bitmap::new(1, 1, vec![7, 7, 7, 7]);
        let rows = [
            CommandRow { title: "Телеграм".into(), tag: "Приложение".into(), face: CommandFace::Program { icon: Some(icon.clone()), app_id: "t".into() } },
            CommandRow { title: "Сетка".into(), tag: String::new(), face: CommandFace::Glyph(Icon::Grid) },
            CommandRow { title: "Без значка".into(), tag: String::new(), face: CommandFace::Program { icon: None, app_id: "x".into() } },
        ];
        let view = CommandBarView { text: "те", caret: 4, selection: Some((0, 2)), rows: &rows, selected: 1, answer: None, pose: None };
        let pill = RectF::new(500.0, 8.0, 280.0, 34.0);
        let now = CommandNow { open: Some((view, vec![4, 9, 2])), pill, motion: true, launched: false };
        let (m, pictures) = model(&now, RectF::new(0.0, 0.0, 1280.0, 800.0), RectF::new(0.0, 0.0, 1280.0, 800.0));
        assert_eq!(m.state, BarState::Open);
        assert_eq!(m.rows.iter().map(|r| r.key).collect::<Vec<_>>(), [4, 9, 2]);
        assert_eq!((m.text.as_str(), m.caret, m.selection, m.selected, m.pill), ("те", 4, Some((0, 2)), 1, pill));
        assert_eq!(pictures, vec![Some(icon), None], "one per program row, in order");
        let mut wire = m.clone();
        assert_eq!(wire.pictures_mut().len(), pictures.len(), "as many as the model has slots for");
        let ended = CommandNow { open: None, pill, motion: true, launched: true };
        assert_eq!(model(&ended, RectF::new(0.0, 0.0, 1.0, 1.0), RectF::new(0.0, 0.0, 1.0, 1.0)).0, CommandModel::ended(BarState::Launched));
    }
}
