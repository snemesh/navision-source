// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the chrome's tests lay scenes out with: a theme, a plain shell
//! input, a window, text measured by character count.

use super::*;

pub struct Mono;

impl Measure for Mono {
    fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
        text.chars().count() as f32 * style.size * 0.55
    }
}

pub fn theme() -> Theme {
    Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
}

pub fn input<'a>(theme: &'a Theme, windows: &'a [WinInfo]) -> ShellInput<'a> {
    ShellInput {
        output: (1920.0, 1080.0),
        zone: RectF::new(0.0, 0.0, 1920.0, 1080.0),
        theme,
        mode: Mode::Light,
        workspaces: 3,
        active_workspace: 0,
        own_desks: &[],
        game: GameView::default(),
        windows,
        dock: true,
        dock_away: Away::HOME,
        dock_lens: Lens::OFF,
        bar_away: Away::HOME,
        starting: &[],
        elsewhere: &[],
        minimized: &[],
        looks: &[],
        toast: None,
        launch: None,
        notice: None,
        hud: None,
        stuck_keys: &[],
        clock: "02:05",
        date: "сб, 24 окт.",
        layout: "RU",
        agents: AgentsView { count: 1, ..Default::default() },
        blur: false,
        settings: None,
        settings_nav: None,
        field_tops: &[],
        voice_orb: OrbView::default(),
        voice_caption: "",
        mac_keys: false,
        solid: false,
        apps: None,
        power: None,
        window_menu: None,
        pop: None,
        tray: &[],
        pins: &[],
        pin_drop: PinDrop::None,
        music: None,
        tray_menu: None,
        menus: &[],
        leaving: &[],
        control: None,
        password: None,
        command_bar: None,
        hover: None,
        pointer: (0.0, 0.0),
        pressed: &[],
        slides: &[],
        dev_build: false,
        focus: None,
        recording: None,
        bar_lit: None,
    }
}

pub fn win(id: u64, focused: bool) -> WinInfo {
    WinInfo {
        id: WindowId(id),
        frame: RectF::new(300.0, 200.0, 800.0, 500.0),
        title: "Терминал".into(),
        app_id: "foot".into(),
        focused,
        maximized: false,
        fullscreen: false,
        decorated: true,
        strip: None,
        clear: false,
        shadow: true,
        input: RectF::new(300.0, 200.0, 800.0, 500.0),
        dialog: false,
        alpha: 1.0,
        shade: 0.0,
        scale: 1.0,
        lit: if focused { 1.0 } else { 0.0 },
        picture: false,
        spark: None,
        tabs: Vec::new(),
        tab_drop: None,
    }
}

/// The rectangle of the plate named `name`.
pub fn plate(s: &Scene, name: &str) -> Option<RectF> {
    s.prims.iter().find_map(|p| match p {
        Prim::Plate { id, rect, .. } if id == name => Some(*rect),
        _ => None,
    })
}

/// The ids more than one plate, shadow or backdrop of the scene has, each
/// with how many: two of one id are one element on the GPU (`lessons.md`).
pub fn repeated_ids(s: &Scene) -> Vec<String> {
    let mut seen = std::collections::BTreeMap::<&str, usize>::new();
    for p in &s.prims {
        if let Prim::Plate { id, .. } | Prim::Shadow { id, .. } | Prim::Backdrop { id, .. } = p {
            *seen.entry(id.as_str()).or_default() += 1;
        }
    }
    seen.into_iter().filter(|(_, n)| *n > 1).map(|(id, n)| format!("{id}×{n}")).collect()
}

/// Every text drawn, in order.
pub fn texts(s: &Scene) -> Vec<&str> {
    s.prims.iter().filter_map(|p| match p { Prim::Text { text, .. } => Some(text.as_str()), _ => None }).collect()
}

/// The style of the plate named `name`.
pub fn plate_style(s: &Scene, name: &str) -> PlateStyle {
    s.prims.iter().find_map(|p| match p { Prim::Plate { id, style, .. } if id == name => Some(*style), _ => None }).unwrap_or_else(|| panic!("no plate {name}"))
}
