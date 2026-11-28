// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Мониторы as data: what the page shows for one monitor — its
//! name, the sizes, refresh rates and scales it can choose from, variable
//! refresh, the colour each mode goes out in — and which change a click
//! on each choice means.

use super::{
    control::{Change, Monitor, Vrr},
    density::{self, MIN_WIDTH},
    link,
    modes::{self, SCALES},
    offer::{self, hz},
    vrr::VrrPolicy,
};

/// At most this many sizes and refresh rates are offered.
const SIZES: usize = 6;
const REFRESHES: usize = 6;

/// What the page shows: the section's model, made here.
pub use nova_settings::DisplaysModel as Page;

/// A mode on trial as Settings shows it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrialShown {
    /// Seconds left before it goes back by itself.
    pub left: u32,
    /// The mode before is on screen (flipped back to compare).
    pub showing_before: bool,
    /// The other mode of the comparison ([`mode_label`]).
    pub other: String,
}

/// How Settings names the mode a monitor runs: `3840×2160, 120 Гц, 150 %`.
pub fn mode_label(m: &Monitor) -> String {
    let percent = (m.scale * 100.0).round();
    match m.current_mode() {
        Some(c) => format!("{}×{}, {} Гц, {percent} %", c.size.0, c.size.1, hz(c.refresh_mhz)),
        None => format!("{percent} %"),
    }
}

/// The colour mode `o` goes out in, as a caption; empty when not known.
fn color_word(m: &Monitor, o: &modes::Offered) -> String {
    match link::color(&m.identity.link, &m.wire, o.size, o.refresh_mhz, o.clock_khz) {
        link::Color::Full => "полный цвет".into(),
        link::Color::Reduced => "цвет 4:2:0".into(),
        link::Color::Unknown => String::new(),
    }
}

/// The offered mode of `size` at whole `hz`.
fn offered_at(m: &Monitor, size: (u16, u16), mhz: u32) -> Option<modes::Offered> {
    m.modes.iter().filter(|o| o.size == size && hz(o.refresh_mhz) == hz(mhz)).max_by_key(|o| o.refresh_mhz).copied()
}

/// The sizes worth offering ([`offer::sizes`]), and the one it runs if
/// that is another (set by `nova-ctl output-set` or in settings.json).
fn size_list(m: &Monitor) -> Vec<(u16, u16)> {
    let mut list = offer::sizes(&m.modes, SIZES);
    if let Some(current) = m.current_mode().filter(|c| !list.contains(&c.size)) {
        list.push(current.size);
    }
    list
}

/// The rates worth offering for `size` ([`offer::refreshes`]), and the one
/// it runs at that size if that is another.
fn refresh_list(m: &Monitor, size: (u16, u16)) -> Vec<u32> {
    let mut list = offer::refreshes(&m.modes, size, REFRESHES);
    if let Some(current) = m.current_mode().filter(|c| c.size == size && !list.iter().any(|r| hz(*r) == hz(c.refresh_mhz))) {
        list.push(current.refresh_mhz);
        list.sort_by_key(|r| std::cmp::Reverse(*r));
    }
    list
}

fn scale_list(m: &Monitor) -> Vec<u32> {
    let width = m.current_mode().map_or(0, |c| c.size.0) as f64;
    let list: Vec<u32> = SCALES.iter().copied().filter(|p| *p == 100 || width / (*p as f64 / 100.0) >= MIN_WIDTH).collect();
    list
}

/// How the mode it runs reaches the monitor, said when colour is cut.
fn hz_note(m: &Monitor) -> String {
    let Some(c) = m.current_mode() else { return String::new() };
    let color = |o: &modes::Offered| link::color(&m.identity.link, &m.wire, o.size, o.refresh_mhz, o.clock_khz);
    let full_hz = m.modes.iter().filter(|o| o.size == c.size && color(o) == link::Color::Full).map(|o| hz(o.refresh_mhz)).max();
    link::note(color(&c), c.size, hz(c.refresh_mhz), full_hz)
}

