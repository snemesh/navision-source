// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Сочетания: what each shortcut does and its keys as keycaps,
//! in two groups side by side.

use super::*;

/// Сочетания in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Сочетания"
    }
    fn words(&self) -> &'static str {
        "горячие клавиши сочетания shortcuts hotkeys keys"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Сочетания клавиш", "Окна, рабочие столы и панели")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Terminal, a.peach)
    }
    fn parent(&self) -> Option<SectionId> {
        Some(SectionId::Keyboard)
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        ShortcutsView { shortcuts: &[("Терминал", &["Alt", "Enter"]), ("Поиск и команды", &["Super", "Space"])] }.into()
    }
}

/// What Сочетания shows: each shortcut's name and its keys, from the keymap
/// in effect. Nothing to press: shortcuts change in the keymap's file.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShortcutsView<'a> {
    pub shortcuts: &'a [(&'a str, &'a [&'a str])],
}

impl<'a> From<ShortcutsView<'a>> for SettingsView<'a> {
    fn from(v: ShortcutsView<'a>) -> Self {
        SettingsView::new(section::SHORTCUTS, v)
    }
}

impl Body for ShortcutsView<'_> {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

/// The section's content inside `area`; rows that do not fit above the
/// bottom are left out.
fn section(c: &mut Ctx, v: &ShortcutsView, area: RectF, m: &mut dyn Measure) {
    let half = (area.w - set::GAP) / 2.0;
    let fit = ((area.h / set::KEY_H).floor() as usize).max(1);
    let per = v.shortcuts.len().div_ceil(2).min(fit);
    for (col, keys) in v.shortcuts.chunks(per.max(1)).take(2).enumerate() {
        let mut g = Group::new(c, format!("set-keys-{col}"), area.x + col as f32 * (half + set::GAP), area.y, half);
        for (j, (label, caps)) in keys.iter().enumerate() {
            let r = g.custom(c, set::KEY_H, 0.0);
            let i = col * per + j;
            let widths: Vec<f32> = caps.iter().map(|k| kbd_width(c, k, m)).collect();
            let total = widths.iter().sum::<f32>() + 4.0 * caps.len().saturating_sub(1) as f32;
            let ls = c.ts(row::TITLE.0, 400, c.text_color());
            c.text((r.x + row::PAD, r.y + (set::KEY_H - row::TITLE.0 * 1.3) / 2.0), m.ellipsize(label, r.w - 2.0 * row::PAD - total - 10.0, &ls), ls);
            let mut kx = r.x + r.w - row::PAD - total;
            for (n, k) in caps.iter().enumerate() {
                kbd(c, format!("set-key-{i}-{n}"), kx, r.y + (set::KEY_H - Size::S.height()) / 2.0, k, m);
                kx += widths[n] + 4.0;
            }
        }
        g.end(c);
    }
}

impl Body for ShortcutsModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let keys: Vec<Vec<&str>> = self.shortcuts.iter().map(|(_, keys)| keys.iter().map(String::as_str).collect()).collect();
        let shortcuts: Vec<(&str, &[&str])> = self.shortcuts.iter().zip(&keys).map(|((label, _), keys)| (label.as_str(), keys.as_slice())).collect();
        ShortcutsView { shortcuts: &shortcuts }.draw(c, area, m)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    #[test]
    fn shortcuts_split_into_two_groups_and_stay_in_the_window() {
        let t = theme();
        let keys: &'static [(&str, &[&str])] = Box::leak(vec![("Терминал", &["Alt", "Enter"][..]); 41].into_boxed_slice());
        let s = scene(&t, ShortcutsView { shortcuts: keys }.into());
        let (a, b) = (plate(&s, "set-keys-0").unwrap(), plate(&s, "set-keys-1").unwrap());
        assert_eq!((a.y, a.h), (b.y, b.h), "side by side");
        assert!(a.y + a.h <= floor(&s), "{a:?}");
        assert!(texts(&s).iter().filter(|t| **t == "Терминал").count() < 41, "what does not fit is left out");
    }
}
