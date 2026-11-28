// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Терминал: the font of NovaOS terminals, its size, the cursor
//! and the space between lines, and «Печать по буквам». The compositor
//! turns the look into a foot configuration that new terminal windows read
//! (`nova-comp`'s `term_look`); open windows keep theirs. Typing is read by
//! the terminal sessions themselves (`nova_keep::typing`), open ones too.

use super::*;

pub use nova_settings::{TERM_CURSORS, TERM_SIZES, TERM_SPACINGS, TERM_TYPING_SPEEDS};
/// What each speed means, in the same order.
const TYPING_SPEED_NOTES: [&str; 3] = ["Около 60 знаков в секунду", "Около 150 знаков в секунду", "Около 400 знаков в секунду"];

/// What the section shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TerminalView<'a> {
    /// Monospace fonts installed, NovaOS's own first; empty while they are
    /// still being looked up.
    pub fonts: &'a [String],
    /// The font in use: index into `fonts`.
    pub font: usize,
    pub size: usize,
    pub cursor: usize,
    pub spacing: usize,
    pub blink: bool,
    /// «Печать по буквам», and its speed: index into [`TERM_TYPING_SPEEDS`].
    pub typing: bool,
    pub typing_speed: usize,
}

/// A size as the segments show it: «9,5», «12».
fn size_label(pt: f32) -> String {
    if pt.fract() == 0.0 { format!("{pt:.0}") } else { format!("{pt:.1}").replace('.', ",") }
}

/// Fonts listed at most; the one in use is always among them.
const MAX_FONTS: usize = 5;

/// Терминал in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Терминал"
    }
    fn words(&self) -> &'static str {
        "шрифт курсор печать машинка буквы terminal font cursor typewriter typing"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Терминал", "Шрифт, размер, курсор и печать по буквам")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Terminal, a.sky)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Размер", "Курсор", "Интервал", "Мигающий курсор", "Печать по буквам", "Скорость печати"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        TerminalView::default().into()
    }
}

impl PageAction for TerminalAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        drawn(Role::Radio, "Вариант")
    }
}

impl<'a> From<TerminalView<'a>> for SettingsView<'a> {
    fn from(v: TerminalView<'a>) -> Self {
        SettingsView::new(section::TERMINAL, v)
    }
}

impl Body for TerminalView<'_> {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        section(c, self, area, m)
    }
}

/// The section's content inside `area`: size, cursor, spacing and
/// blinking, then «Печать по буквам», then the fonts as a list to pick
/// from (last: the list is long, and scrolls on a small screen).
fn section(c: &mut Ctx, t: &TerminalView, area: RectF, m: &mut dyn Measure) {
    let (mx, mw) = (area.x, area.w);
    let mut y = c.group_title(mx, area.y, "Вид");
    let sizes: Vec<String> = TERM_SIZES.iter().map(|&s| size_label(s)).collect();
    let sizes: Vec<&str> = sizes.iter().map(String::as_str).collect();
    let set_size = |i| TerminalAction::Choose(TermChoice::Size, i).into();
    let set_cursor = |i| TerminalAction::Choose(TermChoice::Cursor, i).into();
    let set_spacing = |i| TerminalAction::Choose(TermChoice::Spacing, i).into();
    let segments = |items, action| Trail::Segments { items, tint: Tint::Clear, checks: false, action };
    let mut g = Group::new(c, "set-term-look", mx, y, mw);
    let zoom = nova_words::keys::caption("В пунктах; в открытом окне — ⌘+ и ⌘−", c.input.mac_keys);
    g.row(c, Row::new("set-term-size", "Размер", &zoom, segments(one_of(&sizes, t.size), &set_size)).icon(Icon::Keyboard, c.violet()), m);
    g.row(c, Row::new("set-term-cursor", "Курсор", "", segments(one_of(&TERM_CURSORS, t.cursor), &set_cursor)).icon(Icon::Pointer, c.accent()), m);
    g.row(c, Row::new("set-term-spacing", "Интервал", "Между строками", segments(one_of(&TERM_SPACINGS, t.spacing), &set_spacing)).icon(Icon::Columns, c.input.theme.accent.sky), m);
    g.row(c, Row::new("set-term-blink", "Мигающий курсор", "Мигает, пока окно в фокусе", Trail::Switch(t.blink, Action::Toggle(SettingKey::TermBlink))).icon(Icon::Focus, c.input.theme.accent.mint), m);
    y = g.end(c);

    y = c.group_title(mx, y + row::GROUP_GAP, "Печать");
    let set_speed = |i| TerminalAction::Choose(TermChoice::TypingSpeed, i).into();
    let speed = t.typing_speed.min(TERM_TYPING_SPEEDS.len() - 1);
    let mut g = Group::new(c, "set-term-typing", mx, y, mw);
    let typing = Row::new("set-term-typing-on", "Печать по буквам", "Вывод программ появляется буква за буквой, как на пишущей машинке", Trail::Switch(t.typing, Action::Toggle(SettingKey::TermTyping)));
    g.row(c, typing.icon(Icon::Edit, c.input.theme.accent.peach), m);
    g.row(c, Row::new("set-term-typing-speed", "Скорость печати", TYPING_SPEED_NOTES[speed], segments(one_of(&TERM_TYPING_SPEEDS, speed), &set_speed)).icon(Icon::Clock, c.input.theme.accent.mint), m);
    y = g.end(c);

    y = c.group_title(mx, y + row::GROUP_GAP, "Шрифт");
    let mut g = Group::new(c, "set-term-fonts", mx, y, mw);
    if t.fonts.is_empty() {
        g.row(c, Row::new("set-term-font-wait", "Ищу установленные моноширинные шрифты…", "", Trail::None), m);
    }
    for i in shown_fonts(t.fonts.len(), t.font) {
        let placed = g.row(c, Row::new(&format!("set-term-font-{i}"), &t.fonts[i], "", Trail::Check(i == t.font)), m);
        c.hits.push(Hit { rect: placed.rect, action: TerminalAction::Choose(TermChoice::Font, i).into() });
    }
    y = g.end(c);
    c.footnotes(mx, y, mw, area.y + area.h, &["Шрифт, курсор и интервал — в новых окнах терминала, печать — сразу", "Остальное — в ~/.config/nova/foot.ini (man foot.ini); выбранное здесь важнее"], m);
}