/// Monitors by model, by connector where the EDID names none or two
/// share a model.
fn names(monitors: &[Monitor]) -> Vec<String> {
    let models: Vec<&str> = monitors.iter().map(|m| m.identity.model.as_str()).collect();
    monitors
        .iter()
        .map(|m| {
            let model = m.identity.model.as_str();
            if model.is_empty() || models.iter().filter(|o| **o == model).count() > 1 {
                m.output.clone()
            } else {
                model.to_string()
            }
        })
        .collect()
}

/// The kind of cable a connector takes, as people call it.
fn cable(output: &str) -> &str {
    let kind = output.split('-').next().unwrap_or(output);
    match kind {
        "HDMI" => "HDMI",
        "DP" => "DisplayPort",
        "eDP" | "LVDS" | "DSI" => "встроенный",
        "DVI" => "DVI",
        "VGA" => "VGA",
        "NOVA" | "Virtual" | "VIRTUAL" => "виртуальный",
        _ => output,
    }
}

/// Each monitor as the picture at the top shows it; `primary`: the
/// connector the dock is on, said when there are several.
fn screens(monitors: &[Monitor], primary: Option<&str>) -> Vec<nova_settings::Screen> {
    let names = names(monitors);
    monitors
        .iter()
        .zip(names)
        .map(|(m, name)| {
            let mut facts: Vec<String> = m.identity.diagonal_inches().map(|d| format!("{d}″")).into_iter().collect();
            facts.push(cable(&m.output).to_string());
            if monitors.len() > 1 && primary == Some(m.output.as_str()) {
                facts.push("основной".into());
            }
            let pixels = m.current_mode().map_or((0, 0), |c| (u32::from(c.size.0), u32::from(c.size.1)));
            nova_settings::Screen { name, facts: facts.join(" · "), pixels, cm: (u32::from(m.identity.size_cm.0), u32::from(m.identity.size_cm.1)) }
        })
        .collect()
}

/// What the desktop is at each of `scales` on `m`: `2560 × 1440`.
fn looks_like(m: &Monitor, scales: &[u32]) -> Vec<String> {
    let Some(c) = m.current_mode() else { return Vec::new() };
    let at = |side: u16, p: u32| (f64::from(side) * 100.0 / f64::from(p)).round() as u32;
    scales.iter().map(|p| format!("{} × {}", at(c.size.0, *p), at(c.size.1, *p))).collect()
}

/// The page for `monitors[chosen]`; `trial`: its mode on trial, if one is;
/// `primary`: the connector of the monitor with the dock.
pub fn page(monitors: &[Monitor], chosen: usize, trial: Option<TrialShown>, primary: Option<&str>) -> Option<Page> {
    let m = monitors.get(chosen)?;
    let current = m.current_mode();
    let sizes = size_list(m);
    let size = current.and_then(|c| sizes.iter().position(|s| *s == c.size)).unwrap_or(0);
    let refreshes = sizes.get(size).map_or_else(Vec::new, |s| refresh_list(m, *s));
    let refresh = current.and_then(|c| refreshes.iter().position(|r| hz(*r) == hz(c.refresh_mhz))).unwrap_or(0);
    let scales = scale_list(m);
    let percent = (m.scale * 100.0).round() as i64;
    let scale = scales.iter().enumerate().min_by_key(|(_, p)| (**p as i64 - percent).abs()).map_or(0, |(i, _)| i);
    let native = m.modes.iter().find(|o| o.preferred).map(|o| o.size);
    let auto = current.map(|c| (density::auto_scale(c.size, m.identity.size_cm) * 100.0).round() as u32);
    let label = m.identity.label();
    let mut facts = vec![m.output.clone()];
    facts.extend(m.identity.diagonal_inches().map(|d| format!("{d}″")));
    facts.extend(current.map(|c| format!("{} × {} при {} Гц", c.size.0, c.size.1, hz(c.refresh_mhz))));
    let range = m.identity.refresh_range.map(|(lo, hi)| format!("{lo}–{hi} Гц")).unwrap_or_default();
    Some(Page {
        monitors: if monitors.len() > 1 { names(monitors) } else { Vec::new() },
        monitor: chosen,
        title: if label.is_empty() { m.output.clone() } else { label },
        subtitle: facts.join(" · "),
        sizes: sizes.iter().map(|(w, h)| format!("{w}×{h}")).collect(),
        size,
        refreshes: refreshes.iter().map(|r| hz(*r).to_string()).collect(),
        refresh,
        hz_note: hz_note(m),
        scales: scales.iter().map(u32::to_string).collect(),
        scale,
        vrr: (m.vrr != Vrr::Unsupported).then_some(m.vrr_policy != VrrPolicy::Never),
        vrr_always: (m.vrr != Vrr::Unsupported && m.vrr_policy != VrrPolicy::Never).then_some(m.vrr_policy == VrrPolicy::Always),
        size_colors: (0..sizes.len()).map(|i| size_mode(m, i).and_then(|(size, mhz)| offered_at(m, size, mhz)).map_or_else(String::new, |o| color_word(m, &o))).collect(),
        refresh_colors: sizes.get(size).map_or_else(Vec::new, |s| refreshes.iter().map(|r| offered_at(m, *s, *r).map_or_else(String::new, |o| color_word(m, &o))).collect()),
        vrr_note: if range.is_empty() { "Частота следует за кадрами в полноэкранных играх и видео".into() } else { format!("FreeSync {range} в полноэкранных играх и видео") },
        trial: trial.as_ref().map(|t| t.left),
        trial_before: trial.as_ref().is_some_and(|t| t.showing_before),
        trial_other: trial.map(|t| t.other).unwrap_or_default(),
        screens: screens(monitors, primary),
        wallpaper: 0,
        size_native: native.and_then(|n| sizes.iter().position(|s| *s == n)),
        scale_auto: auto.and_then(|a| scales.iter().position(|p| *p == a)),
        looks_like: looks_like(m, &scales),
        menu: None,
    })
}

