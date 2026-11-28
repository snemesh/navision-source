// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! nova-frame-v1, the Wayland protocol by which a NovaOS app takes the
//! title strip of the frame NovaOS draws around its window: its toolbar
//! becomes the title bar, as Finder's is (`protocol/nova-frame-v1.xml`).
//! The client side (feature `client`) is `nova-app`'s, the server side
//! (feature `server`) the compositor's.

#![allow(missing_docs, clippy::all)] // wayland-scanner writes this code, not us

/// The protocols' XML, named here so that cargo builds the crate again
/// when one changes: wayland-scanner's macros read the files without
/// telling cargo, and CI's kept `target/` went on with the old
/// nova-frame-v1, without the `quality` event (PR 1662).
const _XML: [&[u8]; 2] = [include_bytes!("../protocol/nova-frame-v1.xml"), include_bytes!("../protocol/nova-remote-scene-v1.xml")];

#[cfg(feature = "client")]
pub mod client {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocol/nova-frame-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("protocol/nova-frame-v1.xml");
}

#[cfg(feature = "server")]
pub mod server {
    use wayland_server;
    use wayland_server::protocol::*;

    pub mod __interfaces {
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocol/nova-frame-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocol/nova-frame-v1.xml");
}

/// nova-remote-scene-v1, by which a NovaOS app shown remotely sends its
/// window as a scene on a socket to the remote daemon instead of pixels
/// (`protocol/nova-remote-scene-v1.xml`). Its own module: the interfaces
/// of a second XML do not go into the frame's `__interfaces`.
pub mod scene {
    #[cfg(feature = "client")]
    pub mod client {
        use wayland_client;
        use wayland_client::protocol::*;

        pub mod __interfaces {
            use wayland_client::protocol::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocol/nova-remote-scene-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!("protocol/nova-remote-scene-v1.xml");
    }

    #[cfg(feature = "server")]
    pub mod server {
        use wayland_server;
        use wayland_server::protocol::*;

        pub mod __interfaces {
            use wayland_server::protocol::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocol/nova-remote-scene-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_server_code!("protocol/nova-remote-scene-v1.xml");
    }
}

// T11: nova-remote-scene-v1. The tests read the XML and the generated
// bindings on both sides; the bindings run with `--all-features`
// (`cargo test --workspace` turns both features on through nova-app and
// nova-comp).
#[cfg(test)]
mod tests {
    use std::path::Path;

    const SCENE_XML: &str = "protocol/nova-remote-scene-v1.xml";

    fn read(rel: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
        std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{} is not readable: {e}", path.display()))
    }

