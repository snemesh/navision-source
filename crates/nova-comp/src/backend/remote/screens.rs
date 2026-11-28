// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The client's screens as the server's monitors: each becomes a virtual
//! monitor of the headless backend underneath, at the screen's size in
//! points and its scale, plugged in and out as a real one is, so windows
//! move and the shell lays out as on hotplug. New ones are plugged in
//! before the old ones go, so the desktop is never without a monitor. A
//! screen that only changed its size or scale keeps its monitor, which
//! changes mode as a real one does.
//!
//! The client knows only its own screens, so it tells positions in its
//! own layout: its screens side by side from (0, 0), left to right in the
//! order it named them. [`Screens::to_layout`] puts such a point where the
//! server put that screen's monitor.

use crate::ipc::Plug;
use nova_remote_protocol::hello::Screen;

/// What showing screens needs of the backend underneath: its monitors by
/// name, plugging one in or out (`nova-ctl output-add`/`output-remove`)
/// and giving one another size ([`Plug::Resize`]).
pub(super) trait Monitors {
    fn outputs(&self) -> Vec<String>;
    fn plug(&mut self, plug: Plug) -> Result<(), String>;
}

/// A client's screen and the monitor that stands for it.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    screen: String,
    spec: String,
    output: String,
}

#[derive(Debug, Default)]
pub(super) struct Screens {
    shown: Vec<Shown>,
    /// The client's layout: each screen it named, in order, with its width
    /// in points.
    layout: Vec<(String, f64)>,
}

/// A monitor of `screen`'s size and scale, as `nova-ctl output-add` takes it.
fn spec(screen: &Screen) -> String {
    let scale = if screen.scale.is_finite() { screen.scale.clamp(0.25, 8.0) } else { 1.0 };
    format!("{}x{}@{scale}", screen.width.max(1), screen.height.max(1))
}

impl Screens {
    /// Each screen shown, with the monitor that stands for it.
    pub fn shown(&self) -> impl Iterator<Item = (&str, &str)> {
        self.shown.iter().map(|s| (s.screen.as_str(), s.output.as_str()))
    }

    /// Make the monitors the client's `screens`. Monitors that stand for the
    /// same screen at the same size stay, at another size they take it in
    /// place; an empty list changes nothing.
    pub fn show(&mut self, screens: &[Screen], monitors: &mut dyn Monitors) {
        if screens.is_empty() {
            return;
        }
        self.layout = screens.iter().map(|s| (s.id.clone(), f64::from(s.width.max(1)))).collect();
        let wanted: Vec<(String, String)> = screens.iter().map(|s| (s.id.clone(), spec(s))).collect();
        if wanted.iter().map(|(id, spec)| (id, spec)).eq(self.shown.iter().map(|s| (&s.screen, &s.spec))) {
            return;
        }
        let before = monitors.outputs();
        let mut shown = Vec::new();
        for (screen, spec) in wanted {
            if let Some(same) = self.shown.iter().find(|s| s.screen == screen && s.spec == spec) {
                shown.push(same.clone());
                continue;
            }
            // The same screen at another size or scale (the client's window
            // resized): its monitor changes mode in place, so the windows on
            // it stay there. Unplugged and plugged in for every step, they
            // would move to another monitor and back and lose their output.
            if let Some(same) = self.shown.iter().find(|s| s.screen == screen) {
                let output = same.output.clone();
                match monitors.plug(Plug::Resize { name: output.clone(), spec: spec.clone() }) {
                    Ok(()) => {
                        tracing::debug!(%screen, %spec, %output, "remote: a client's screen is resized");
                        shown.push(Shown { screen, spec, output });
                        continue;
                    }
                    Err(err) => tracing::warn!(%screen, %spec, %output, %err, "remote: a monitor keeps its size, another stands for the screen"),
                }
            }
            let had = monitors.outputs();
            match monitors.plug(Plug::Add(spec.clone())) {
                Ok(()) => {
                    let output = monitors.outputs().into_iter().find(|o| !had.contains(o)).unwrap_or_default();
                    tracing::info!(%screen, %spec, %output, "remote: a client's screen is a monitor");
                    shown.push(Shown { screen, spec, output });
                }
                Err(err) => tracing::warn!(%screen, %spec, %err, "remote: a client's screen cannot be a monitor"),
            }
        }
        if shown.is_empty() {
            return;
        }
        // Every monitor that stands for no screen now goes: the ones of the
        // client before, and the one the server started with.
        for output in before.into_iter().filter(|o| !shown.iter().any(|s| &s.output == o)) {
            if let Err(err) = monitors.plug(Plug::Remove(output.clone())) {
                tracing::warn!(%output, %err, "remote: a monitor stays");
            }
        }
        self.shown = shown;
    }

