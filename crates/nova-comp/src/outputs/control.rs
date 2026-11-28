// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Changing a monitor's mode, scale and variable refresh while NovaOS
//! runs, from Settings → Мониторы or the control socket. The change goes
//! into settings.json under the monitor's key first, and the backend brings
//! the monitor to what the settings say ([`crate::backend::Backend::reconfigure`]),
//! the same way it lights one that was just plugged in. A new mode from
//! Settings is on trial until the user keeps it ([`super::trial`]); a
//! scale or refresh changed meanwhile joins the trial.

use super::{
    edid::Identity,
    entry_for, modes,
    page,
    trial::{self, Meets, Trial},
    OutputSettings,
};
use crate::frame::clock::Redraw;
use crate::state::NovaState;
use smithay::reexports::calloop::{
    timer::{TimeoutAction, Timer},
    RegistrationToken,
};
use std::{collections::BTreeMap, time::Instant};

/// Whether a monitor refreshes as frames come (FreeSync, Adaptive-Sync).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vrr {
    Unsupported,
    Off,
    On,
}

/// A lit monitor as its backend knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// Its connector: `HDMI-A-1`, `NOVA-HEADLESS-2`.
    pub output: String,
    pub identity: Identity,
    pub modes: Vec<modes::Offered>,
    /// The mode it runs, an index into `modes`.
    pub current: Option<usize>,
    pub scale: f64,
    pub vrr: Vrr,
    /// When it runs variable refresh, as its settings say ([`super::vrr`]).
    pub vrr_policy: super::vrr::VrrPolicy,
    /// The cable to it ([`super::link`]).
    pub wire: super::link::Wire,
}

impl Monitor {
    /// The settings.json key of this monitor ([`super::entry_for`]).
    pub fn key(&self) -> String {
        self.identity.key()
    }

    pub fn current_mode(&self) -> Option<modes::Offered> {
        self.current.and_then(|i| self.modes.get(i).copied())
    }
}

/// What the control socket changes of a monitor at once
/// ([`NovaState::configure_output`]): each part given is applied.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Configure<'a> {
    pub mode: Option<&'a str>,
    pub scale: Option<f64>,
    pub vrr: Option<super::vrr::VrrPolicy>,
    pub transform: Option<&'a str>,
}

/// One change to a monitor.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// `scale`: the scale that goes with the new size, when the change
    /// is to keep things as large as they are ([`super::density::carried`]).
    Mode { size: (u16, u16), refresh_mhz: u32, scale: Option<f64> },
    /// Back to what the monitor itself prefers.
    PreferredMode,
    /// The automatic mode again: native size at its highest refresh.
    BestMode,
    Scale(f64),
    Vrr(super::vrr::VrrPolicy),
    /// The picture turned ([`super::turn`]).
    Transform(smithay::utils::Transform),
}

impl Change {
    fn apply(&self, entry: &mut OutputSettings) {
        match self {
            Change::Mode { size, refresh_mhz, scale } => {
                entry.mode = Some(modes::mode_string(*size, *refresh_mhz));
                if scale.is_some() {
                    entry.scale = *scale;
                }
            }
            Change::PreferredMode => entry.mode = Some("preferred".into()),
            Change::BestMode => entry.mode = None,
            Change::Scale(s) => entry.scale = Some(*s),
            Change::Vrr(policy) => entry.vrr = Some(super::vrr::VrrSetting::of(*policy)),
            Change::Transform(t) => entry.transform = Some(super::turn::name(*t).into()),
        }
    }

    fn is_mode(&self) -> bool {
        matches!(self, Change::Mode { .. } | Change::PreferredMode | Change::BestMode)
    }
}

/// Put back what `key` held: an entry, or none.
fn restore(outputs: &mut BTreeMap<String, OutputSettings>, key: &str, before: Option<OutputSettings>) {
    match before {
        Some(entry) => outputs.insert(key.to_string(), entry),
        None => outputs.remove(key),
    };
}

