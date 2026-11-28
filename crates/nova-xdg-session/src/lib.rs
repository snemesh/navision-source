// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! xdg-session-management-v1, the staging protocol by which a client asks
//! the compositor to remember where its windows were and to put them back
//! there on its next start or after a crash (`protocol/`, copied from
//! wayland-protocols 1.48; the `wayland-protocols` crate 0.32 ships the XML
//! but generates no code for it). The server side (feature `server`) is the
//! compositor's; the client side (feature `client`) its checks'.
//!
//! [`xx`] is the same protocol under its draft name, `xx_session_manager_v1`,
//! which is all that Chrome 156, Electron on Chromium 152 and GTK 4.22 speak
//! (docs/adr/0004-foreign-windows-survive-restart.md); its XML is GTK
//! 4.22.4's `gdk/wayland/protocol/xx-session-management-v1.xml`, the one
//! Chromium's `ui/ozone/platform/wayland/host/xdg_session.cc` and Mutter
//! 47/48 implement.

#![allow(missing_docs, clippy::all)] // wayland-scanner writes this code, not us

#[cfg(feature = "client")]
pub mod client {
    use wayland_client;
    use wayland_protocols::xdg::shell::client::*;

    pub mod __interfaces {
        use wayland_protocols::xdg::shell::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocol/xdg-session-management-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("protocol/xdg-session-management-v1.xml");
}

#[cfg(feature = "server")]
pub mod server {
    use wayland_server;
    use wayland_protocols::xdg::shell::server::*;

    pub mod __interfaces {
        use wayland_protocols::xdg::shell::server::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocol/xdg-session-management-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocol/xdg-session-management-v1.xml");
}

/// The draft `xx_session_manager_v1`: what Chromium and GTK 4.22 bind.
pub mod xx {
    #[cfg(feature = "client")]
    pub mod client {
        use wayland_client;
        use wayland_protocols::xdg::shell::client::*;

        pub mod __interfaces {
            use wayland_protocols::xdg::shell::client::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocol/xx-session-management-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!("protocol/xx-session-management-v1.xml");
    }

    #[cfg(feature = "server")]
    pub mod server {
        use wayland_server;
        use wayland_protocols::xdg::shell::server::*;

        pub mod __interfaces {
            use wayland_protocols::xdg::shell::server::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocol/xx-session-management-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_server_code!("protocol/xx-session-management-v1.xml");
    }
}
