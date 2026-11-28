// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! nova-remote-scene-v1: while NovaOS is shown remotely, a NovaOS app sends
//! its window as a scene on a socket of its own to `nova-remoted` instead
//! of pixels (`nova-frame-protocol`, `protocol/nova-remote-scene-v1.xml`).
//! Only the remote backend announces the global, and only clients outside
//! sandboxes see it ([`super::privilege`]): a scene names pictures and
//! pieces a sandboxed program must not show for another window.
//!
//! This module must not name the compositor's whole state (the ratchet
//! `the_whole_state_does_not_grow`): its handlers are generic, delegated
//! to from `handlers/mod.rs`.

use super::privilege;
use nova_frame_protocol::scene::server::{
    nova_remote_scene_manager_v1::{self, NovaRemoteSceneManagerV1},
    nova_remote_scene_v1::{self, NovaRemoteSceneV1},
};
use smithay::{
    reexports::wayland_server::{
        backend::{ClientId, GlobalId},
        protocol::wl_surface::WlSurface,
        Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
    },
    wayland::compositor::{self, Cacheable},
};
use std::{
    cell::RefCell,
    os::fd::{AsFd, OwnedFd},
};

const VERSION: u32 = 1;

/// Whether `client` sees the scene global: as every privileged global.
pub fn can_view(client: &Client) -> bool {
    privilege::privileged(client)
}

/// Announce nova_remote_scene_manager_v1 (the remote backend does, alone).
pub fn global<D>(dh: &DisplayHandle) -> GlobalId
where
    D: GlobalDispatch<NovaRemoteSceneManagerV1, ()> + 'static,
{
    dh.create_global::<D, NovaRemoteSceneManagerV1, ()>(VERSION, ())
}

/// A program's scene object, as the remote backend tells it.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene(NovaRemoteSceneV1);

impl Scene {
    /// Whether the program still has it.
    pub fn alive(&self) -> bool {
        self.0.is_alive()
    }

    /// Send the window as a scene on `fd`, the program's end of the socket.
    pub fn wanted(&self, fd: OwnedFd) {
        self.0.wanted(fd.as_fd());
    }

    /// Back to pixels.
    pub fn unwanted(&self) {
        self.0.unwanted();
    }
}

/// The scene object of `surface`, while its program keeps it.
pub fn scene_of(surface: &WlSurface) -> Option<Scene> {
    let scene = compositor::with_states(surface, |s| s.data_map.get::<Of>().and_then(|of| of.0.borrow().clone()));
    scene.filter(|s| s.is_alive()).map(Scene)
}

/// The scene frame `surface`'s last commit shows, and the epoch of the
/// `wanted` whose socket it went on: `frame(seq, epoch)` before it.
pub fn frame_of(surface: &WlSurface) -> Option<(u32, u32)> {
    compositor::with_states(surface, |s| s.cached_state.get::<Tagged>().current().0)
}

/// The scene object of a surface, in the surface's data.
struct Of(RefCell<Option<NovaRemoteSceneV1>>);

/// `frame(seq, epoch)`, double-buffered: a commit without it is a pixel
/// commit.
#[derive(Clone, Copy, Debug, Default)]
struct Tagged(Option<(u32, u32)>);

impl Cacheable for Tagged {
    fn commit(&mut self, _: &DisplayHandle) -> Self {
        Tagged(self.0.take())
    }

    fn merge_into(self, into: &mut Self, _: &DisplayHandle) {
        *into = self;
    }
}

/// The handlers of nova-remote-scene-v1 for the compositor's state `D`
/// (delegated to from `handlers/mod.rs`).
pub struct RemoteScenes;

impl<D> GlobalDispatch<NovaRemoteSceneManagerV1, (), D> for RemoteScenes
where
    D: GlobalDispatch<NovaRemoteSceneManagerV1, ()> + Dispatch<NovaRemoteSceneManagerV1, ()> + 'static,
{
    fn bind(_: &mut D, _: &DisplayHandle, _: &Client, manager: New<NovaRemoteSceneManagerV1>, _: &(), data_init: &mut DataInit<'_, D>) {
        data_init.init(manager, ());
    }

    fn can_view(client: Client, _: &()) -> bool {
        can_view(&client)
    }
}