/// Which of `n` fonts are listed: the first [`MAX_FONTS`], the one in use
/// taking the last place when it is further down.
fn shown_fonts(n: usize, chosen: usize) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..n.min(MAX_FONTS)).collect();
    if chosen < n && !shown.contains(&chosen) {
        shown.pop();
        shown.push(chosen);
    }
    shown
}

impl Body for TerminalModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let v = TerminalView { fonts: &self.fonts, font: self.font, size: self.size, cursor: self.cursor, spacing: self.spacing, blink: self.blink, typing: self.typing, typing_speed: self.typing_speed };
        v.draw(c, area, m)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    fn scene(t: TerminalView) -> Scene {
        let theme = theme();
        let v: SettingsView = t.into();
        let mut i = input(&theme, &[]);
        i.settings = Some(&v);
        build(&i, &mut Mono)
    }

    fn chosen_actions(s: &Scene) -> Vec<Action> {
        s.hits.iter().map(|h| h.action.clone()).filter(|a| matches!(a, Action::Settings(SettingsAction::Terminal(TerminalAction::Choose(..))))).collect()
    }

    #[test]
    fn every_choice_has_its_segments() {
        let fonts = ["JetBrains Mono".to_string(), "DejaVu Sans Mono".to_string()];
        let s = scene(TerminalView { fonts: &fonts, font: 1, size: 3, cursor: 1, spacing: 2, blink: true, typing: true, typing_speed: 2 });
        let acts = chosen_actions(&s);
        let choices = [(TermChoice::Font, 2), (TermChoice::Size, TERM_SIZES.len()), (TermChoice::Cursor, 3), (TermChoice::Spacing, 3), (TermChoice::TypingSpeed, 3)];
        for (choice, n) in choices {
            for i in 0..n {
                assert!(acts.contains(&TerminalAction::Choose(choice, i).into()), "{choice:?} {i}");
            }
        }
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::TermBlink)));
        assert!(s.hits.iter().any(|h| h.action == Action::Toggle(SettingKey::TermTyping)));
        assert!(texts(&s).contains(&"Около 400 знаков в секунду"), "the speed says what it means");
        assert!(texts(&s).contains(&"DejaVu Sans Mono"));
    }

    #[test]
    fn while_fonts_are_looked_up_there_is_no_font_row() {
        let s = scene(TerminalView::default());
        assert!(!chosen_actions(&s).iter().any(|a| matches!(a, Action::Settings(SettingsAction::Terminal(TerminalAction::Choose(TermChoice::Font, _))))));
        assert!(texts(&s).iter().any(|t| t.starts_with("Ищу установленные")));
    }

    #[test]
    fn the_chosen_font_stays_when_not_all_are_listed() {
        let fonts: Vec<String> = (0..30).map(|i| format!("Шрифт {i}")).collect();
        let s = scene(TerminalView { fonts: &fonts, font: 27, ..Default::default() });
        let fonts_shown: Vec<Action> = chosen_actions(&s).into_iter().filter(|a| matches!(a, Action::Settings(SettingsAction::Terminal(TerminalAction::Choose(TermChoice::Font, _))))).collect();
        assert_eq!(fonts_shown.len(), MAX_FONTS);
        assert!(fonts_shown.contains(&TerminalAction::Choose(TermChoice::Font, 27).into()));
        assert_eq!(shown_fonts(3, 1), [0, 1, 2]);
        assert_eq!(shown_fonts(10, 8), [0, 1, 2, 3, 8]);
    }

    #[test]
    fn the_section_fits_the_window_on_1440x900() {
        let t = theme();
        let fonts: Vec<String> = (0..30).map(|i| format!("Шрифт {i}")).collect();
        let v: SettingsView = TerminalView { fonts: &fonts, ..Default::default() }.into();
        let mut inp = input(&t, &[]);
        inp.output = (1440.0, 900.0);
        inp.zone = RectF::new(0.0, 0.0, 1440.0, 900.0);
        inp.settings = Some(&v);
        let s = build(&inp, &mut Mono);
        let last = plate(&s, "set-term-typing").unwrap();
        assert!(last.y + last.h <= super::super::tests::floor(&s), "{} > {}", last.y + last.h, super::super::tests::floor(&s));
    }

    #[test]
    fn sizes_read_as_points() {
        assert_eq!(size_label(9.5), "9,5");
        assert_eq!(size_label(12.0), "12");
    }
}