/// The mode a click on size `i` picks: that size at its fastest, or — when
/// the monitor was slowed down on purpose (it runs less than its size's
/// fastest) — at the refresh it runs now, if the size has it. So 4K at
/// 144 Hz, then 1080p (60 at most), then 4K again is 144 Hz again.
fn size_mode(m: &Monitor, i: usize) -> Option<((u16, u16), u32)> {
    let size = *size_list(m).get(i)?;
    let list = refresh_list(m, size);
    let slowed = m.current_mode().filter(|c| refresh_list(m, c.size).first().is_some_and(|top| hz(*top) > hz(c.refresh_mhz))).map(|c| hz(c.refresh_mhz));
    let refresh_mhz = list.iter().copied().find(|r| Some(hz(*r)) == slowed).or_else(|| list.first().copied())?;
    Some((size, refresh_mhz))
}

/// A click on size `i`: its mode ([`size_mode`]), and the scale that keeps
/// things as large on the panel as they are ([`density::carried`]) —
/// without it 200 % at 4K stayed 200 % at 1080p, a desktop 960 across.
pub fn size_change(m: &Monitor, i: usize) -> Option<Change> {
    let (size, refresh_mhz) = size_mode(m, i)?;
    let scale = m.current_mode().filter(|c| c.size.0 != size.0).map(|c| density::carried(m.scale, c.size.0, size.0));
    Some(Change::Mode { size, refresh_mhz, scale })
}

/// A click on refresh `i` of the size the monitor runs.
pub fn refresh_change(m: &Monitor, i: usize) -> Option<Change> {
    let size = m.current_mode()?.size;
    Some(Change::Mode { size, refresh_mhz: *refresh_list(m, size).get(i)?, scale: None })
}

