// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Virtual monitors behave as real ones for Settings → Мониторы and
//! `nova-ctl output-set`: each offers its own size at 60 and 144 Hz and a
//! smaller size of the same shape, can vary its refresh, and changes mode
//! and scale by reallocating its buffer. They are `NovaOS Headless N` in
//! settings.json.

use crate::frame::clock::Redraw;
use super::{Screens, FRAME};
use crate::{
    frame::clock::OutputFrame,
    outputs::{
        control::{Monitor, Vrr},
        edid::Identity,
        modes::{self, Offered},
        settings_for, stand_in,
    },
    state::NovaState,
};
use nova_core::Rect;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            gles::{GlesRenderbuffer, GlesRenderer},
            Offscreen,
        },
    },
    output::{Mode, Scale},
    utils::{Buffer, Size},
};
use std::cell::RefCell;

/// The modes of a virtual monitor of `phys` pixels.
pub(super) fn offered(phys: (i32, i32)) -> Vec<Offered> {
    let size = (phys.0.clamp(1, u16::MAX as i32) as u16, phys.1.clamp(1, u16::MAX as i32) as u16);
    let half = ((size.0 / 4) * 2, (size.1 / 4) * 2);
    let mut list = vec![Offered { size, refresh_mhz: 60_000, preferred: true, clock_khz: 0 }, Offered { size, refresh_mhz: 144_000, preferred: false, clock_khz: 0 }];
    if half.0 >= 320 && half.1 >= 200 {
        list.push(Offered { size: half, refresh_mhz: 60_000, preferred: false, clock_khz: 0 });
    }
    match stand_in::get() {
        Some(s) => s.modes(list),
        None => list,
    }
}

pub(super) fn identity(output: &str) -> Identity {
    if let Some(s) = stand_in::get() {
        return s.identity.clone();
    }
    let serial = output.rsplit('-').next().unwrap_or("").to_string();
    Identity { make: "NovaOS".into(), model: "Headless".into(), serial, ..Default::default() }
}

/// The virtual monitors as [`Monitor`]s.
pub(super) fn list(screens: &Screens) -> Vec<Monitor> {
    screens
        .list
        .iter()
        .map(|s| Monitor {
            output: s.output.name(),
            identity: identity(&s.output.name()),
            modes: s.modes.clone(),
            current: Some(s.mode),
            scale: s.scale,
            vrr: if s.vrr { Vrr::On } else { Vrr::Off },
            vrr_policy: s.vrr_policy,
            wire: stand_in::get().map(|s| s.wire.clone()).unwrap_or_default(),
        })
        .collect()
}

