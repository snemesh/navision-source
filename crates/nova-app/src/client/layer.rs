// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A surface of the desktop's bottom layer in place of a window
//! ([`crate::Layer`]): opened, sized by the compositor's configure, taking
//! the pointer only where the app says ([`crate::App::input_region`]), and
//! over the windows while the app is arranging it ([`crate::App::raised`]).

use super::Client;
use nova_anim::RectF;
use smithay_client_toolkit::{
    delegate_layer,
    reexports::client::{globals::GlobalList, Connection, QueueHandle},
    shell::{
        wlr_layer::{Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure},
        WaylandSurface,
    },
};

impl Client {
    /// Open the layer surface: the whole output, under every window, its
    /// exclusive zone -1 so that it starts at the output's corner whatever
    /// panels take. False when the compositor has no wlr-layer-shell.
    pub(super) fn open_layer(&mut self, globals: &GlobalList, layer: crate::Layer) -> bool {
        let qh = self.qh.clone();
        let shell = match LayerShell::bind(globals, &qh) {
            Ok(s) => s,
            Err(err) => {
                tracing::error!(%err, "the desktop has no wlr-layer-shell");
                return false;
            }
        };
        let surface = self.compositor.create_surface(&qh);
        let l = shell.create_layer_surface(&qh, surface, Layer::Bottom, Some(layer.namespace), None);
        l.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        l.set_exclusive_zone(-1);
        l.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
        l.set_size(0, 0);
        l.commit();
        self.layer = Some(l);
        (self.input, self.raised) = (None, false);
        true
    }

    /// Tell the compositor where the surface takes the pointer, and on
    /// which layer it is, when that changed since the last frame; the
    /// frame's commit applies it. Whether anything changed.
    pub(super) fn sync_input(&mut self) -> bool {
        let Some(l) = &self.layer else { return false };
        let raised = self.app.raised();
        let mut changed = false;
        if raised != self.raised {
            l.set_layer(if raised { Layer::Top } else { Layer::Bottom });
            (self.raised, changed) = (raised, true);
        }
        let want = self.app.input_region().map(|rects| rects.iter().map(|r| pixels(*r)).collect::<Vec<_>>());
        if want == self.input {
            return changed;
        }
        match &want {
            None => l.wl_surface().set_input_region(None),
            Some(rects) => {
                let Ok(region) = smithay_client_toolkit::compositor::Region::new(&self.compositor) else { return changed };
                for &(x, y, w, h) in rects {
                    region.add(x, y, w, h);
                }
                l.wl_surface().set_input_region(Some(region.wl_region()));
            }
        }
        self.input = want;
        true
    }
}

/// A logical rect as whole pixels that cover it.
fn pixels(r: RectF) -> (i32, i32, i32, i32) {
    let (x, y) = (r.x.floor() as i32, r.y.floor() as i32);
    (x, y, (r.x + r.w).ceil() as i32 - x, (r.y + r.h).ceil() as i32 - y)
}

impl LayerShellHandler for Client {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        // The output it was on went away.
        self.close();
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface, configure: LayerSurfaceConfigure, _: u32) {
        let (w, h) = configure.new_size;
        let size = (if w == 0 { self.config.default_size.0 } else { w }, if h == 0 { self.config.default_size.1 } else { h });
        if size != self.size || !self.configured {
            self.size = size;
            self.dirty = true;
        }
        self.configured = true;
    }
}

delegate_layer!(Client);

#[cfg(test)]
mod tests {
    use super::*;

    // T58: Monitoring's widgets on the desktop go to the Mac by their scene,
    // as a window of a NovaOS program does: the layer surface asks for its
    // scene with the same global (nova-remote-scene-v1). A `Client` needs a
    // compositor, so this is checked on the source, as `close` is
    // (`window.rs`).

    /// `file`'s function `name`, up to the next function of its impl.
    fn function(file: &'static str, name: &str) -> &'static str {
        let start = file.find(&format!("fn {name}(")).unwrap_or_else(|| panic!("fn {name} is not in the file"));
        let rest = &file[start..];
        let end = rest[3..].find("\n    fn ").map_or(rest.len(), |e| e + 3);
        &rest[..end]
    }

    #[test]
    fn t58_a_layer_asks_for_its_scene() {
        let take = function(include_str!("mod.rs"), "take_scene");
        assert!(
            !take.contains("let Some(window) = &self.window else"),
            "a layer surface has no window: `take_scene` must not leave when there is none, or the widgets never \
             go by their scene:\n{take}"
        );
        assert!(
            take.contains("self.surface()") || take.contains("self.layer"),
            "the scene of the surface the app draws on, its window's or its layer's (`Client::surface`):\n{take}"
        );
    }

    #[test]
    fn t58_the_scene_is_asked_for_once_the_layer_is_open() {
        // `open_window` opens the layer surface instead of a window
        // (`open_layer`); the scene is asked for its surface after that,
        // at start and after a reconnect alike.
        for (file, source) in [("mod.rs", include_str!("mod.rs")), ("reconnect.rs", include_str!("reconnect.rs"))] {
            let open = source.find(".open_window(").unwrap_or_else(|| panic!("{file} opens the window"));
            let take = source.find(".take_scene(").unwrap_or_else(|| panic!("{file} asks for the scene"));
            assert!(open < take, "{file}: the surface (the layer's too) is open before its scene is asked for");
        }
    }

    #[test]
    fn input_covers_whole_pixels() {
        assert_eq!(pixels(RectF::new(10.5, 20.2, 100.0, 50.0)), (10, 20, 101, 51));
        assert_eq!(pixels(RectF::new(0.0, 0.0, 8.0, 8.0)), (0, 0, 8, 8));
    }
}