    /// Where point (`x`, `y`) of the client's layout is on the server's: at
    /// the same place on the monitor of the screen it falls in (left of the
    /// first is the first's, right of the last the last's), whose top left
    /// `at` tells. A screen with no monitor leaves the point as it is.
    pub fn to_layout(&self, (x, y): (f64, f64), at: impl Fn(&str) -> Option<(f64, f64)>) -> (f64, f64) {
        let mut left = 0.0;
        for (i, (screen, width)) in self.layout.iter().enumerate() {
            if x < left + width || i + 1 == self.layout.len() {
                let origin = self.shown.iter().find(|s| &s.screen == screen).and_then(|s| at(&s.output));
                return origin.map_or((x, y), |(ox, oy)| (ox + x - left, oy + y));
            }
            left += width;
        }
        (x, y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_is_a_monitor_of_its_points_and_scale() {
        let screen = Screen { id: "a".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 0, primary: true };
        assert_eq!(spec(&screen), "1512x982@2");
        assert!(crate::outputs::parse_virtual(&spec(&screen)).is_ok());
        let odd = Screen { scale: f64::NAN, width: 0, ..screen };
        assert!(crate::outputs::parse_virtual(&spec(&odd)).is_ok(), "{}", spec(&odd));
    }

    /// Monitors named as the headless backend names them, with what was done.
    #[derive(Default)]
    struct Fake {
        outputs: Vec<String>,
        next: u32,
        done: Vec<String>,
    }

    impl Monitors for Fake {
        fn outputs(&self) -> Vec<String> {
            self.outputs.clone()
        }

        fn plug(&mut self, plug: Plug) -> Result<(), String> {
            match plug {
                Plug::Add(spec) => {
                    self.next += 1;
                    self.outputs.push(format!("HEADLESS-{}", self.next));
                    self.done.push(format!("add {spec}"));
                }
                Plug::Remove(name) => {
                    self.outputs.retain(|o| *o != name);
                    self.done.push(format!("remove {name}"));
                }
                Plug::Resize { name, spec } => self.done.push(format!("resize {name} {spec}")),
            }
            Ok(())
        }
    }

    fn screen(id: &str, width: u32) -> Screen {
        Screen { id: id.into(), width, height: 800, scale: 2.0, refresh_mhz: 60_000, primary: false }
    }

    #[test]
    fn a_point_of_the_clients_layout_goes_to_its_screens_monitor() {
        let mut fake = Fake { outputs: vec!["HEADLESS-0".into()], ..Default::default() };
        let mut screens = Screens::default();
        // The server put the monitors right of the one it started with.
        let at = |o: &str| match o {
            "HEADLESS-1" => Some((1280.0, 0.0)),
            "HEADLESS-2" => Some((2480.0, 0.0)),
            _ => None,
        };
        assert_eq!(screens.to_layout((5.0, 6.0), at), (5.0, 6.0), "no screens yet: as it is");
        screens.show(&[screen("a", 1200), screen("b", 1000)], &mut fake);
        assert_eq!(screens.to_layout((715.0, 752.0), at), (1995.0, 752.0));
        assert_eq!(screens.to_layout((1200.0, 10.0), at), (2480.0, 10.0), "the second screen starts at the first's width");
        assert_eq!(screens.to_layout((-3.0, 10.0), at), (1277.0, 10.0), "left of all: the first's");
        assert_eq!(screens.to_layout((2500.0, 10.0), at), (3780.0, 10.0), "right of all: the last's");
        assert_eq!(screens.to_layout((5.0, 6.0), |_| None), (5.0, 6.0), "a monitor not found: as it is");
    }

    #[test]
    fn new_screens_are_plugged_in_before_the_old_monitors_go() {
        let mut fake = Fake { outputs: vec!["HEADLESS-0".into()], ..Default::default() };
        let mut screens = Screens::default();
        screens.show(&[screen("a", 1200), screen("b", 1000)], &mut fake);
        assert_eq!(fake.done, ["add 1200x800@2", "add 1000x800@2", "remove HEADLESS-0"]);
        assert_eq!(fake.outputs, ["HEADLESS-1", "HEADLESS-2"]);
        // The same screens again change nothing; a new screen comes before
        // the one gone goes.
        fake.done.clear();
        screens.show(&[screen("a", 1200), screen("b", 1000)], &mut fake);
        assert!(fake.done.is_empty());
        screens.show(&[screen("a", 1200), screen("c", 900)], &mut fake);
        assert_eq!(fake.done, ["add 900x800@2", "remove HEADLESS-2"]);
        // No screens (a client that has none yet) leave the monitors be.
        fake.done.clear();
        screens.show(&[], &mut fake);
        assert!(fake.done.is_empty());
    }

    #[test]
    fn a_screen_resized_resizes_its_monitor_in_place() {
        let mut fake = Fake { outputs: vec!["HEADLESS-0".into()], ..Default::default() };
        let mut screens = Screens::default();
        screens.show(&[screen("a", 1200), screen("b", 1000)], &mut fake);
        fake.done.clear();
        // The client's window drawn wider, step by step: the same monitor
        // takes each size, none is plugged in or out, so windows stay on it.
        for width in [1210, 1230, 1260] {
            screens.show(&[screen("a", width), screen("b", 1000)], &mut fake);
        }
        assert_eq!(fake.done, ["resize HEADLESS-1 1210x800@2", "resize HEADLESS-1 1230x800@2", "resize HEADLESS-1 1260x800@2"]);
        assert_eq!(fake.outputs, ["HEADLESS-1", "HEADLESS-2"]);
        assert_eq!(screens.shown().collect::<Vec<_>>(), [("a", "HEADLESS-1"), ("b", "HEADLESS-2")]);
        // Another scale is the same screen too.
        fake.done.clear();
        let sharper = Screen { scale: 1.0, ..screen("b", 1000) };
        screens.show(&[screen("a", 1260), sharper], &mut fake);
        assert_eq!(fake.done, ["resize HEADLESS-2 1000x800@1"]);
    }
}
