// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Xwayland's scale is set once, when it starts, for all its X11 apps
//! (`launch.rs`): X11 has no way to tell a running app that its screen got
//! denser. When the primary monitor's scale changes under running X11
//! apps, they keep their size (NovaOS scales what they draw), but are drawn
//! at the old resolution: blurry when the scale grew, soft when it shrank.
//! NovaOS says which apps need a restart for that; the Xwayland after the
//! last of them closes (`idle.rs`) starts at the new scale.

use crate::state::NovaState;

/// How many apps the note names; more are counted.
const NAMED: usize = 3;

impl NovaState {
    /// The scale X11 apps draw at: the running Xwayland's, else the one the
    /// next will start at.
    pub(super) fn x11_scale(&self) -> f64 {
        self.xwayland.instance.as_ref().map_or_else(|| self.wm.primary_scale(), |i| i.scale)
    }

    /// An output changed: if the primary one's scale moved away from the
    /// running Xwayland's, the user hears which X11 apps to restart.
    pub fn x11_scale_check(&mut self) {
        let primary = self.wm.primary_scale();
        let Some(instance) = self.xwayland.instance.as_mut() else { return };
        if instance.seen == primary {
            return;
        }
        instance.seen = primary;
        if instance.scale == primary {
            return;
        }
        let mut apps: Vec<String> = self
            .wm
            .windows()
            .filter(|(_, w)| w.x11_surface().is_some())
            .map(|(id, _)| self.wm.app_id(id).to_owned())
            .filter(|a| !a.is_empty())
            .collect();
        apps.sort();
        apps.dedup();
        tracing::info!(xwayland = instance.scale, primary, ?apps, "the monitor's scale changed under X11 apps; they are sharp again after a restart");
        if let Some(text) = restart_note(&apps) {
            self.toast(text);
        }
    }
}

/// What the user is told about the X11 apps that run now; nothing when none do.
fn restart_note(apps: &[String]) -> Option<String> {
    let (first, rest) = apps.split_at(apps.len().min(NAMED));
    if first.is_empty() {
        return None;
    }
    let mut names = first.join(", ");
    if !rest.is_empty() {
        names += &format!(" и ещё {}", rest.len());
    }
    Some(format!("Перезапустите для чёткости при новом масштабе: {names}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_names_a_few_apps_and_counts_the_rest() {
        let apps = |n: &[&str]| n.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(restart_note(&[]), None, "no X11 app, nothing to say");
        assert_eq!(restart_note(&apps(&["xterm"])).unwrap(), "Перезапустите для чёткости при новом масштабе: xterm");
        assert_eq!(
            restart_note(&apps(&["a", "b", "c", "d", "e"])).unwrap(),
            "Перезапустите для чёткости при новом масштабе: a, b, c и ещё 2"
        );
    }
}
