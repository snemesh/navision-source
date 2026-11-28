// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The programs plugins need and Claude Code does not find (a language
//! server's: rust-analyzer for rust-analyzer-lsp), as rows on the gate's
//! card and above the installed plugins: which plugin, which program, why
//! it is not found, the command that fixes it, and «Поставить» /
//! «Подключить» (a root one: the command to run in a terminal); while one
//! installs, «Отменить»; then what came of it.

use super::KitAction;
use crate::ui::{BrainAction, B};
use crate::words::kit::needs as w;
use nova_app::Measure;
use nova_brain::kit::vet::needs::{Found, Need};
use nova_brain::BrainApp;
use nova_paint::button::Size;
use nova_paint::{Button, PlateStyle, Tint};
use nova_anim::RectF;

/// A press on a need's row.
#[derive(Debug, Clone, PartialEq)]
pub enum NeedAction {
    /// «Поставить» or «Подключить» the program.
    Install(String),
    /// «Отменить» the install that runs.
    Cancel,
}

const LINE: f32 = 18.0;

/// The needs not met of `needs` (`plugin`, need), in the order given.
pub(super) fn missing<'a>(needs: impl IntoIterator<Item = (&'a str, &'a Need)>) -> Vec<(&'a str, &'a Need)> {
    needs.into_iter().filter(|(_, n)| !n.ok()).collect()
}

/// How tall the rows of `needs` are.
pub(super) fn height(app: &BrainApp, needs: &[(&str, &Need)]) -> f32 {
    needs.iter().map(|(_, n)| row_h(app, n)).sum()
}

fn row_h(app: &BrainApp, n: &Need) -> f32 {
    let said = app.projects.kit.needs.said.as_ref().is_some_and(|s| s.program == n.program);
    2.0 * LINE + 8.0 + if said { LINE } else { 0.0 }
}

/// The rows of `needs` from `y` in `x..x + w`; returns the y below.
pub(super) fn rows(b: &mut B, app: &BrainApp, needs: &[(&str, &Need)], (x, y, w): (f32, f32, f32), m: &mut dyn Measure) -> f32 {
    let mut y = y;
    for (i, (plugin, n)) in needs.iter().enumerate() {
        row(b, app, i, plugin, n, (x, y, w), m);
        y += row_h(app, n);
    }
    y
}

