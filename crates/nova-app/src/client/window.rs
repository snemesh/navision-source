// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's life: its size from the compositor's configure, drawn at
//! once, and closing it (once the app agrees) while work in progress
//! finishes.

use super::Client;
use smithay_client_toolkit::{
    reexports::client::{Connection, QueueHandle},
    shell::xdg::window::{Window, WindowConfigure, WindowHandler},
};

impl Client {
    /// The window was closed. Work in progress (a copy) finishes without a
    /// window, and the next launch opens a new one.
    pub(super) fn close(&mut self) {
        if self.closing || self.exit {
            return;
        }
        // Last work (saving) starts now and keeps the process busy.
        self.call(|app, cx| app.closing(cx));
        self.stop_launches();
        if !self.app.busy() {
            self.exit = true;
            return;
        }
        tracing::info!("window closed; finishing the work in progress first");
        self.closing = true;
        self.gl = None;
        if let Some(t) = self.text_input.take() {
            t.object.destroy();
        }
        if let Some(v) = self.viewport.take() {
            v.destroy();
        }
        if let Some(f) = self.fraction.take() {
            f.destroy();
        }
        // The scene goes with the window, not when the process exits: the
        // daemon lets it go now.
        if let Some(s) = self.scene_object.take() {
            s.destroy();
        }
        self.stop_scene_watch();
        self.scene.lost();
        // The window goes before its title strip: given back first, the
        // strip would bring NovaOS's title bar back and push the content
        // down in the picture the window fades out as.
        self.window = None;
        self.layer = None;
        if let Some(f) = self.frame.take() {
            f.destroy();
        }
    }
}

impl WindowHandler for Client {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        let mut may = true;
        self.call(|app, cx| may = app.may_close(cx));
        if may {
            self.close();
        }
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window, configure: WindowConfigure, _: u32) {
        let mut asked = (configure.new_size.0.map(|v| v.get()), configure.new_size.1.map(|v| v.get()));
        let again = self.again.take();
        // Back after a reconnect: the size it had, where the compositor leaves the choice.
        if let Some((w, h)) = again {
            asked = (asked.0.or(Some(w)), asked.1.or(Some(h)));
        }
        let size = self.config.body_size(asked);
        if let Some(had) = again.filter(|&had| had != size && !configure.is_maximized() && !configure.is_fullscreen() && !self.config.fixed) {
            // ... or the size it chose: asked for once more.
            super::reconnect::ask_for_size(self.config.app_id, had, size);
        }
        let resized = self.configured && size != self.size;
        if size != self.size || !self.configured {
            self.size = size;
            self.dirty = true;
        }
        self.fit_zoom();
        if configure.is_maximized() != self.maximized {
            self.maximized = configure.is_maximized();
            self.dirty = true;
        }
        self.fullscreen = configure.is_fullscreen();
        self.configured = true;
        if resized && !self.closing {
            // The compositor shows the window at its new size only once a
            // buffer of that size comes, and asks for the next size only
            // then: drawn now, not after the callback of the frame in
            // flight, the window keeps up with a resize frame by frame.
            self.draw();
        }
    }
}

// T17b (1): closing the window lets its scene go at once. A `Client` needs
// a compositor, so this is checked on the source of `close`.
#[cfg(test)]
mod tests {
    /// Closing the window while work in progress finishes (the process
    /// lives on): the scene object (`nova_remote_scene_v1.destroy`) goes
    /// with the window, before its surface, the loop stops watching the
    /// scene socket and the program's end of it closes — the daemon sees
    /// the window go now, not when the process exits.
    #[test]
    fn close_lets_the_scene_go_at_once() {
        let source = include_str!("window.rs");
        let start = source.find("pub(super) fn close(").expect("Client::close is in window.rs");
        let end = start + source[start..].find("\nimpl WindowHandler").expect("close ends before impl WindowHandler");
        let close = &source[start..end];
        let object = close.find("scene_object.take()").expect("close takes the window's scene object to destroy it");
        assert!(close[object..].contains(".destroy()"), "close destroys the scene object");
        let window = close.find("self.window = None").expect("close gives the window back");
        assert!(object < window, "the scene object goes before the window's surface");
        assert!(close.contains("stop_scene_watch()") || close.contains("unwatch_scene()"), "close stops watching the scene socket");
        assert!(close.contains("scene.lost()") || close.contains("scene.unwanted()"), "close closes the program's end of the scene socket");
    }
}
