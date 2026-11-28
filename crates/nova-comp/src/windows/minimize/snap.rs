// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The flying windows on the GPU: a window is drawn once, alone with its
//! frame and shadow, into a texture of its own ([`Snaps`], one set per
//! output's canvas, at its scale), and that picture flies at each pose
//! ([`super::flight`]). A snapshot lives as long as its flight.

use crate::render::{picture, Chrome, NovaElement, Picture};
use crate::state::NovaState;
use nova_core::{OutputId, Rect};
use smithay::backend::renderer::gles::GlesRenderer;

/// Pictures of flying windows drawn for one output.
#[derive(Default)]
pub struct Snaps {
    list: Vec<Snap>,
}

struct Snap {
    /// The flight it is for ([`nova_shell_live::windows::minimize::Flight::key`]).
    key: u64,
    picture: Picture,
}

/// The flying windows over `output` (first = topmost): each one's picture
/// where its flight is now. A picture is drawn the first time its flight
/// is seen here; those whose flights ended are let go.
pub fn flight_elements(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64) -> Vec<NovaElement> {
    let flights = &state.shell.flights();
    let mut snaps = std::mem::take(&mut chrome.snaps);
    snaps.list.retain(|s| flights.flying(s.key) && s.picture.scale == scale);
    let screen = state.wm.screen(output);
    let mut out = Vec::new();
    for flight in flights.iter().rev() {
        let pose = flights.pose(flight);
        if pose.alpha <= 0.0 || !overlaps(pose.rect, screen) {
            continue;
        }
        if !snaps.list.iter().any(|s| s.key == flight.key) {
            match picture(renderer, chrome, state, &flight.picture, scale) {
                Ok(picture) => snaps.list.push(Snap { key: flight.key, picture }),
                Err(err) => {
                    tracing::warn!(%err, "no picture of a flying window");
                    continue;
                }
            }
        }
        let Some(snap) = snaps.list.iter().find(|s| s.key == flight.key) else { continue };
        let rect = Rect::new(pose.rect.x - screen.x, pose.rect.y - screen.y, pose.rect.w, pose.rect.h);
        out.push(snap.picture.element(renderer, rect, pose.alpha, scale));
    }
    chrome.snaps = snaps;
    out
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}
