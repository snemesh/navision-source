// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre and the command bar alone, as [`build`] lays them out
//! in the scene of the same input ([`Parts::control`], [`Parts::command`]):
//! what a Remote Navision client draws itself, so that they grow, slide
//! and answer the pointer on its own clock with no round trip to the
//! server (`docs/REMOTE.md`). NovaOS itself does not call them.

use super::*;

/// The control centre of `input` alone, with its hits; empty while it is
/// not open.
pub fn build_control(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    alone(input, |c| {
        if let Some(view) = &input.control {
            control_centre(c, view, m);
        }
    })
}

/// The command bar of `input` alone, with its hits; empty while it is not open.
pub fn build_command_bar(input: &ShellInput<'_>, m: &mut dyn Measure) -> Scene {
    alone(input, |c| {
        if let Some(view) = &input.command_bar {
            command_bar(c, view, m);
        }
    })
}

fn alone(input: &ShellInput<'_>, draw: impl FnOnce(&mut Ctx)) -> Scene {
    let mut c = Ctx::new(input);
    draw(&mut c);
    c.finish(Parts::default())
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_system::{Part, Sound, SystemState, Wifi};

    fn system() -> SystemState {
        SystemState {
            wifi: Part::Ready(Wifi { on: true, network: Some("Nova Studio".into()), ..Default::default() }),
            sound: Part::Ready(Sound { volume: 40, output: "Динамики".into(), ..Default::default() }),
            ..SystemState::default()
        }
    }

    #[test]
    fn the_control_centre_alone_is_the_one_in_the_scene() {
        let t = theme();
        let system = system();
        let panel = control_rect(input(&t, &[]).zone, &t.shell);
        let mut motion = ControlMotion::opening(RectF::new(panel.x + 280.0, 8.0, 240.0, 34.0), panel);
        for pose in [None, Some(motion.pose()), Some({ motion.step(0.12); motion.pose() })] {
            let view = ControlView { system: &system, focus: None, night: true, autonomy: 1, screens: 1, ring: None, sliding: None, sheet: None, pose };
            let input = ShellInput { control: Some(view), ..input(&t, &[]) };
            let whole = build(&input, &mut Mono);
            let part = build_control(&input, &mut Mono);
            assert!(!part.prims.is_empty());
            assert_eq!(part.prims[..], whole.prims[whole.parts.control.clone()], "prim for prim, at {pose:?}");
            let hits = |s: &Scene| s.hits.iter().filter(|h| matches!(h.action, Action::CloseControl | Action::Slide(..))).count();
            assert_eq!(hits(&part), hits(&whole), "the same hits");
        }
    }

    #[test]
    fn the_command_bar_alone_is_the_one_in_the_scene() {
        let t = theme();
        let rows = [CommandRow { title: "Терминал".into(), tag: "Приложение".into(), face: CommandFace::App("foot".into()) }];
        let view = CommandBarView { text: "тер", caret: 6, selection: None, rows: &rows, selected: 0, answer: None, pose: None };
        let input = ShellInput { command_bar: Some(view), ..input(&t, &[]) };
        let whole = build(&input, &mut Mono);
        let part = build_command_bar(&input, &mut Mono);
        assert!(!part.prims.is_empty());
        assert_eq!(part.prims[..], whole.prims[whole.parts.command.clone()]);
    }

    #[test]
    fn closed_they_have_an_empty_place_in_the_scene() {
        let t = theme();
        let whole = build(&input(&t, &[]), &mut Mono);
        assert!(whole.parts.control.is_empty() && whole.parts.command.is_empty());
        assert!(whole.parts.control.start > 0, "after the bars, where they would be drawn");
    }
}