    #[test]
    fn scene_xml_sits_next_to_the_frame_xml() {
        let xml = read(SCENE_XML);
        assert!(
            xml.contains(r#"<protocol name="nova_remote_scene_v1">"#),
            "{SCENE_XML} must be the protocol nova_remote_scene_v1"
        );
        for name in [
            r#"<interface name="nova_remote_scene_manager_v1""#,
            r#"<interface name="nova_remote_scene_v1""#,
        ] {
            assert!(xml.contains(name), "{SCENE_XML} has no {name}");
        }
    }

    #[test]
    fn scene_bindings_are_made_for_client_and_server() {
        let lib = read("src/lib.rs");
        for side in ["client", "server"] {
            let line = format!(r#"generate_{side}_code!("{SCENE_XML}")"#);
            assert!(lib.contains(&line), "src/lib.rs makes no {side} bindings: no {line}");
        }
        let interfaces = format!(r#"generate_interfaces!("{SCENE_XML}")"#);
        assert_eq!(
            lib.matches(&interfaces).count(),
            2,
            "src/lib.rs must make the scene interfaces once for each side: {interfaces}"
        );
    }

    // T10b. The window hidden and shown again (unwanted, then wanted with a
    // new socket): a commit tagged with frame(seq) before the app read
    // unwanted can reach the compositor after the new wanted. Were seq to
    // start over on each socket, the daemon would match that commit with
    // another frame of the new socket under the same number. The XML must
    // say seq grows for the whole life of the nova_remote_scene_v1 object
    // and does not start over on a new socket. (The width of seq against
    // the messages is checked in nova-remote-feed, which has both.)
    #[test]
    fn frame_seq_grows_for_the_life_of_the_scene_object() {
        let xml = read(SCENE_XML);
        let start = xml
            .find(r#"<interface name="nova_remote_scene_v1""#)
            .expect("the XML has the interface nova_remote_scene_v1");
        let scene = xml[start..start + xml[start..].find("</interface>").expect("the interface ends")].to_lowercase();
        let grows = ["grow", "increas", "monoton"];
        let not_again = [
            "life",
            "never restart",
            "not restart",
            "never reset",
            "not reset",
            "start over",
            "starts over",
            "from zero",
            "again from",
        ];
        assert!(
            grows.iter().any(|w| scene.contains(w)),
            "{SCENE_XML}, nova_remote_scene_v1: no word that seq grows (one of {grows:?}); \
             it must say seq grows for the whole life of the object"
        );
        assert!(
            not_again.iter().any(|w| scene.contains(w)),
            "{SCENE_XML}, nova_remote_scene_v1: nothing says seq does not start over on the new \
             socket after unwanted/wanted (one of {not_again:?})"
        );
    }

    /// What a test expects of one request or event: its name, its argument
    /// types and whether it destroys the object.
    #[cfg(any(feature = "client", feature = "server"))]
    mod shape {
        use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

        pub fn find<'a>(list: &'a [MessageDesc], name: &str, of: &str) -> &'a MessageDesc {
            list.iter()
                .find(|m| m.name == name)
                .unwrap_or_else(|| panic!("{of} has no {name}"))
        }

        pub fn names(list: &[MessageDesc]) -> Vec<&'static str> {
            let mut names: Vec<_> = list.iter().map(|m| m.name).collect();
            names.sort_unstable();
            names
        }

        pub fn manager(m: &Interface) {
            assert_eq!(m.name, "nova_remote_scene_manager_v1");
            assert_eq!(m.version, 1);
            assert_eq!(names(m.requests), ["destroy", "get_scene"], "manager requests");
            assert!(m.events.is_empty(), "the manager sends no events");
            assert!(find(m.requests, "destroy", m.name).is_destructor);
            let get = find(m.requests, "get_scene", m.name);
            assert!(!get.is_destructor);
            assert_eq!(
                get.signature,
                [ArgumentType::NewId, ArgumentType::Object(AllowNull::No)],
                "get_scene(new_id nova_remote_scene_v1, wl_surface)"
            );
            assert_eq!(get.child_interface.map(|i| i.name), Some("nova_remote_scene_v1"));
            let objects: Vec<_> = get.arg_interfaces.iter().map(|i| i.name).collect();
            assert_eq!(objects, ["wl_surface"], "get_scene takes a wl_surface");
        }

        pub fn scene(s: &Interface) {
            assert_eq!(s.name, "nova_remote_scene_v1");
            assert_eq!(s.version, 1);
            assert_eq!(names(s.requests), ["destroy", "frame"], "scene requests");
            assert_eq!(names(s.events), ["unwanted", "wanted"], "scene events");
            assert!(find(s.requests, "destroy", s.name).is_destructor);
            let frame = find(s.requests, "frame", s.name);
            assert!(!frame.is_destructor);
            assert_eq!(frame.signature, [ArgumentType::Uint, ArgumentType::Uint], "frame(uint seq, uint epoch)");
            let wanted = find(s.events, "wanted", s.name);
            assert_eq!(wanted.signature, [ArgumentType::Fd], "wanted(fd)");
            assert!(find(s.events, "unwanted", s.name).signature.is_empty(), "unwanted()");
        }
    }

    #[cfg(feature = "client")]
    #[test]
    fn client_bindings_name_the_scene_requests_and_events() {
        use crate::scene::client::nova_remote_scene_manager_v1 as manager;
        use crate::scene::client::nova_remote_scene_v1 as scene;
        use wayland_client::Proxy;

        shape::manager(manager::NovaRemoteSceneManagerV1::interface());
        shape::scene(scene::NovaRemoteSceneV1::interface());

        // The generated enums carry the arguments under their XML names.
        let _ = manager::REQ_GET_SCENE_OPCODE;
        let frame = scene::Request::Frame { seq: 7, epoch: 2 };
        assert!(matches!(frame, scene::Request::Frame { seq: 7, epoch: 2 }));
        assert_eq!(frame.opcode(), scene::REQ_FRAME_OPCODE);
        let fd: std::os::fd::OwnedFd = std::fs::File::open("/dev/null").expect("/dev/null").into();
        let wanted = scene::Event::Wanted { fd };
        assert_eq!(wanted.opcode(), scene::EVT_WANTED_OPCODE);
        assert_eq!(scene::Event::Unwanted.opcode(), scene::EVT_UNWANTED_OPCODE);

        // nova-frame-v1 stays where nova-app takes it.
        assert_eq!(crate::client::nova_frame_v1::NovaFrameV1::interface().name, "nova_frame_v1");
    }

    #[cfg(feature = "server")]
    #[test]
    fn server_bindings_name_the_scene_requests_and_events() {
        use crate::scene::server::nova_remote_scene_manager_v1 as manager;
        use crate::scene::server::nova_remote_scene_v1 as scene;
        use wayland_server::Resource;

        shape::manager(manager::NovaRemoteSceneManagerV1::interface());
        shape::scene(scene::NovaRemoteSceneV1::interface());

        let _ = manager::REQ_GET_SCENE_OPCODE;
        let frame = scene::Request::Frame { seq: 7, epoch: 2 };
        assert!(matches!(frame, scene::Request::Frame { seq: 7, epoch: 2 }));
        assert_eq!(frame.opcode(), scene::REQ_FRAME_OPCODE);
        let file = std::fs::File::open("/dev/null").expect("/dev/null");
        let wanted = scene::Event::Wanted { fd: std::os::fd::AsFd::as_fd(&file) };
        assert_eq!(wanted.opcode(), scene::EVT_WANTED_OPCODE);
        assert_eq!(scene::Event::Unwanted.opcode(), scene::EVT_UNWANTED_OPCODE);

        // nova-frame-v1 stays where nova-comp takes it.
        assert_eq!(crate::server::nova_frame_v1::NovaFrameV1::interface().name, "nova_frame_v1");
    }
}