/// The mode on trial and what Settings shows; the monitors themselves
/// come from [`NovaState::backend`].
#[derive(Default)]
pub struct Displays {
    trial: Option<Trial>,
    /// The monitor Settings → Мониторы shows (its connector); `None`: the
    /// one Settings is open on.
    chosen: Option<String>,
    /// What the backend said last ([`NovaState::refresh_monitors`]): read
    /// while a frame is drawn, when the backend itself is busy drawing.
    monitors: Vec<Monitor>,
    /// The countdown of the trial.
    tick: Option<RegistrationToken>,
    /// The menu of sizes or refresh rates open in Settings → Мониторы.
    menu: Option<nova_settings::MonitorMenu>,
}

impl NovaState {
    /// A monitor's mode is on trial: Settings ask to keep it.
    pub(crate) fn trial_on(&self) -> bool {
        self.displays.trial.is_some()
    }

    /// The menu open in Settings → Мониторы.
    pub(crate) fn monitor_menu(&self) -> Option<nova_settings::MonitorMenu> {
        self.displays.menu
    }

    /// Opens a menu of Settings → Мониторы, or closes it (`None`).
    pub(crate) fn set_monitor_menu(&mut self, menu: Option<nova_settings::MonitorMenu>) {
        self.displays.menu = menu;
        self.frame.redraw(Redraw::Settings);
    }

    /// Settings → Мониторы shows monitor `i` of [`Self::monitors`].
    pub fn choose_monitor(&mut self, i: usize) {
        self.displays.menu = None;
        self.displays.chosen = self.monitors().get(i).map(|m| m.output.clone());
        self.frame.redraw(Redraw::Outputs);
    }

    /// The monitors as the backend last told ([`Self::refresh_monitors`]).
    pub fn monitors(&self) -> Vec<Monitor> {
        self.displays.monitors.clone()
    }

    /// Monitor `output` turned variable refresh on or off by itself, as a
    /// fullscreen window came or went ([`super::vrr`]): what the monitors
    /// tell says so, without asking the backend in the middle of its frame.
    pub fn vrr_switched(&mut self, output: &str, on: bool) {
        if let Some(m) = self.displays.monitors.iter_mut().find(|m| m.output == output && m.vrr != Vrr::Unsupported) {
            m.vrr = if on { Vrr::On } else { Vrr::Off };
        }
    }

    /// Ask the backend again. Called once its monitors changed — plugged,
    /// unplugged, reconfigured — and never while it draws a frame.
    pub fn refresh_monitors(&mut self) {
        if let Some(backend) = self.backend.clone() {
            self.displays.monitors = backend.monitors();
            self.frame.redraw(Redraw::Outputs);
        }
    }

    /// The monitor Settings → Мониторы is about: the chosen one, else the
    /// one Settings is open on, else the first.
    pub fn settings_monitor(&self, monitors: &[Monitor]) -> Option<usize> {
        let here = self.shell.panel_output().and_then(|o| self.wm.desktop().output(o)).map(|o| o.name.clone());
        let by = |name: &Option<String>| name.as_ref().and_then(|n| monitors.iter().position(|m| &m.output == n));
        by(&self.displays.chosen).or_else(|| by(&here)).or((!monitors.is_empty()).then_some(0))
    }

