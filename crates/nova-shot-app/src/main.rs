// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-shot FILE.png`: NovaOS's screenshot markup editor, as macOS's
//! Markup is: arrows, ovals, boxes, lines, the highlighter, text, numbered
//! steps, blur and a crop over the picture, then «Готово» writes the file
//! and puts it on the clipboard. A click on the thumbnail a screenshot
//! leaves in the corner opens it, «Разметка» in the viewer (`nova-view`)
//! any picture: one that is not a PNG stays as it was, the marks go to
//! `name (пометки).png` beside it.
//!
//! A Wayland client of its own (`nova-app`), so the desktop never waits
//! for it; the model is `nova-shot`, free of the window.

mod ai;
mod arrow_menu;
mod card;
mod checker;
mod claim;
mod flow;
mod handoff;
mod keys;
mod layers;
mod menu;
mod ocr;
mod overflow;
#[cfg(test)]
mod prints;
mod original;
mod prompts;
mod save;
mod sheet;
mod strip;
mod style_menu;
mod text_menu;
mod tips;
mod ui;
mod view;
mod wells;
mod window;
mod zoom;

use std::{ffi::OsString, path::PathBuf, process::ExitCode};

const USAGE: &str = "nova-shot FILE.png [--ai] [--ai-arrow X1,Y1,X2,Y2]... [--chat ID]
  --ai         open with the AI arrow as the tool (the thumbnail's ✦)
  --ai-arrow   open with an AI arrow from (X1, Y1) to (X2, Y2), picture pixels,
               and ask the AI about it at once (scripts, System Brain's agents)
  --chat       the Помощник chat the picture is of: «Передать Помощнику» goes there";

fn main() -> ExitCode {
    nova_panic::install_default();
    nova_log::init(nova_log::APP, "info,smithay=warn");
    // As they are: a picture's name need not be UTF-8.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let Args { path, arrows, ai, chat } = match parse(&args) {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("{err}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let image = match nova_shot::image::load(&path) {
        Ok(image) => image,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(1);
        }
    };
    let size = (image.width, image.height);
    let config = nova_app::Config {
        app_id: "nova-shot",
        single_instance: false,
        min_size: view::MIN_SIZE,
        default_size: view::window_size(size),
        // A screenshot of a whole screen wants the room to mark it up.
        maximized: view::opens_maximized(size),
        fixed: false,
        parent: None,
        // The toolbar is the title bar, as in Preview.
        strip: Some(strip::STRIP),
    };
    let args = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let code = nova_app::run(config, args, move |waker, _| {
        let mut w = window::ShotWindow::with(path, Ok(image), waker);
        if ai {
            w.pick_tool(nova_shot::ToolKind::AiArrow);
        }
        w.draw_ai_arrows(&arrows);
        if chat.is_some() {
            w.handoff = handoff::Handoff::new(std::sync::Arc::new(handoff::Compositor { session: chat }));
        }
        Box::new(w)
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}

/// An arrow from the command line: (from, to) in picture pixels.
type Arrow = ((f32, f32), (f32, f32));

/// What a launch asks for: the picture, the AI arrows to open it with,
/// whether the AI arrow is the tool, and the chat it came from.
#[derive(Debug, PartialEq)]
struct Args {
    path: PathBuf,
    arrows: Vec<Arrow>,
    ai: bool,
    chat: Option<u64>,
}

fn parse(args: &[OsString]) -> Result<Args, String> {
    let mut path = None;
    let mut arrows = Vec::new();
    let (mut ai, mut chat) = (false, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        // An option is text; anything else is the picture's name, byte for byte.
        let Some(text) = a.to_str() else {
            if path.is_some() {
                return Err(format!("one picture at a time: {}", a.to_string_lossy()));
            }
            path = Some(PathBuf::from(a));
            continue;
        };
        match text {
            "--ai" => ai = true,
            "--chat" => {
                let v = it.next().ok_or("--chat needs a chat's number")?.to_string_lossy();
                chat = Some(v.parse::<u64>().map_err(|_| format!("--chat {v}: a chat's number"))?);
            }
            "--ai-arrow" => {
                let v = it.next().ok_or("--ai-arrow needs X1,Y1,X2,Y2")?.to_string_lossy();
                let n: Vec<f32> = v.split(',').map(|x| x.trim().parse::<f32>()).collect::<Result<_, _>>().map_err(|_| format!("--ai-arrow {v}: four numbers"))?;
                let [x1, y1, x2, y2] = n[..] else { return Err(format!("--ai-arrow {v}: four numbers")) };
                arrows.push(((x1, y1), (x2, y2)));
            }
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            other if path.is_none() => path = Some(PathBuf::from(other)),
            other => return Err(format!("one picture at a time: {other}")),
        }
    }
    Ok(Args { path: path.ok_or("which picture?")?, arrows, ai, chat })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_is_not_utf8_is_the_picture_as_it_is() {
        use std::os::unix::ffi::OsStringExt;
        let name = OsString::from_vec(b"/tmp/caf\xe9.png".to_vec());
        let parsed = parse(&[OsString::from("--ai"), name.clone()]).unwrap();
        assert_eq!(parsed.path.as_os_str(), name, "byte for byte");
        assert!(parsed.ai, "options beside it still count");
        assert!(parse(&[name.clone(), name]).is_err(), "one picture at a time");
    }

    #[test]
    fn arguments_name_the_picture_and_its_ai_arrows() {
        let args = |a: &[&str]| parse(&a.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(args(&["a.png"]).unwrap(), Args { path: PathBuf::from("a.png"), arrows: vec![], ai: false, chat: None });
        assert!(args(&["--ai", "a.png"]).unwrap().ai);
        assert_eq!(args(&["a.png", "--ai-arrow", "10,20,30,40"]).unwrap().arrows, vec![((10.0, 20.0), (30.0, 40.0))]);
        assert_eq!(args(&["--chat", "12", "a.png"]).unwrap().chat, Some(12), "Помощник's chat it came from");
        assert!(args(&["--chat", "x", "a.png"]).is_err());
        assert!(args(&["a.png", "--ai-arrow", "1,2,3"]).is_err());
        assert!(args(&["a.png", "b.png"]).is_err());
        assert!(args(&[]).is_err());
    }
}