/// Bring a virtual monitor to its settings: mode, scale, variable refresh,
/// and the others where they belong around it.
pub(super) fn reconfigure(screens: &mut Screens, renderer: &RefCell<GlesRenderer>, state: &mut NovaState, output: &str) -> Result<(), String> {
    let screen = screens.list.iter_mut().find(|s| s.output.name() == output).ok_or_else(|| format!("no monitor {output}"))?;
    let config = settings_for(state.settings.outputs(), &identity(output).key(), output).cloned();
    let wish = config.as_ref().and_then(|c| c.mode.as_deref()).map(modes::parse_mode).transpose()?;
    let mode = modes::pick_mode(&screen.modes, wish.as_ref()).unwrap_or(0);
    let picked = screen.modes[mode];
    let phys = (picked.size.0 as i32, picked.size.1 as i32);
    if phys != screen.phys {
        let size: Size<i32, Buffer> = phys.into();
        let buffer: GlesRenderbuffer = renderer.borrow_mut().create_buffer(Fourcc::Abgr8888, size).map_err(|e| format!("cannot allocate the buffer: {e:?}"))?;
        screen.buffer = buffer;
        screen.phys = phys;
    }
    screen.mode = mode;
    screen.scale = config.as_ref().and_then(|c| c.scale).filter(|s| *s > 0.0).unwrap_or(screen.base_scale);
    screen.vrr_policy = crate::outputs::vrr::policy(config.as_ref().and_then(|c| c.vrr));
    screen.vrr = screen.vrr_policy.wanted(state.wm.fullscreen_on(screen.id));
    let turn = crate::outputs::turn::chosen(config.as_ref().and_then(|c| c.transform.as_deref()), Some(screen.base_transform), output);
    let mode = Mode { size: phys.into(), refresh: picked.refresh_mhz as i32 };
    screen.output.change_current_state(Some(mode), Some(turn), Some(Scale::Fractional(screen.scale)), None);
    screen.damage = OutputDamageTracker::from_output(&screen.output);
    screen.age = 0;
    screen.frame = OutputFrame::new(FRAME);
    screen.frame.dirty = true;
    // Every monitor where it was, or right of the one before when it grew.
    let placed: Vec<nova_core::outputs::Placement> = screens
        .list
        .iter()
        .map(|s| {
            let size = crate::outputs::turn::logical_size(s.output.current_transform(), s.phys, s.scale);
            let at = settings_for(state.settings.outputs(), &identity(&s.output.name()).key(), &s.output.name()).and_then(|c| c.position).map(|[x, y]| (x, y));
            (size, at)
        })
        .collect();
    let positions = nova_core::outputs::arrange(&placed);
    for (k, s) in screens.list.iter_mut().enumerate() {
        let screen = Rect::new(positions[k].0, positions[k].1, placed[k].0 .0, placed[k].0 .1);
        if state.wm.screen(s.id) != screen {
            s.output.change_current_state(None, None, None, Some((screen.x.round() as i32, screen.y.round() as i32).into()));
            s.frame.dirty = true;
            state.output_changed(&s.output, screen);
        }
    }
    state.frame.redraw(Redraw::Outputs);
    Ok(())
}

/// Give virtual monitor `output` the size and scale of `spec` (as `nova-ctl
/// output-add` takes it) in place: it now offers modes of that size and
/// runs one, as a real monitor whose mode changed, so its windows stay on
/// it and the full-screen and maximized ones take the new size. This is
/// how Remote Navision follows a client's window resized.
pub(super) fn resize(screens: &mut Screens, renderer: &RefCell<GlesRenderer>, state: &mut NovaState, output: &str, spec: &str) -> Result<(), String> {
    let v = crate::outputs::parse_virtual(spec)?;
    let screen = screens.list.iter_mut().find(|s| s.output.name() == output).ok_or_else(|| format!("{output} is not a virtual monitor"))?;
    let phys = v.phys();
    screen.modes = offered(phys);
    screen.base_scale = v.scale;
    screen.base_transform = v.transform;
    screen.output.set_preferred(Mode { size: phys.into(), refresh: 60_000 });
    let wl_output = screen.output.clone();
    reconfigure(screens, renderer, state, output)?;
    // Smithay keeps every mode an output ran; the sizes it had before are
    // gone, so programs that bind it later are not offered them.
    let current = wl_output.current_mode();
    for mode in wl_output.modes().into_iter().filter(|m| m.size != phys.into() && Some(*m) != current) {
        wl_output.delete_mode(mode);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_monitors_offer_two_refreshes_and_a_smaller_size() {
        let list = offered((1920, 1080));
        assert_eq!(list.len(), 3);
        assert_eq!(modes::native_size(&list), Some((1920, 1080)));
        assert_eq!(crate::outputs::offer::refreshes(&list, (1920, 1080), 6), vec![144_000, 60_000]);
        assert_eq!(crate::outputs::offer::sizes(&list, 6), vec![(1920, 1080)], "960 across is no desktop");
        assert_eq!(crate::outputs::offer::sizes(&offered((3840, 2160)), 6), vec![(3840, 2160), (1920, 1080)]);
        assert_eq!(offered((400, 300)).len(), 2, "too small to halve");
        assert_eq!(identity("NOVA-HEADLESS-2").key(), "NovaOS Headless 2");
    }
}
