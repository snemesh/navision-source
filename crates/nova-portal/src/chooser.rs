// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `org.freedesktop.impl.portal.FileChooser` object xdg-desktop-portal
//! calls: OpenFile, SaveFile and SaveFiles. Each call puts a Request object
//! at its handle (the app may close it), runs the picker on a thread of its
//! own and awaits the answer, so pickers over different windows stay open
//! side by side. Only xdg-desktop-portal itself may call: anyone else on the
//! session bus would get a picker of their choosing over any window.

use crate::{
    idle::Idle,
    mime,
    options::{self, Vars},
    picker::{Picker, Stop},
};
use nova_pick::{Answer, Mode};
use std::sync::Arc;
use zbus::{message::Header, object_server::ObjectServer, zvariant::OwnedObjectPath, Connection};

/// The frontend: the only caller listened to.
const FRONTEND: &str = "org.freedesktop.portal.Desktop";

pub struct Chooser {
    pub picker: Arc<dyn Picker>,
    pub idle: Arc<Idle>,
    /// Calls from anyone are taken (a check script on a bus of its own).
    pub any_caller: bool,
}

/// A call's handle: the app's Request.Close ends its picker.
struct Request(Arc<Stop>);

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    fn close(&self) {
        tracing::info!("the app closed its request");
        self.0.stop();
    }
}

impl Chooser {
    async fn check_caller(&self, conn: &Connection, hdr: &Header<'_>) -> zbus::fdo::Result<()> {
        if self.any_caller {
            return Ok(());
        }
        let dbus = zbus::fdo::DBusProxy::new(conn).await?;
        let owner = dbus.get_name_owner(FRONTEND.try_into().map_err(zbus::Error::from)?).await?;
        match hdr.sender() {
            Some(s) if s.as_str() == owner.as_str() => Ok(()),
            other => {
                tracing::warn!(sender = ?other.map(|s| s.as_str().to_owned()), "a file chooser call not from xdg-desktop-portal, refused");
                Err(zbus::fdo::Error::AccessDenied("only xdg-desktop-portal may call this backend".into()))
            }
        }
    }

    #[allow(clippy::too_many_arguments)] // the portal call's arguments, passed on from its three D-Bus methods
    async fn run(&self, mode: Mode, handle: OwnedObjectPath, app_id: &str, parent_window: &str, title: &str, vars: Vars, conn: &Connection, server: &ObjectServer, hdr: Header<'_>) -> zbus::fdo::Result<(u32, Vars)> {
        self.check_caller(conn, &hdr).await?;
        let _busy = self.idle.begin();
        let asked = options::asked(mode, title, parent_window, &vars, &|m| mime::system().globs(m));
        tracing::info!(?mode, app_id, parent_window, title, folder = ?asked.pick.folder, "picking");
        let stop = Arc::new(Stop::default());
        let exported = server.at(&handle, Request(stop.clone())).await.unwrap_or(false);
        let (send, answer) = async_channel::bounded(1);
        let (picker, pick) = (self.picker.clone(), asked.pick.clone());
        let worker = {
            let stop = stop.clone();
            std::thread::Builder::new().name("picker".into()).spawn(move || {
                let _ = send.send_blocking(picker.pick(&pick, &stop));
            })
        };
        let answer = match worker {
            Ok(_) => answer.recv().await.unwrap_or_else(|_| Err("the picker thread died".into())),
            Err(e) => Err(e.to_string()),
        };
        if exported {
            let _ = server.remove::<Request, _>(&handle).await;
        }
        Ok(match answer {
            _ if stop.stopped() => (options::ENDED, Vars::new()),
            Ok(answer) => {
                if let Answer::Picked { paths, .. } = &answer {
                    tracing::info!(n = paths.len(), "picked");
                }
                options::results(&asked, &answer)
            }
            Err(err) => {
                tracing::warn!(%err, "no picker");
                (options::ENDED, Vars::new())
            }
        })
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Chooser {
    #[allow(clippy::too_many_arguments)] // the D-Bus method's arguments are the interface's
    #[zbus(out_args("response", "results"))]
    async fn open_file(
        &self,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: Vars,
        #[zbus(connection)] conn: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<(u32, Vars)> {
        self.run(Mode::Open, handle, &app_id, &parent_window, &title, options, conn, server, hdr).await
    }

    #[allow(clippy::too_many_arguments)] // the D-Bus method's arguments are the interface's
    #[zbus(out_args("response", "results"))]
    async fn save_file(
        &self,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: Vars,
        #[zbus(connection)] conn: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<(u32, Vars)> {
        self.run(Mode::Save, handle, &app_id, &parent_window, &title, options, conn, server, hdr).await
    }

    #[allow(clippy::too_many_arguments)] // the D-Bus method's arguments are the interface's
    #[zbus(out_args("response", "results"))]
    async fn save_files(
        &self,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: Vars,
        #[zbus(connection)] conn: &Connection,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] hdr: Header<'_>,
    ) -> zbus::fdo::Result<(u32, Vars)> {
        self.run(Mode::SaveFiles, handle, &app_id, &parent_window, &title, options, conn, server, hdr).await
    }

    /// The version of the interface this backend speaks.
    #[zbus(property)]
    fn version(&self) -> u32 {
        4
    }
}