fn row(b: &mut B, app: &BrainApp, i: usize, plugin: &str, n: &Need, (x, y, w): (f32, f32, f32), m: &mut dyn Measure) {
    let warn = b.theme.accent.warning;
    b.plate(&format!("need-dot-{i}"), RectF::new(x, y + 5.0, 8.0, 8.0), PlateStyle::fill(4.0, warn, warn));
    let tx = x + 16.0;
    // The button at the right of both lines.
    let doing = app.projects.kit.needs.doing();
    let install = n.install.as_ref().filter(|i| !i.root);
    let button = match (doing, install) {
        (Some(p), _) if p == n.program => Some((Button::new(w::cancel(), Size::S), NeedAction::Cancel)),
        (_, Some(_)) => {
            let label = if matches!(n.found, Found::Aside(_)) { w::link() } else { w::install() };
            Some((Button::new(label, Size::S).tint(Tint::Accent(b.theme.accent.chosen[1])).disabled(doing.is_some()), NeedAction::Install(n.program.clone())))
        }
        _ => None,
    };
    let mut room = w - 16.0;
    if let Some((button, action)) = button {
        let bw = button.width(m);
        b.button(&format!("need-go-{i}"), x + w - bw, y + (2.0 * LINE - Size::S.height()) / 2.0, button, BrainAction::Kit(KitAction::Need(action)), m);
        room -= bw + 12.0;
    }
    let what = match &n.found {
        Found::Aside(at) => w::aside(plugin, &n.program, &at.parent().map(|d| d.display().to_string()).unwrap_or_default()),
        _ => w::missing(plugin, &n.program),
    };
    let st = b.ts(12.5, 500, b.text1());
    b.line(tx, y, LINE, m.ellipsize(&what, room, &st), st);
    let how = match (doing, n.install.as_ref()) {
        (Some(p), _) if p == n.program => w::installing(&n.program),
        (_, Some(i)) if i.root => w::in_terminal(&i.line()),
        (_, Some(i)) => i.line(),
        (_, None) => w::no_recipe(&n.program),
    };
    let hs = b.mono(11.5, b.text2());
    b.line(tx, y + LINE, LINE, m.ellipsize(&how, room, &hs), hs);
    if let Some(s) = app.projects.kit.needs.said.as_ref().filter(|s| s.program == n.program) {
        let (text, color) = if s.ok { (w::done(&s.program, &s.text), b.theme.accent.success) } else { (s.text.clone(), b.theme.accent.danger) };
        let ss = b.ts(12.0, 500, color);
        b.line(tx, y + 2.0 * LINE, LINE, m.ellipsize(&text, w - 16.0, &ss), ss);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::texts;
    use super::*;
    use nova_brain::kit::vet::needs::Install;

    fn rust_analyzer(found: Found, install: Option<Install>) -> Need {
        Need { server: "rust-analyzer".into(), program: "rust-analyzer".into(), found, install }
    }

    /// The installed rust-analyzer-lsp with no rust-analyzer (seen live
    /// 2026-11-13): the Plugins tab says so above its list and offers
    /// rustup's command; a root one is a command for the terminal.
    #[test]
    fn a_missing_program_is_told_with_its_install() {
        let mut a = super::super::tests::app_on(nova_brain::kit::Tab::Plugins);
        let rustup = Install { steps: vec![vec!["rustup".into(), "component".into(), "add".into(), "rust-analyzer".into()]], root: false };
        let apt = Install { steps: vec![vec!["apt".into(), "install".into(), "clangd".into()]], root: true };
        let clangd = Need { server: "clangd".into(), program: "clangd".into(), found: Found::No, install: Some(apt) };
        a.projects.kit.plugins.needs = vec![
            ("rust-analyzer-lsp@claude-plugins-official".into(), vec![rust_analyzer(Found::No, Some(rustup))]),
            ("clangd-lsp@claude-plugins-official".into(), vec![clangd]),
        ];
        let (said, hits) = texts(&mut a);
        assert!(said.iter().any(|t| t.contains("rust-analyzer-lsp") && t.contains("rust-analyzer")), "{said:?}");
        assert!(said.iter().any(|t| t == "rustup component add rust-analyzer"), "{said:?}");
        assert!(said.iter().any(|t| t.contains("sudo apt install clangd")), "{said:?}");
        let go = BrainAction::Kit(KitAction::Need(NeedAction::Install("rust-analyzer".into())));
        assert!(hits.contains(&go), "{hits:?}");
        assert!(!hits.contains(&BrainAction::Kit(KitAction::Need(NeedAction::Install("clangd".into())))), "root: not run by the window");
    }

    /// Installed where Claude Code's `PATH` does not look: «Подключить».
    #[test]
    fn a_program_off_the_path_is_linked() {
        let mut a = super::super::tests::app_on(nova_brain::kit::Tab::Plugins);
        let link = Install { steps: vec![vec!["ln".into(), "-s".into(), "/h/.cargo/bin/rust-analyzer".into(), "/h/.local/bin/rust-analyzer".into()]], root: false };
        let need = rust_analyzer(Found::Aside("/h/.cargo/bin/rust-analyzer".into()), Some(link));
        a.projects.kit.plugins.needs = vec![("rust-analyzer-lsp@claude-plugins-official".into(), vec![need])];
        let (said, _) = texts(&mut a);
        assert!(said.iter().any(|t| t == w::link()), "{said:?}");
        assert!(said.iter().any(|t| t.contains("/h/.cargo/bin")), "{said:?}");
    }
}