impl<D> Dispatch<NovaRemoteSceneManagerV1, (), D> for RemoteScenes
where
    D: Dispatch<NovaRemoteSceneManagerV1, ()> + Dispatch<NovaRemoteSceneV1, WlSurface> + 'static,
{
    fn request(
        _: &mut D,
        _: &Client,
        _: &NovaRemoteSceneManagerV1,
        request: nova_remote_scene_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, D>,
    ) {
        if let nova_remote_scene_manager_v1::Request::GetScene { id, surface } = request {
            let scene = data_init.init(id, surface.clone());
            tracing::debug!(surface = %surface.id(), "remote: a program made its scene object");
            compositor::with_states(&surface, |s| {
                s.data_map.insert_if_missing(|| Of(RefCell::new(None)));
                if let Some(of) = s.data_map.get::<Of>() {
                    of.0.replace(Some(scene));
                }
            });
        }
    }
}

impl<D> Dispatch<NovaRemoteSceneV1, WlSurface, D> for RemoteScenes
where
    D: Dispatch<NovaRemoteSceneV1, WlSurface> + 'static,
{
    fn request(
        _: &mut D,
        _: &Client,
        _: &NovaRemoteSceneV1,
        request: nova_remote_scene_v1::Request,
        surface: &WlSurface,
        _: &DisplayHandle,
        _: &mut DataInit<'_, D>,
    ) {
        if let nova_remote_scene_v1::Request::Frame { seq, epoch } = request {
            if surface.is_alive() {
                compositor::with_states(surface, |s| s.cached_state.get::<Tagged>().pending().0 = Some((seq, epoch)));
            }
        }
    }

    fn destroyed(_: &mut D, _: ClientId, scene: &NovaRemoteSceneV1, surface: &WlSurface) {
        if !surface.is_alive() {
            return;
        }
        // A frame tagged before the destroy shows no scene: pixels.
        compositor::with_states(surface, |s| {
            s.cached_state.get::<Tagged>().pending().0 = None;
            if let Some(of) = s.data_map.get::<Of>() {
                let mut of = of.0.borrow_mut();
                if of.as_ref() == Some(scene) {
                    *of = None;
                }
            }
        });
    }
}

