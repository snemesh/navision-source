// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A new tab's screen opening in a circle over the tab before it, as
//! NovaOS opens it (`nova_shell_live::windows::tab_reveal`): the server
//! tells when it started (`WinStart::TabReveal`), this side times it on
//! its own clock from there and cuts the windows' pictures with the
//! circle ([`Drawn::masks`](super::Drawn::masks)): the new tab's inside
//! it, the tab's before, kept from the model before, outside it, dimming.

use super::LocalWindows;
use nova_core::WindowId;
use nova_remote_protocol::scene::local::windows::RestWindow;
use nova_remote_protocol::scene::Place;
use nova_remote_protocol::surface::SurfaceId;
use nova_shell_live::windows::tab_reveal::{self, Cut, Side};
use nova_shell_ui::{tab_bar, WinInfo};
use nova_theme::Theme;
use std::time::Instant;

/// A new tab's screen opening.
#[derive(Debug)]
pub(super) struct Revealing {
    id: WindowId,
    /// The server's number for it: told again, it goes on as it goes.
    event: u32,
    /// When it was told here, and how far in it was then (ms of motion).
    told: Instant,
    ago_ms: u32,
    /// The tab shown before, as the model before had it.
    under: Option<RestWindow>,
}

impl Revealing {
    /// Seconds of motion into it at `now`.
    fn at(&self, now: Instant) -> f32 {
        tab_reveal::told(self.ago_ms, now.saturating_duration_since(self.told))
    }
}

impl LocalWindows {
    /// The server told window `id`'s screen opens (`event`, `ago_ms` in)
    /// at `at`, `old` the windows before: it opens here, unless it is the
    /// one opening already, over, with less motion, or of no tab here.
    pub(super) fn reveal(&mut self, id: WindowId, event: u32, ago_ms: u32, old: &[RestWindow], at: Instant) {
        if self.revealing.as_ref().is_some_and(|r| r.event == event) {
            return;
        }
        let Some(rest) = self.model.iter().flat_map(|m| &m.windows).find(|w| w.id == id) else { return };
        if !self.motion || !rest.tabs.iter().any(|(t, _)| *t == id) || tab_reveal::told(ago_ms, Default::default()) >= tab_reveal::SECS {
            return;
        }
        let under = old.iter().find(|w| w.id != id && rest.tabs.iter().any(|(t, _)| *t == w.id)).cloned();
        self.revealing = Some(Revealing { id, event, told: at, ago_ms, under });
    }

    /// Whether the screen still opens at `now`; once open, it is let go.
    pub(super) fn step_reveal(&mut self, now: Instant) -> bool {
        let opening = self.motion && self.revealing.as_ref().is_some_and(|r| r.at(now) < tab_reveal::SECS);
        if !opening {
            self.revealing = None;
        }
        opening
    }

    /// The circle at `now` over the posed windows: the new tab's pictures
    /// cut inside it, the tab before's put under them, cut outside it.
    pub(super) fn cut(&mut self, theme: &Theme, posed: &mut [(WinInfo, Vec<Place>)], now: Instant) {
        self.cuts.clear();
        let Some(r) = &self.revealing else { return };
        let k = tab_reveal::open(r.at(now));
        let Some((info, places)) = posed.iter_mut().find(|(w, _)| w.id == r.id) else { return };
        let Some(rest) = self.model.iter().flat_map(|m| &m.windows).find(|w| w.id == r.id) else { return };
        let Some(i) = rest.tabs.iter().position(|(t, _)| *t == r.id) else { return };
        let Some(tab) = tab_bar(theme, info.frame, rest.tabs.len()).tabs.get(i).copied() else { return };
        let roots = rest.surfaces.iter().find(|s| s.root).map(|s| s.surface);
        let Some(content) = places.iter().find(|p| Some(p.surface) == roots).map(|p| p.rect) else { return };
        if k >= 1.0 {
            return;
        }
        let circle = tab_reveal::circle(content, tab.x + tab.w / 2.0, k);
        let inside = Cut { circle, side: Side::Inside };
        self.cuts.extend(places.iter().map(|p| (p.surface, inside)));
        let Some(under) = &r.under else { return };
        let outside = Cut { circle, side: Side::Outside };
        let (cx, cy) = (info.frame.x + rest.content.0, info.frame.y + rest.content.1);
        let radius = places.iter().find(|p| Some(p.surface) == roots).map_or(0.0, |p| p.radius);
        let before: Vec<Place> = under
            .surfaces
            .iter()
            .map(|s| Place {
                window: r.id,
                surface: s.surface,
                rect: nova_anim::RectF::new(cx + s.at.0, cy + s.at.1, s.size.0, s.size.1),
                radius: if s.root { radius } else { 0.0 },
                alpha: tab_reveal::dim(k) * info.alpha,
            })
            .collect();
        self.cuts.extend(before.iter().map(|p| (p.surface, outside)));
        places.splice(0..0, before);
    }

    pub(super) fn masks(&self) -> Vec<(SurfaceId, Cut)> {
        self.cuts.clone()
    }
}