    /// Change a monitor and bring it there. `trial`: a new mode waits for
    /// the user to keep it, and goes back by itself otherwise; without it
    /// the change is saved at once.
    pub fn change_output(&mut self, output: &str, change: Change, trial: bool) -> Result<(), String> {
        let backend = self.backend.clone().ok_or("this backend has no monitors to change")?;
        self.refresh_monitors();
        let monitor = self.monitors().into_iter().find(|m| m.output == output).ok_or_else(|| format!("no monitor {output}"))?;
        if let Change::Scale(s) = change {
            if !(0.5..=4.0).contains(&s) {
                return Err(format!("a scale is 0.5 to 4, not {s}"));
            }
        }
        if let Change::Mode { size, refresh_mhz, scale } = change {
            if !monitor.modes.iter().any(|m| m.size == size && m.refresh_mhz == refresh_mhz) {
                return Err(format!("{output} has no mode {}", modes::mode_string(size, refresh_mhz)));
            }
            // The mode it runs, chosen again in Settings: nothing to try.
            let runs = monitor.current_mode().is_some_and(|c| c.size == size && c.refresh_mhz == refresh_mhz);
            if trial && runs && scale.is_none_or(|s| s == monitor.scale) {
                return Ok(());
            }
        }
        let on_trial = trial && change.is_mode();
        // Only «Оставить» keeps a trial, so a mode that shows nothing
        // cannot be kept by a click made blind (`trial::meets`).
        let joins = match trial::meets(self.displays.trial.as_ref(), output, on_trial) {
            Meets::Joins => true,
            Meets::Reverts => {
                self.revert_output_mode();
                false
            }
            Meets::Leaves | Meets::Nothing => false,
        };
        let key = if monitor.key().is_empty() { output.to_string() } else { monitor.key() };
        let now = self.settings.outputs().get(&key).cloned();
        change.apply(entry_for(self.settings.outputs_mut(), &monitor.key(), output));
        tracing::info!(%output, ?change, "monitor change");
        let result = backend.reconfigure(self, output);
        self.refresh_monitors();
        if let Err(err) = result {
            tracing::warn!(%output, %err, "the monitor refused the change");
            self.restore_entry(&key, now);
            let _ = backend.reconfigure(self, output);
            self.refresh_monitors();
            self.frame.redraw(Redraw::Outputs);
            return Err(err);
        }
        if joins {
            if let Some(t) = &mut self.displays.trial {
                t.renew(Instant::now());
            }
            self.arm_trial_tick();
        } else if on_trial {
            self.displays.trial = Some(Trial::new(output.to_string(), key, now, page::mode_label(&monitor), Instant::now()));
            self.arm_trial_tick();
        } else {
            self.save_settings();
        }
        self.frame.redraw(Redraw::Outputs);
        Ok(())
    }

    /// The other mode of the trial on screen: the new one and the one
    /// before take turns, for the user to compare them on the same screen.
    /// A modeset: the monitor may blank for a moment. Counts down afresh.
    pub fn flip_output_mode(&mut self) {
        let Some(backend) = self.backend.clone() else { return };
        let Some((output, key)) = self.displays.trial.as_ref().map(|t| (t.output.clone(), t.key.clone())) else { return };
        self.refresh_monitors();
        let label = self.monitors().iter().find(|m| m.output == output).map(page::mode_label).unwrap_or_default();
        let shown = self.settings.outputs().get(&key).cloned();
        let Some(trial) = &mut self.displays.trial else { return };
        let next = trial.flip(shown, label, Instant::now());
        tracing::info!(%output, before = trial.showing_before, "comparing modes: flipped");
        self.restore_entry(&key, next);
        if let Err(err) = backend.reconfigure(self, &output) {
            // The countdown still runs: silence takes it back to the mode before.
            tracing::warn!(%output, %err, "the monitor refused the other mode");
            self.toast(format!("Монитор не принял режим: {err}"));
        }
        self.refresh_monitors();
        self.arm_trial_tick();
        self.frame.redraw(Redraw::Outputs);
    }



    /// A click in Settings → Мониторы on the monitor shown: `pick` says
    /// what it changes. A new mode goes on trial.
    pub fn settings_monitor_click(&mut self, pick: impl FnOnce(&Monitor) -> Option<Change>) {
        let monitors = self.monitors();
        let Some(m) = self.settings_monitor(&monitors).map(|i| &monitors[i]) else { return };
        let Some(change) = pick(m) else { return };
        let trial = change.is_mode();
        if let Err(err) = self.change_output(&m.output, change, trial) {
            self.toast(format!("Монитор не принял изменение: {err}"));
        }
    }

    /// The trial of `output`, as Settings shows it.
    pub fn trial_shown(&self, output: &str) -> Option<page::TrialShown> {
        let t = self.displays.trial.as_ref().filter(|t| t.output == output)?;
        Some(page::TrialShown { left: t.seconds_left(Instant::now()), showing_before: t.showing_before, other: t.hidden.label.clone() })
    }