/// A click on scale `i`.
pub fn scale_change(m: &Monitor, i: usize) -> Option<Change> {
    scale_list(m).get(i).map(|p| Change::Scale(*p as f64 / 100.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outputs::{edid::Identity, modes::Offered};

    fn g8() -> Monitor {
        let m = |w, h, hz: u32, preferred| Offered { size: (w, h), refresh_mhz: hz * 1000, preferred, clock_khz: 0 };
        Monitor {
            output: "HDMI-A-1".into(),
            identity: Identity { make: "Samsung".into(), model: "Odyssey G8".into(), serial: "H1".into(), size_cm: (70, 39), refresh_range: Some((48, 240)), ..Default::default() },
            modes: vec![m(3840, 2160, 60, true), m(3840, 2160, 240, false), m(3840, 2160, 120, false), m(2560, 1440, 144, false), m(1920, 1080, 60, false), m(1280, 1024, 60, false)],
            current: Some(1),
            scale: 2.0,
            vrr: Vrr::Off,
            vrr_policy: VrrPolicy::Never,
            wire: link::Wire::of("HDMI-A-1", "amdgpu"),
        }
    }

    #[test]
    fn the_page_names_the_monitor_and_marks_what_it_runs() {
        let p = page(&[g8()], 0, None, None).unwrap();
        assert_eq!(p.title, "Samsung Odyssey G8");
        assert_eq!(p.subtitle, "HDMI-A-1 · 32″ · 3840 × 2160 при 240 Гц");
        assert_eq!(p.sizes, ["3840×2160", "1920×1080"], "1440p would be blended on a 4K panel");
        assert_eq!((p.size, p.refreshes.as_slice(), p.refresh), (0, ["240", "120", "60"].map(String::from).as_slice(), 0));
        assert_eq!(p.scales, ["100", "125", "150", "175", "200", "250", "300"]);
        assert_eq!(p.scales[p.scale], "200");
        assert_eq!((p.vrr, p.vrr_always), (Some(false), None));
        let on = page(&[Monitor { vrr_policy: VrrPolicy::Fullscreen, ..g8() }], 0, None, None).unwrap();
        assert_eq!((on.vrr, on.vrr_always), (Some(true), Some(false)), "on: for fullscreen windows, the desktop not");
        assert!(p.vrr_note.starts_with("FreeSync 48–240 Гц"));
        assert!(p.monitors.is_empty(), "one monitor: nothing to choose");
        assert!(page(&[g8()], 1, None, None).is_none());
        assert_eq!(p.hz_note, "", "no clocks known: no claim");
        assert!(p.refresh_colors.iter().chain(&p.size_colors).all(String::is_empty), "nor a caption");
    }

    #[test]
    fn a_mode_cut_to_4_2_0_says_so_next_to_the_refresh() {
        // The G8 on HDMI as amdgpu lists it, with its real EDID.
        let m = |w, h, hz: u32, clock_khz| Offered { size: (w, h), refresh_mhz: hz * 1000, preferred: false, clock_khz };
        let mut g8 = g8();
        g8.identity.link = link::Sink { max_tmds_khz: 600_000, frl_gbps: 40, y420_also: vec![((3840, 2160), 60), ((3840, 2160), 120)], y420_only: Vec::new() };
        g8.modes = vec![m(3840, 2160, 60, 594_000), m(3840, 2160, 120, 1_188_000), m(1920, 1080, 120, 297_000)];
        g8.current = Some(1);
        assert_eq!(page(&[g8.clone()], 0, None, None).unwrap().hz_note, "4K 120 Гц по HDMI — цвет 4:2:0; полный цвет — через DisplayPort или 60 Гц");
        let p = page(&[g8.clone()], 0, None, None).unwrap();
        assert_eq!((p.refreshes.as_slice(), p.refresh_colors.as_slice()), (["120", "60"].map(String::from).as_slice(), ["цвет 4:2:0", "полный цвет"].map(String::from).as_slice()));
        assert_eq!(p.size_colors, ["цвет 4:2:0", "полный цвет"], "4K at the 120 it runs, 1080p at its own 120");
        assert_eq!(mode_label(&g8), "3840×2160, 120 Гц, 200 %");
        g8.current = Some(0);
        assert_eq!(page(&[g8.clone()], 0, None, None).unwrap().hz_note, "");
        g8.current = Some(1);
        g8.wire = link::Wire::of("DP-1", "amdgpu");
        assert_eq!(page(&[g8], 0, None, None).unwrap().hz_note, "", "DisplayPort compresses instead");
    }

    #[test]
    fn clicks_become_changes() {
        let mut m = g8();
        assert_eq!(size_change(&m, 1), Some(Change::Mode { size: (1920, 1080), refresh_mhz: 60_000, scale: Some(1.0) }), "240 Hz is not there: the fastest; 200 % becomes 100 %");
        assert_eq!(size_change(&m, 0), Some(Change::Mode { size: (3840, 2160), refresh_mhz: 240_000, scale: None }), "the size it runs: its scale stays");
        assert_eq!(refresh_change(&m, 2), Some(Change::Mode { size: (3840, 2160), refresh_mhz: 60_000, scale: None }));
        assert_eq!(scale_change(&m, 2), Some(Change::Scale(1.5)));
        assert_eq!(size_change(&m, 9), None);
        // A size of another shape set by hand still shows, as the one it runs.
        m.current = Some(5);
        let p = page(&[m.clone()], 0, None, None).unwrap();
        assert_eq!(p.sizes.last().unwrap(), "1280×1024");
        assert_eq!(p.size, 2);
        assert_eq!(p.scales, ["100", "125"], "1280 across leaves no room for more");
        assert_eq!(size_change(&m, 0), Some(Change::Mode { size: (3840, 2160), refresh_mhz: 240_000, scale: Some(3.0) }), "and back to the panel's own size, at its fastest");
        // Slowed to 60 Hz on purpose: another size keeps 60 where it has it.
        m.current = Some(0);
        m.modes.push(Offered { size: (1920, 1080), refresh_mhz: 120_000, preferred: false, clock_khz: 0 });
        assert_eq!(size_change(&m, 1), Some(Change::Mode { size: (1920, 1080), refresh_mhz: 60_000, scale: Some(1.0) }));
        m.modes.pop();
        // So does a film rate set by hand, among the rates of its size.
        m.modes.push(Offered { size: (3840, 2160), refresh_mhz: 24_000, preferred: false, clock_khz: 0 });
        m.current = Some(6);
        let p = page(&[m], 0, None, None).unwrap();
        assert_eq!((p.refreshes.as_slice(), p.refresh), (["240", "120", "60", "24"].map(String::from).as_slice(), 3));
    }

    #[test]
    fn several_monitors_are_named_by_model() {
        let mut other = g8();
        other.output = "DP-1".into();
        other.identity = Identity::default();
        let p = page(&[g8(), other], 1, Some(TrialShown { left: 9, ..Default::default() }), None).unwrap();
        assert_eq!(p.monitors, ["Odyssey G8", "DP-1"]);
        assert_eq!((p.title.as_str(), p.trial), ("DP-1", Some(9)));
        assert_eq!(p.subtitle, "DP-1 · 3840 × 2160 при 240 Гц");
        let mut twin = g8();
        twin.output = "DP-2".into();
        assert_eq!(page(&[g8(), twin], 0, None, None).unwrap().monitors, ["HDMI-A-1", "DP-2"], "two of one model: by connector");
    }

    #[test]
    fn the_pictures_name_size_cable_and_the_primary_one() {
        let mut other = g8();
        other.output = "DP-1".into();
        other.identity = Identity { model: "U28E590".into(), size_cm: (61, 35), ..Default::default() };
        other.current = Some(4);
        let p = page(&[g8(), other.clone()], 0, None, Some("HDMI-A-1")).unwrap();
        let facts: Vec<&str> = p.screens.iter().map(|s| s.facts.as_str()).collect();
        assert_eq!(facts, ["32″ · HDMI · основной", "28″ · DisplayPort"]);
        assert_eq!((p.screens[1].name.as_str(), p.screens[1].pixels, p.screens[1].cm), ("U28E590", (1920, 1080), (61, 35)));
        let alone = page(&[g8()], 0, None, Some("HDMI-A-1")).unwrap();
        assert_eq!(alone.screens.len(), 1, "one monitor is still drawn");
        assert_eq!(alone.screens[0].facts, "32″ · HDMI", "but not called the primary one");
        assert_eq!(cable("NOVA-HEADLESS-2"), "виртуальный");
        assert_eq!(cable("eDP-1"), "встроенный");
    }

    #[test]
    fn native_size_automatic_scale_and_what_each_scale_looks_like() {
        let p = page(&[g8()], 0, None, None).unwrap();
        assert_eq!(p.sizes[p.size_native.unwrap()], "3840×2160", "the monitor's preferred size");
        assert_eq!(p.scales[p.scale_auto.unwrap()], "150", "a 32″ 4K: 150 %, as density picks");
        assert_eq!(p.looks_like[2], "2560 × 1440");
        assert_eq!(p.looks_like[0], "3840 × 2160");
        assert_eq!(p.looks_like.len(), p.scales.len());
    }
}
