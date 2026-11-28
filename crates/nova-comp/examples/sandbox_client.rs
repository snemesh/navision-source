// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A sandboxed client, made the way Flatpak makes one
//! (wp-security-context-v1): it opens a listening socket, hands it to the
//! compositor with a close fd, connects through it and prints the globals
//! it sees there next to those of its plain connection. Then it closes the
//! close fd and checks that the compositor stopped listening while the
//! sandboxed connection lives on, and tries to bind the security-context
//! manager from inside. With `--bad` it also hands the compositor sockets
//! that cannot accept. With `--list` it only prints the globals of its
//! connection (`WAYLAND_DISPLAY`, the agents' socket path for one) and
//! ends. Not shipped with NovaOS:
//!
//! ```text
//! cargo build --release --example sandbox_client
//! sandbox_client [--bad | --list]
//! ```
//!
//! Prints `plain: …`, `sandboxed: …` (interface names), `listener
//! closed|still open`, `sandboxed client still connected`, `nested bind
//! refused|allowed` and, with `--bad`, `alive after bad listeners`, for
//! `scripts/check-shell-protocols` to read.

use std::{
    io::Write,
    os::{
        fd::AsFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::Path,
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalList, GlobalListContents},
    protocol::wl_registry::WlRegistry,
    Connection, Dispatch, EventQueue, QueueHandle,
};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1::WpSecurityContextManagerV1, wp_security_context_v1::WpSecurityContextV1,
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const MANAGER: &str = "wp_security_context_manager_v1";

struct App;

impl Dispatch<WlRegistry, GlobalListContents> for App {
    fn event(_: &mut Self, _: &WlRegistry, _: wayland_client::protocol::wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
delegate_noop!(App: ignore WpSecurityContextManagerV1);
delegate_noop!(App: ignore WpSecurityContextV1);

fn main() -> Res<()> {
    let bad = std::env::args().skip(1).any(|a| a == "--bad");
    let list = std::env::args().skip(1).any(|a| a == "--list");
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    say(&format!("plain: {}", names(&globals)));
    if list {
        return Ok(());
    }
    let manager: WpSecurityContextManagerV1 = globals.bind(&qh, 1..=1, ())?;

    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("no XDG_RUNTIME_DIR")?;
    let path = Path::new(&runtime).join(format!("sandbox-client-{}", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    // The compositor stops listening when the other end closes.
    let (close_theirs, close_ours) = UnixStream::pair()?;
    let context = manager.create_listener(listener.as_fd(), close_theirs.as_fd(), &qh, ());
    context.set_sandbox_engine("org.novaos.check".into());
    context.set_app_id("org.novaos.SandboxClient".into());
    context.set_instance_id(std::process::id().to_string());
    context.commit();
    queue.roundtrip(&mut App)?;
    // Only the compositor holds the listener now, as with Flatpak.
    drop((listener, close_theirs));

    let sandboxed = Connection::from_socket(UnixStream::connect(&path)?)?;
    let (inside, mut inside_queue) = registry_queue_init::<App>(&sandboxed)?;
    say(&format!("sandboxed: {}", names(&inside)));

    drop(close_ours);
    say(if refused_within(&path, Duration::from_secs(2)) { "listener closed" } else { "listener still open" });
    let _ = std::fs::remove_file(&path);
    inside_queue.roundtrip(&mut App).map_err(|e| format!("sandboxed connection lost: {e}"))?;
    say("sandboxed client still connected");
    // Last: the refusal is a protocol error that ends the sandboxed connection.
    nested_bind(&globals, &inside, &mut inside_queue);

    if bad {
        bad_listeners(&manager, &mut queue)?;
        say("alive after bad listeners");
    }
    Ok(())
}

/// Bind the manager from inside the sandbox by the name the plain
/// connection sees it under: the compositor must refuse.
fn nested_bind(plain: &GlobalList, inside: &GlobalList, queue: &mut EventQueue<App>) {
    let Some(name) = plain.contents().clone_list().into_iter().find(|g| g.interface == MANAGER).map(|g| g.name) else { return };
    let _: WpSecurityContextManagerV1 = inside.registry().bind(name, 1, &queue.handle(), ());
    say(if queue.roundtrip(&mut App).is_err() { "nested bind refused" } else { "nested bind allowed" });
}

/// Hand the compositor a listener that is not listening (it hangs up as
/// soon as its peer goes, and accept fails) and one that is not a socket.
fn bad_listeners(manager: &WpSecurityContextManagerV1, queue: &mut EventQueue<App>) -> Res<()> {
    let qh = queue.handle();
    let (connected, peer) = UnixStream::pair()?;
    let null = std::fs::File::open("/dev/null")?;
    let (close_a, _keep_a) = UnixStream::pair()?;
    let (close_b, _keep_b) = UnixStream::pair()?;
    for (listen, close) in [(connected.as_fd(), close_a.as_fd()), (null.as_fd(), close_b.as_fd())] {
        let context = manager.create_listener(listen, close, &qh, ());
        context.commit();
    }
    queue.roundtrip(&mut App)?;
    drop(peer);
    std::thread::sleep(Duration::from_millis(300));
    queue.roundtrip(&mut App)?;
    Ok(())
}

/// Whether connecting to `path` gets refused before `within` runs out.
fn refused_within(path: &Path, within: Duration) -> bool {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if UnixStream::connect(path).is_err() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// The interfaces of a registry, sorted, each once.
fn names(globals: &GlobalList) -> String {
    let mut names: Vec<String> = globals.contents().clone_list().into_iter().map(|g| g.interface).collect();
    names.sort();
    names.dedup();
    names.join(" ")
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}