    /// The control socket's change: `mode` `WxH@HZ` (the nearest refresh
    /// of that size), `WxH`, `preferred` or `auto`; each part is applied
    /// and saved at once, without a trial.
    pub fn configure_output(&mut self, output: &str, change: Configure<'_>) -> Result<(), String> {
        let Configure { mode, scale, vrr, transform } = change;
        let transform = transform.map(super::turn::parse).transpose()?;
        if let Some(mode) = mode {
            let change = match mode.trim() {
                "auto" => Change::BestMode,
                "preferred" => Change::PreferredMode,
                spec => {
                    let wish = modes::parse_mode(spec)?;
                    let monitor = self.monitors().into_iter().find(|m| m.output == output).ok_or_else(|| format!("no monitor {output}"))?;
                    let i = modes::candidates(&monitor.modes, Some(&wish)).into_iter().next().filter(|&i| matches!(wish, modes::ModeWish::Size { size, .. } if monitor.modes[i].size == size));
                    let m = i.map(|i| monitor.modes[i]).ok_or_else(|| format!("{output} has no mode {spec}"))?;
                    Change::Mode { size: m.size, refresh_mhz: m.refresh_mhz, scale: None }
                }
            };
            self.change_output(output, change, false)?;
        }
        if let Some(scale) = scale {
            self.change_output(output, Change::Scale(scale), false)?;
        }
        if let Some(policy) = vrr {
            self.change_output(output, Change::Vrr(policy), false)?;
        }
        if let Some(t) = transform {
            self.change_output(output, Change::Transform(t), false)?;
        }
        Ok(())
    }

    /// Save the settings with the monitor on trial as it was before: a mode
    /// nobody kept never reaches the disk, even when another monitor's
    /// change is saved meanwhile.
    fn save_settings(&self) {
        let Some(t) = &self.displays.trial else { return self.settings.save() };
        let mut settings = self.settings.clone();
        restore(settings.outputs_mut(), &t.key, t.before.clone());
        settings.save();
    }

    /// «Оставить»: the mode on trial stays, and is saved.
    pub fn keep_output_mode(&mut self) {
        if self.displays.trial.take().is_some() {
            self.settings.save();
        }
        self.disarm_trial_tick();
        self.frame.redraw(Redraw::Outputs);
    }

    /// «Вернуть», or the trial ran out: back to the mode before it.
    pub fn revert_output_mode(&mut self) {
        self.disarm_trial_tick();
        let Some(trial) = self.displays.trial.take() else { return };
        tracing::info!(output = %trial.output, "the new mode was not kept: going back");
        self.restore_entry(&trial.key, trial.before);
        // Something else saved meanwhile may have written the trial's entry.
        self.settings.save();
        if let Some(backend) = self.backend.clone() {
            if let Err(err) = backend.reconfigure(self, &trial.output) {
                tracing::warn!(output = %trial.output, %err, "cannot go back to the mode before");
            }
            self.refresh_monitors();
        }
        self.frame.redraw(Redraw::Outputs);
    }

    fn restore_entry(&mut self, key: &str, before: Option<OutputSettings>) {
        restore(self.settings.outputs_mut(), key, before);
    }

    /// Redraw the countdown each second; revert at the deadline.
    fn arm_trial_tick(&mut self) {
        self.disarm_trial_tick();
        let Some(trial) = &self.displays.trial else { return };
        let at = trial.next_tick(Instant::now());
        let token = self.loop_handle.insert_source(Timer::from_deadline(at), |_, _, state| {
            state.displays.tick = None;
            let now = Instant::now();
            match &state.displays.trial {
                Some(trial) if now >= trial.deadline => state.revert_output_mode(),
                Some(_) => {
                    state.frame.redraw(Redraw::Outputs);
                    state.arm_trial_tick();
                }
                None => {}
            }
            TimeoutAction::Drop
        });
        match token {
            Ok(token) => self.displays.tick = Some(token),
            // Without a countdown nothing would take the mode back: do it now.
            Err(err) => {
                tracing::warn!(error = %err.error, "cannot time the new mode's trial");
                self.revert_output_mode();
            }
        }
    }

    fn disarm_trial_tick(&mut self) {
        if let Some(token) = self.displays.tick.take() {
            self.loop_handle.remove(token);
        }
    }
}
