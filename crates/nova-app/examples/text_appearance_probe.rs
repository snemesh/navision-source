// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Static GL probe for text blur/opacity, clipping and resetting the effect.
//! Click toggles blur without changing the underlying text or its metrics.
//! Used by scripts/check-brain-text-appearance; not installed with NovaOS.

use nova_app::{App, Config, Cx, Event, Look, Measure, Prim};
use nova_anim::RectF;
use nova_paint::{PlateStyle, TextStyle};

struct Probe {
    blur: f32,
    alpha: f32,
    active: bool,
}

impl App for Probe {
    fn title(&self) -> String {
        "Text appearance probe".into()
    }

    fn draw(&mut self, look: &Look<'_>, _m: &mut dyn Measure, out: &mut Vec<Prim>) {
        let p = look.theme.palette(look.mode);
        out.push(Prim::Plate {
            id: "probe-bg".into(), rect: RectF::new(0.0, 0.0, look.size.0, look.size.1),
            style: PlateStyle::fill(0.0, p.solid_window, p.solid_window),
        });
        let style = TextStyle {
            size: 28.0, weight: 400, color: p.text, mono: false, read: 0, tracking: 0.0, italic: false,
        };
        let phrase = "Новый текст — AV fi café e\u{301} 👩‍💻";
        out.push(Prim::Text { pos: (60.0, 45.0), text: phrase.into(), style });
        out.push(Prim::Clip(Some(RectF::new(25.0, 115.0, 850.0, 110.0))));
        out.push(Prim::TextEffect { blur: if self.active { self.blur } else { 0.0 } });
        out.push(Prim::Opacity(if self.active { self.alpha } else { 1.0 }));
        out.push(Prim::Text { pos: (60.0, 150.0), text: phrase.into(), style });
        out.push(Prim::TextEffect { blur: 0.0 });
        out.push(Prim::Opacity(1.0));
        out.push(Prim::Clip(None));
        out.push(Prim::Text { pos: (60.0, 260.0), text: phrase.into(), style });
    }

    fn event(&mut self, cx: &mut Cx, event: Event) {
        if matches!(event, Event::Press { .. }) {
            self.active = !self.active;
            cx.redraw();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |name: &str, default: f32| args.windows(2).find(|a| a[0] == name).and_then(|a| a[1].parse().ok()).unwrap_or(default);
    let blur = arg("--blur", 9.0);
    let alpha = arg("--alpha", 1.0);
    let config = Config {
        app_id: "text-appearance-probe", single_instance: false, min_size: (940, 360), default_size: (940, 360),
        maximized: false, fixed: true, parent: None, strip: None,
    };
    std::process::exit(nova_app::run(config, args, move |_, _| Box::new(Probe { blur, alpha, active: true })));
}
