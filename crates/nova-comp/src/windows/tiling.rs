// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The layout of each desktop as `settings.json` keeps it: given to the
//! domain at start (`WindowManager::tiling_from`), written back when the
//! user, the keys or an agent change it — after a border drag only once
//! the button is let go, so a drag is one write and not one per pointer
//! motion. The drag tells so itself: its motions run inside Smithay's
//! pointer lock, where asking the pointer whether it is grabbed would
//! wait on that lock forever.

use crate::input::TilingKey;
use crate::state::NovaState;
use nova_core::{Adjust, Command, Effect, OutputId, Params, Tiling, WindowId};
use serde::{Deserialize, Serialize};

/// One desktop's tiling in `settings.json`, by its index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeskTiling {
    /// A layout's id ([`nova_core::layout::LAYOUTS`]); one NovaOS does not
    /// know leaves the desktop on the default.
    pub layout: String,
    pub masters: usize,
    pub ratio: f32,
}

impl Default for DeskTiling {
    fn default() -> Self {
        Self::of(Tiling::default())
    }
}

impl DeskTiling {
    pub fn of(t: Tiling) -> Self {
        Self { layout: t.layout.id().into(), masters: t.params.masters, ratio: t.params.ratio }
    }

    pub fn tiling(&self) -> Tiling {
        Tiling::named(&self.layout, Params { masters: self.masters, ratio: self.ratio }).unwrap_or_default()
    }
}

/// How much a key widens or narrows the master area (dwm's step).
const RATIO_STEP: f32 = 0.05;

impl NovaState {
    /// A key of the tiled layout, on the shown desktop.
    pub(crate) fn tiling_key(&mut self, key: TilingKey, focused: Option<WindowId>) {
        let cmd = match key {
            TilingKey::Next => Command::CycleLayout,
            TilingKey::Grow => Command::AdjustLayout(Adjust::Ratio(RATIO_STEP)),
            TilingKey::Shrink => Command::AdjustLayout(Adjust::Ratio(-RATIO_STEP)),
            TilingKey::MoreMasters => Command::AdjustLayout(Adjust::Masters(1)),
            TilingKey::FewerMasters => Command::AdjustLayout(Adjust::Masters(-1)),
            TilingKey::SwapMaster => match focused {
                Some(id) => Command::SwapMaster(id),
                None => return,
            },
        };
        let was = self.wm.desktop().is_tiled();
        self.exec(cmd);
        if key == TilingKey::Next && self.wm.desktop().is_tiled() {
            let t = self.wm.desktop().tiling();
            self.toast(if was { format!("Раскладка: {}", t.layout.title()) } else { format!("Окна разложены: {}", t.layout.title()) });
        }
    }

    /// Desktop `workspace` of `output` tiles some other way now: settings
    /// keep it and save it.
    pub(crate) fn tiling_changed(&mut self, output: OutputId, workspace: usize) {
        self.keep_tiling(output, workspace);
        self.settings.save();
    }

    /// A motion of a border drag (`crate::pointer::grabs::ResizeGrab`): the layout
    /// follows, settings hear of it when the drag ends.
    pub(crate) fn drag_tile(&mut self, id: WindowId, frame: nova_core::Rect) {
        let mut fx = self.wm.desktop_mut().apply(Command::ResizeTile { id, frame });
        fx.retain(|e| !matches!(e, Effect::TilingChanged { .. }));
        self.run_effects(fx);
    }

    /// Settings hold how desktop `workspace` of `output` tiles now.
    fn keep_tiling(&mut self, output: OutputId, workspace: usize) {
        let Some(t) = self.wm.desktop().output(output).map(|o| o.tiling(workspace)) else { return };
        let kept = self.settings.tiling_mut();
        if kept.len() <= workspace {
            kept.resize(workspace + 1, DeskTiling::default());
        }
        kept[workspace] = DeskTiling::of(t);
    }

    /// A border drag ended; `before` is how the window's desktop tiled
    /// when it began.
    pub(crate) fn tiling_drag_done(&mut self, id: WindowId, before: Option<Tiling>) {
        let Some(w) = self.wm.desktop().window(id) else { return };
        let (output, workspace) = (w.output, w.workspace);
        if before.is_some() && before != self.tiling_of(id) {
            self.tiling_changed(output, workspace);
        }
    }

    /// How the desktop of window `id` tiles.
    pub(crate) fn tiling_of(&self, id: WindowId) -> Option<Tiling> {
        let w = self.wm.desktop().window(id)?;
        Some(self.wm.desktop().output(w.output)?.tiling(w.workspace))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_tiling_round_trips_and_unknown_layouts_fall_back() {
        let t = Tiling::named("centered", Params { masters: 2, ratio: 0.6 }).unwrap();
        let kept = DeskTiling::of(t);
        let text = serde_json::to_string(&kept).unwrap();
        assert_eq!(serde_json::from_str::<DeskTiling>(&text).unwrap().tiling(), t);
        let odd: DeskTiling = serde_json::from_str(r#"{"layout": "hexagons", "ratio": 7}"#).unwrap();
        assert_eq!(odd.tiling(), Tiling::default());
        let partial: DeskTiling = serde_json::from_str(r#"{"layout": "grid"}"#).unwrap();
        assert_eq!(partial.tiling().layout.id(), "grid");
        assert_eq!(serde_json::from_str::<DeskTiling>(r#"{"layout": "master", "ratio": 2}"#).unwrap().tiling().params.ratio, 0.9);
    }
}
