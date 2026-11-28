// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Remote Navision: the desktop of a NovaOS server in a window, drawn here.

/// Where the journal goes: stderr from a terminal, a file from Finder.
mod journal;

use nova_remote_app::app::App;
use nova_remote_app::live::Wake;
use nova_remote_protocol::hello::Attach;
use std::io::IsTerminal;
use std::path::PathBuf;
use tracing_subscriber::util::SubscriberInitExt;
use winit::event_loop::EventLoop;

/// Where the list of servers is kept: the platform's place for an app's
/// settings (`~/Library/Application Support` on a Mac).
fn servers_file() -> PathBuf {
    let base = if cfg!(target_os = "macos") { nova_paths::xdg::home().join("Library/Application Support") } else { nova_paths::xdg::config_home() };
    base.join("Remote Navision").join("servers.json")
}

/// What the command line asks for, all of it for tests on one machine.
#[derive(Default)]
struct Args {
    /// `--attach JSON --host HOST`: connect at once to what `nova-remote
    /// attach` printed, with no SSH.
    direct: Option<(Attach, String)>,
    /// `--shot PATH [--size WxH]`: no window; the session's picture to PATH.
    /// (`--audio-tap` is read before these: [`nova_remote_app::tap`].)
    shot: Option<(PathBuf, (u32, u32))>,
    /// `--shots [--size WxH]`: no window; the session held open, a picture
    /// to each path read on stdin ([`nova_remote_app::shot::many`]).
    shots: Option<(u32, u32)>,
}

fn args() -> Args {
    let mut args = std::env::args().skip(1);
    let (mut attach, mut host, mut shot, mut size, mut shots) = (None, "127.0.0.1".to_owned(), None, (1280, 800), false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--attach" => attach = args.next().and_then(|j| serde_json::from_str::<Attach>(&j).ok()),
            "--host" => host = args.next().unwrap_or(host),
            "--shot" => shot = args.next().map(PathBuf::from),
            "--shots" => shots = true,
            "--size" => {
                let v = args.next().unwrap_or_default();
                if let Some((w, h)) = v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) {
                    size = (w, h);
                }
            }
            _ => {}
        }
    }
    Args { direct: attach.map(|a| (a, host)), shot: shot.map(|p| (p, size)), shots: shots.then_some(size) }
}

/// The fonts the app carries (`Remote Navision.app/Contents/Resources/fonts`):
/// NovaOS's Inter and JetBrains Mono, which a Mac does not have.
fn bundle_fonts() {
    let Some(dir) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("../Resources/fonts"))) else { return };
    if dir.is_dir() {
        nova_raster::text::preload::add_dir(dir);
    }
}

fn main() {
    nova_panic::install_default();
    let place = journal::place(std::io::stderr().is_terminal(), &nova_paths::xdg::home());
    if let Err(why) = journal::subscriber(&place, std::env::var("RUST_LOG").ok().as_deref()).try_init() {
        eprintln!("Remote Navision: no journal ({place:?}): {why}");
    }
    bundle_fonts();
    let argv: Vec<String> = std::env::args().collect();
    match nova_remote_app::tap::parse(argv.get(1..).unwrap_or_default()) {
        Ok(None) => {}
        Ok(Some(tap)) => match nova_remote_app::tap::run(tap) {
            Ok(json) => return println!("{json}"),
            Err(why) => {
                eprintln!("Remote Navision: no sound: {why}");
                std::process::exit(1);
            }
        },
        Err(why) => {
            eprintln!("Remote Navision: {why}");
            std::process::exit(1);
        }
    }
    let args = args();
    // The first H.264 session takes seconds to open: opened here, off the window's way.
    if let Err(why) = std::thread::Builder::new().name("h264-warm".into()).spawn(nova_remote_app::h264::warm) {
        tracing::debug!(%why, "remote: no thread to warm VideoToolbox");
    }
    if let (Some(size), Some((attach, host))) = (args.shots, args.direct.clone()) {
        if let Err(why) = nova_remote_app::shot::many(attach, host, size) {
            eprintln!("Remote Navision: no pictures: {why}");
            std::process::exit(1);
        }
        return;
    }
    if let (Some((path, size)), Some((attach, host))) = (args.shot, args.direct.clone()) {
        match nova_remote_app::shot::run(attach, host, size, &path) {
            Ok(json) => println!("{json}"),
            Err(why) => {
                eprintln!("Remote Navision: no picture: {why}");
                std::process::exit(1);
            }
        }
        return;
    }
    let event_loop = match EventLoop::<Wake>::with_user_event().build() {
        Ok(el) => el,
        Err(err) => {
            eprintln!("Remote Navision: no event loop: {err}");
            std::process::exit(1);
        }
    };
    let mut app = App::new(event_loop.create_proxy(), servers_file(), args.direct);
    if let Err(err) = event_loop.run_app(&mut app) {
        eprintln!("Remote Navision: {err}");
        std::process::exit(1);
    }
}
