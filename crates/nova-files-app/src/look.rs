// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-files --look`: Quick Look as a window of its own, moved and sized
//! apart from the Files window that started it. The paths to show come on
//! stdin, one a line, and the window closes when stdin ends. Arrows pressed
//! here go back on stdout: the list's cursor moves and the next path comes.
//! Space and Esc close it, as in the list. It opens where it was last left.

use nova_app::{App, Cx, Event, Key as AppKey, Look, Measure, Prim, Waker};
use nova_files::{Entry, FilesApp, Key};
use nova_ipc::{Client, Frame, Message, Request};
use std::{
    ffi::OsString,
    io::{BufRead, Write},
    os::unix::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc::{self, Receiver},
};

/// What the window tells the Files window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    Key(Key),
    Closed,
}

/// A line of stdout for an arrow pressed here.
fn line_of(key: AppKey) -> Option<&'static str> {
    Some(match key {
        AppKey::Left => "left",
        AppKey::Right => "right",
        AppKey::Up => "up",
        AppKey::Down => "down",
        _ => return None,
    })
}

/// The list's key for such a line.
pub fn key_of(line: &str) -> Option<Key> {
    Some(match line {
        "left" => Key::Left,
        "right" => Key::Right,
        "up" => Key::Up,
        "down" => Key::Down,
        _ => return None,
    })
}

/// Where the window's last place is kept.
fn place_file() -> PathBuf {
    nova_paths::xdg::state_home().join("nova-files/quicklook-frame")
}

fn parse_place(text: &str) -> Option<Frame> {
    let mut n = text.split_whitespace().map(|s| s.parse::<f32>().ok().filter(|v| v.is_finite()));
    let frame = Frame { x: n.next()??, y: n.next()??, w: n.next()??, h: n.next()?? };
    (frame.w >= 1.0 && frame.h >= 1.0).then_some(frame)
}

/// This process's window, as the compositor knows it.
fn own_window(client: &mut Client) -> Option<(u64, Frame)> {
    let Message::Windows { windows } = client.request(&Request::Windows).ok()? else { return None };
    let pid = std::process::id();
    windows.into_iter().find(|w| w.pid == Some(pid)).map(|w| (w.id, w.frame))
}

/// Put the window, once it is there, where it was last left.
fn restore_place() {
    let Some(frame) = std::fs::read_to_string(place_file()).ok().and_then(|t| parse_place(&t)) else { return };
    std::thread::spawn(move || {
        let Ok(mut client) = Client::connect() else { return };
        for _ in 0..40 {
            if let Some((id, _)) = own_window(&mut client) {
                let _ = client.act(&Request::SetFrame { id, frame });
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    });
}

fn save_place() {
    let file = place_file();
    let Some((_, f)) = Client::connect().ok().as_mut().and_then(own_window) else { return };
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, format!("{} {} {} {}\n", f.x, f.y, f.w, f.h));
}

/// The paths on `input`, one a line, byte for byte as the Files window
/// writes them (`as_encoded_bytes`): a name need not be UTF-8.
fn paths(input: impl BufRead) -> impl Iterator<Item = PathBuf> {
    input.split(b'\n').map_while(Result::ok).map(|line| PathBuf::from(OsString::from_vec(line)))
}

struct LookWindow {
    /// Reads the previews, as the list's Quick Look does.
    app: FilesApp,
    /// The next path, `None` when stdin has ended.
    lines: Receiver<Option<PathBuf>>,
    entry: Option<Entry>,
}

impl LookWindow {
    fn new(home: &Path, waker: Waker) -> Self {
        let (tx, lines) = mpsc::channel();
        let app = FilesApp::with_waker(home, waker.clone());
        std::thread::spawn(move || {
            for path in paths(std::io::stdin().lock()) {
                let _ = tx.send(Some(path));
                waker();
            }
            let _ = tx.send(None);
            waker();
        });
        LookWindow { app, lines, entry: None }
    }
}

impl App for LookWindow {
    fn title(&self) -> String {
        self.entry.as_ref().map_or_else(|| "Быстрый просмотр".to_owned(), |e| e.name.clone())
    }

    fn draw(&mut self, look: &Look<'_>, m: &mut dyn Measure, out: &mut Vec<Prim>) {
        let Some(e) = self.entry.clone() else { return };
        out.extend(crate::ui::look_body(&mut self.app, &e, look.size, look.theme, look.mode, m));
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        let Event::Key(k) = event else { return };
        match k.key {
            AppKey::Space | AppKey::Escape => cx.close(),
            key => {
                if let Some(line) = line_of(key) {
                    let mut out = std::io::stdout().lock();
                    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
                }
            }
        }
    }

    fn wake(&mut self, cx: &mut Cx) {
        while let Ok(line) = self.lines.try_recv() {
            match line {
                Some(path) => {
                    self.entry = Entry::from_path(&path);
                    cx.redraw();
                }
                None => cx.close(),
            }
        }
        if self.app.pump() {
            cx.redraw();
        }
    }

    fn closing(&mut self, _: &mut Cx) {
        save_place();
    }
}

pub fn run(args: Vec<String>) -> ExitCode {
    let config = nova_app::Config {
        app_id: "nova-files",
        // Every Files window has its own, and none takes a second launch.
        single_instance: false,
        min_size: (320, 240),
        default_size: (720, 560),
        maximized: false,
        fixed: false,
        parent: None,
        strip: None,
    };
    restore_place();
    let code = nova_app::run(config, args, |waker, _| {
        let home = nova_paths::xdg::home();
        Box::new(LookWindow::new(&home, waker))
    });
    ExitCode::from(code.clamp(0, 255) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_go_over_as_lines_and_nothing_else_does() {
        for key in [AppKey::Left, AppKey::Right, AppKey::Up, AppKey::Down] {
            assert!(key_of(line_of(key).unwrap()).is_some());
        }
        assert_eq!(line_of(AppKey::Enter), None);
        assert_eq!(key_of("rm -rf"), None);
    }

    /// A name that is not UTF-8 comes through as it is, and the paths after it too.
    #[test]
    fn paths_that_are_not_utf8_are_read_byte_for_byte() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let odd = PathBuf::from(OsStr::from_bytes(b"/home/u/\xcf\xf0\xe8\xe2\xe5\xf2.txt"));
        let mut wire = odd.as_os_str().as_encoded_bytes().to_vec();
        wire.extend_from_slice(b"\n/home/u/next.txt\n");
        let got: Vec<PathBuf> = paths(std::io::Cursor::new(wire)).collect();
        assert_eq!(got, [odd, PathBuf::from("/home/u/next.txt")]);
    }

    #[test]
    fn a_place_is_read_back_and_a_bad_one_is_not() {
        let f = parse_place("10 20.5 700 500\n").unwrap();
        assert_eq!((f.x, f.y, f.w, f.h), (10.0, 20.5, 700.0, 500.0));
        for bad in ["", "1 2 3", "a b c d", "1 2 0 5", "NaN 2 3 4"] {
            assert!(parse_place(bad).is_none(), "{bad}");
        }
    }
}