// T35: the global for trusted clients only, made by the remote backend only.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{handlers::Sandbox, state::ClientState};
    use smithay::reexports::wayland_server::{backend::ClientData, Display};
    use std::{os::unix::net::UnixStream, path::Path, sync::Arc};

    /// Client data of another kind, as Xwayland's.
    struct Other;
    impl ClientData for Other {}

    /// A client inserted with `data`, and the other end of its socket.
    fn connect(display: &Display<()>, data: Arc<dyn ClientData>) -> (Client, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (display.handle().insert_client(ours, data).unwrap(), theirs)
    }

    fn sandboxed(sandbox: Sandbox) -> Arc<dyn ClientData> {
        Arc::new(ClientState { sandbox: Some(sandbox), ..ClientState::default() })
    }

    #[test]
    fn global_hidden_from_sandbox() {
        let display = Display::<()>::new().unwrap();
        let (own, _a) = connect(&display, Arc::new(ClientState::default()));
        assert!(can_view(&own), "a NovaOS app on NovaOS's own socket sees the scene global");
        let (xwayland, _b) = connect(&display, Arc::new(Other));
        assert!(can_view(&xwayland), "a client NovaOS inserted with other data (Xwayland) is trusted, as for every privileged global");

        let flatpak = Sandbox { engine: Some("flatpak".into()), app_id: Some("org.example.App".into()), instance_id: None };
        let (sandboxed_app, _c) = connect(&display, sandboxed(flatpak));
        assert!(
            !can_view(&sandboxed_app),
            "a program of a sandbox's listener (Flatpak) must not see nova_remote_scene_manager_v1: \
             its scene would reach the daemon past the compositor"
        );
        let (agent, _d) = connect(&display, sandboxed(Sandbox::agent()));
        assert!(!can_view(&agent), "a program on the agents' Wayland socket must not see nova_remote_scene_manager_v1");
    }

    /// `text` without its `//` comments.
    fn code_of(text: &str) -> String {
        text.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n")
    }

    /// The files of `src` (relative, with `/`) whose code holds `needle`.
    fn files_with(needle: &str) -> Vec<String> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        let mut dirs = vec![src.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") && code_of(&std::fs::read_to_string(&path).unwrap()).contains(needle) {
                    found.push(path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        found.sort();
        found
    }

    /// The global is made by `remote_scene::global` (as `frame::global`,
    /// `screencopy::global`), and only the remote backend calls it: the
    /// globals every backend announces (`Protocols::new`) do not have it.
    #[test]
    fn only_the_remote_backend_announces_the_scene_global() {
        // Spelled in two halves: this file names the call only here.
        let call = ["remote_scene", "::global"].concat();
        let callers = files_with(&call);
        assert!(!callers.is_empty(), "nothing makes the nova-remote-scene-v1 global: the remote backend (backend/remote/) calls {call}");
        for file in &callers {
            assert!(file.starts_with("backend/remote/"), "{file} makes the scene global: only the remote backend (backend/remote/) does");
        }
        let protocols = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/handlers/mod.rs")).unwrap();
        let new = protocols.split("pub fn new(").nth(1).and_then(|b| b.split("\n    }\n").next()).expect("Protocols::new");
        assert!(!code_of(new).contains("remote_scene"), "Protocols::new is every backend's: the scene global is the remote backend's only");
    }

    // ---- T35b: frame carries the epoch of its `wanted` ----

    /// `frame(seq, epoch)`: the commit says which `wanted` (the program's
    /// count of them, 1 for the first) gave the socket its frame went on, so
    /// that the compositor tells a commit of an older socket (the session
    /// taken over, the window hidden and shown in one go) from one of the
    /// new: such a commit is shown to nobody, and the program hears its frame
    /// callback at once.
    #[test]
    fn frame_carries_the_epoch_of_its_wanted() {
        use smithay::reexports::wayland_server::backend::protocol::ArgumentType;
        let interface = NovaRemoteSceneV1::interface();
        let frame = interface.requests.iter().find(|m| m.name == "frame").expect("nova_remote_scene_v1 has frame");
        assert_eq!(
            frame.signature,
            [ArgumentType::Uint, ArgumentType::Uint],
            "frame(uint seq, uint epoch): without the epoch a commit tagged before the program read a new wanted \
             goes to the daemon as a frame of the new socket, which never comes, and the window stands"
        );

        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../nova-frame-protocol/protocol/nova-remote-scene-v1.xml");
        let xml = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let scene = xml.split(r#"<interface name="nova_remote_scene_v1""#).nth(1).expect("the XML has nova_remote_scene_v1");
        let request = scene.split(r#"<request name="frame">"#).nth(1).and_then(|r| r.split("</request>").next()).expect("frame in the XML");
        let args: Vec<&str> = request.lines().map(str::trim).filter(|l| l.starts_with("<arg ")).collect();
        assert_eq!(args.len(), 2, "frame has seq and epoch: {args:?}");
        assert!(args[0].contains(r#"name="seq""#) && args[0].contains(r#"type="uint""#), "seq first, as before: {}", args[0]);
        assert!(args[1].contains(r#"name="epoch""#) && args[1].contains(r#"type="uint""#), "then epoch, a uint: {}", args[1]);
        let said = request.split("<description").nth(1).and_then(|d| d.split("</description>").next()).unwrap_or("").to_lowercase();
        assert!(
            said.contains("epoch") && said.contains("wanted") && said.contains("callback"),
            "frame's description says what epoch counts (the wanted events) and that a commit of an older one \
             gets its frame callback without being shown: {said}"
        );
    }

    // ---- T58: a NovaOS program's layer surface goes by its scene ----

    /// Monitoring's widgets are a layer surface (`nova_app::run_layer`,
    /// wlr-layer-shell), no toplevel: the program asks for its scene with
    /// the same global, and the protocol says a layer surface may have one.
    #[test]
    fn app_layer_gets_scene() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../nova-frame-protocol/protocol/nova-remote-scene-v1.xml");
        let xml = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let get = xml.split(r#"<request name="get_scene">"#).nth(1).and_then(|r| r.split("</request>").next()).expect("get_scene in the XML");
        let said = get.split("<description").nth(1).and_then(|d| d.split("</description>").next()).unwrap_or("").to_lowercase();
        assert!(
            said.contains("layer"),
            "get_scene says a layer surface (zwlr_layer_surface_v1) may have a scene, as a toplevel's: {said}"
        );
        assert!(!said.contains("must be an xdg_toplevel's"), "not only a toplevel's surface: {said}");
        // The handler takes the surface as it comes: no role is refused.
        let handler = code_of(include_str!("remote_scene.rs"));
        let handler = handler.split("#[cfg(test)]").next().unwrap_or("");
        assert!(!handler.contains("XDG_TOPLEVEL_ROLE"), "get_scene does not turn away a layer surface by its role");
    }
}
