// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → О системе, as the v2 mockup has it (`docs/design/settings-macos/v2`,
//! `#report`): what runs here on top — Navision's build, this computer,
//! how updates come — then the report step by step: «Собрать отчёт» with
//! what goes into it, «Последний отчёт» (its file with «Открыть» and
//! «Показать в Файлах», the findings each marked «Факт», «Вероятно» or «К
//! сведению»), and «Отправить разработчикам» with «Создать issue». Being
//! made, failed and not made yet each say so in place.

use super::*;
use nova_settings::report::{About, ReportDone, ReportState, Sure};
use nova_settings::{ReportAction, ReportModel};

/// О системе in the registry.
pub struct Page;

/// What the report holds: a chip each.
const CONTENTS: [&str; 5] = ["Система и Navision", "Оборудование", "Графика", "Ресурсы и диски", "События"];
/// Under the page: who sends the report, and what it hides.
const NOTES: [&str; 3] = [
    "Отчёт никуда не уходит сам: вы читаете файл и отправляете его сами. Если отчёта ещё нет, «Создать issue» сначала соберёт его.",
    "Имя пользователя и компьютера, адреса сети, e-mail, серийные номера, ключи и токены в отчёте заменяются.",
    "Переписок, паролей, истории браузера и переменных окружения в отчёте нет.",
];
/// Findings shown on the page; the file has them all.
const SHOWN: usize = 8;
const CHECKING: &str = "Проверяю…";

/// Geometry of the chips and the findings.
mod geo {
    /// A chip: its height, text inset and the gap between chips.
    pub const CHIP: (f32, f32, f32) = (24.0, 10.0, 8.0);
    /// The findings: padding, the headline's line, a finding's line and the gap between them.
    pub const FOUND_PAD: (f32, f32) = (16.0, 14.0);
    pub const HEADLINE: f32 = 18.0;
    pub const LINE: f32 = 20.0;
    pub const GAP: f32 = 10.0;
    /// A badge: its width (the widest word fits), height.
    pub const BADGE: (f32, f32) = (96.0, 20.0);
}

impl Section for Page {
    fn name(&self) -> &'static str {
        "О системе"
    }
    fn words(&self) -> &'static str {
        concat!(
            "о системе версия сборка обновления обновление компьютер процессор память видеокарта отчёт о системе отчет диагностика тормозит",
            " тормоза медленно драйвер nvidia ошибки журнал логи issue github баг about version update report diagnostics bug logs"
        )
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("О системе", "Версия, обновления и отчёт для разработчиков")
    }
    /// A page of its own, not «Голос»'s pulse.
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::File, a.focus_on)
    }
    fn items(&self) -> &'static [&'static str] {
        &["Navision", "Этот компьютер", "Обновления", "Собрать отчёт о системе", "Отправить разработчикам", "Создать issue"]
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        sample_model().into()
    }
}

#[cfg(test)]
fn sample_model() -> ReportModel {
    use nova_settings::report::ReportLine;
    let lines = vec![
        ReportLine { sure: Sure::Fact, text: "Драйвер видеокарты NVIDIA не загружен".into() },
        ReportLine { sure: Sure::Likely, text: "Включён Secure Boot: неподписанный модуль ядро не загружает".into() },
        ReportLine { sure: Sure::Note, text: "Не запустились службы: cups.service".into() },
    ];
    let done = ReportDone { path: "~/Documents/novaos-report-2026-11-14-18-05.md".into(), made: "2026-11-14 18:05:33 +0100".into(),
        headline: "Найдено: 1 факт, 1 вероятная причина; не проверено: 2 пункта".into(), lines, gaps: 2,
            issue_url: "https://github.com/x/y/issues/new".into() };
    let about = About { known: true, build: "Сборка 0b8c13a4 от 15.11.2026".into(), os: "Ubuntu 26.04.1 LTS".into(),
        computer: "build-node · AMD Ryzen 9 9900X · 64 ГБ · AMD Radeon Graphics".into(), installed: "сегодня, 13:14".into(), ..Default::default() };
    ReportModel { about, state: ReportState::Done(done), repo: "snemesh/navision".into(), folder: "~/Documents".into() }
}

impl PageAction for ReportAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            ReportAction::Make => drawn(Role::Button, "Собрать отчёт"),
            ReportAction::Issue => drawn(Role::Button, "Создать issue"),
            ReportAction::Show => drawn(Role::Button, "Показать в Файлах"),
            ReportAction::Open => drawn(Role::Button, "Открыть"),
        }
    }
    fn pressable(&self) -> bool {
        true
    }
}

impl From<ReportModel> for SettingsView<'_> {
    fn from(v: ReportModel) -> Self {
        SettingsView::new(section::REPORT, v)
    }
}

impl Body for ReportModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w) = (area.x, area.w);
        let y = about(c, &self.about, x, area.y, w, m);
        let y = make(c, self, x, y + row::GROUP_GAP, w, m);
        let y = last(c, self, x, y + row::GROUP_GAP, w, m);
        // Past the window's bottom the page scrolls: no footnote is left out.
        notes(c, x, y, w, f32::MAX, &NOTES, m);
    }
}

/// A row with a value at its right, as macOS's «О системе» has them.
/// `words`: its title, the line under it and the value.
fn valued(c: &mut Ctx, g: &mut Group, id: &str, (title, sub, value): (&str, &str, &str), icon: Option<(Icon, [Color; 2])>, m: &mut dyn Measure) {
    let st = c.ts(13.0, 400, c.text2());
    let vw = if value.is_empty() { 0.0 } else { m.text_width(value, &st).min(260.0) };
    let trail = if vw > 0.0 { Trail::Space(vw, row::TITLE.1) } else { Trail::None };
    let mut r = Row::new(id, title, sub, trail);
    if let Some((icon, colors)) = icon {
        r = r.icon(icon, colors);
    }
    let placed = g.row(c, r, m);
    if vw > 0.0 {
        let at = placed.control;
        c.text((at.x, at.y + (at.h - 13.0 * 1.3) / 2.0), m.ellipsize(value, vw, &st), st);
    }
}

/// What runs here: Navision's build, this computer, the updates.
fn about(c: &mut Ctx, a: &About, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, "set-about", x, y, w);
    let icon = Some((Icon::Spark, c.input.theme.accent.focus_on));
    let (build, state) = match (a.known, a.dev, a.waiting) {
        (false, ..) => (CHECKING.to_string(), ""),
        (true, true, _) => (a.build.clone(), "dev"),
        (true, _, true) => (a.build.clone(), "Новая версия ждёт перезапуска"),
        _ => (a.build.clone(), "Актуальна"),
    };
    let sub = if a.os.is_empty() { build } else { format!("{build} · {}", a.os) };
    valued(c, &mut g, "set-about-build", ("Navision", &sub, state), icon, m);
    let computer = if a.known { a.computer.as_str() } else { CHECKING };
    valued(c, &mut g, "set-about-pc", ("Этот компьютер", computer, ""), None, m);
    let (sub, last) = if a.dev {
        ("Сборка из рабочей папки: установленную версию ставит scripts/promote".to_string(), String::new())
    } else {
        let last = if a.installed.is_empty() { String::new() } else { format!("Последнее: {}", a.installed) };
        ("Ставятся сами после проверки main; перезапуск — когда вы отойдёте и агенты закончат".to_string(), last)
    };
    valued(c, &mut g, "set-about-updates", ("Обновления", &sub, &last), None, m);
    g.end(c)
}

/// «Новый отчёт»: the one button, or that it is being made, and what goes in.
fn make(c: &mut Ctx, v: &ReportModel, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, "Новый отчёт");
    let size = Size::M;
    let making = matches!(v.state, ReportState::Making { .. });
    let (title, sub) = match &v.state {
        ReportState::Making { issue: true } => ("Отчёт собирается…", "Собираю сведения — потом откроется форма issue на GitHub".to_string()),
        ReportState::Making { .. } => ("Отчёт собирается…", "Собираю сведения: обычно несколько секунд".to_string()),
        _ => ("Собрать отчёт о системе", format!("Оборудование, драйверы, ресурсы и недавние ошибки. Обычно несколько секунд; файл Markdown сохранится в {}",
            v.folder)),
    };
    let label = "Собрать отчёт";
    let bw = c.button_width(size, label, m);
    let trail = if making { Trail::None } else { Trail::Space(bw, size.height()) };
    let mut g = Group::new(c, "set-report", x, y, w);
    let placed = g.row(c, Row::new("set-report-make", title, &sub, trail).icon(Icon::File, c.input.theme.accent.focus_on), m);
    if !making {
        let at = placed.control;
        c.row_buttons("set-report-btn", title, at.x + at.w, at.y, size, &[(Tint::Accent(c.accent()[1]), label, ReportAction::Make.into())], m);
    }
    chips(c, &mut g, m);
    g.end(c)
}

/// «Что войдёт:» and a chip for each part of the report, wrapped.
fn chips(c: &mut Ctx, g: &mut Group, m: &mut dyn Measure) {
    let (h, inset, gap) = geo::CHIP;
    let head = c.ts(13.0, 400, c.text2());
    let st = c.ts(12.5, 500, c.text_color());
    let inner = g.width() - 2.0 * row::PAD;
    let lead = format!("{}:", "Что войдёт");
    let widths: Vec<f32> = CONTENTS.iter().map(|t| m.text_width(t, &st) + 2.0 * inset).collect();
    // Lay out first: how many lines the chips take.
    let (mut lines, mut cx) = (1usize, m.text_width(&lead, &head) + gap);
    for cw in &widths {
        if cx + cw > inner && cx > 0.0 {
            (lines, cx) = (lines + 1, 0.0);
        }
        cx += cw + gap;
    }
    let pad = 10.0;
    let plate = g.custom(c, 2.0 * pad + lines as f32 * h + (lines - 1) as f32 * gap, 0.0);
    let rect = RectF::new(plate.x + row::PAD, plate.y, inner, plate.h);
    let (mut cx, mut cy) = (rect.x, rect.y + pad);
    c.text((cx, cy + (h - 13.0 * 1.3) / 2.0), lead.clone(), head);
    cx += m.text_width(&lead, &head) + gap;
    let fill = c.pal().track;
    for (i, (t, cw)) in CONTENTS.iter().zip(widths).enumerate() {
        if cx + cw > rect.x + inner && cx > rect.x {
            (cx, cy) = (rect.x, cy + h + gap);
        }
        c.plate(format!("set-report-chip-{i}"), RectF::new(cx, cy, cw, h), PlateStyle::fill(h / 2.0, fill, fill));
        c.text((cx + inset, cy + (h - 12.5 * 1.3) / 2.0), *t, st);
        cx += cw + gap;
    }
}

/// «Последний отчёт»: the file and what was found, or why there is none;
/// then «Отправить разработчикам».
fn last(c: &mut Ctx, v: &ReportModel, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let title = match &v.state {
        ReportState::Done(d) => format!("Последний отчёт · {}", d.made.get(..16).unwrap_or(&d.made)),
        _ => "Последний отчёт".to_string(),
    };
    let y = c.group_title(x, y, &title);
    let mut g = Group::new(c, "set-report-last", x, y, w);
    match &v.state {
        ReportState::Done(d) => {
            file(c, &mut g, d, m);
            found(c, &mut g, d, m);
        }
        ReportState::Failed(why) => {
            g.row(c, Row::new("set-report-failed-row", "Отчёт не собран", why, Trail::None).icon(Icon::Alert, c.input.theme.accent.danger_soft), m);
        }
        ReportState::Making { .. } => {
            g.row(c, Row::new("set-report-wait", "Отчёт собирается", "Он появится здесь, как только будет готов", Trail::None).icon(Icon::Clock,
                c.input.theme.accent.slate), m);
        }
        ReportState::Idle => {
            let sub = "Соберите его кнопкой выше — или «Создать issue» соберёт его сам";
            g.row(c, Row::new("set-report-none-yet", "Отчёта ещё нет", sub, Trail::None).icon(Icon::File, c.input.theme.accent.slate), m);
        }
    }
    let size = Size::M;
    let label = "Создать issue";
    let bw = c.button_width(size, label, m);
    let repo = if v.repo.is_empty() { "GitHub".to_string() } else { format!("GitHub ({})", v.repo) };
    let sub = format!("Откроется форма issue на {repo} с готовым заголовком и сводкой. Файл отчёта приложите сами — он откроется в Файлах рядом");
    let making = matches!(v.state, ReportState::Making { .. });
    let trail = if making { Trail::None } else { Trail::Space(bw, size.height()) };
    let placed = g.row(c, Row::new("set-report-issue", "Отправить разработчикам", &sub, trail), m);
    if !making {
        let at = placed.control;
        c.row_buttons("set-report-issue-btn", "Отправить разработчикам", at.x + at.w, at.y, size, &[(Tint::Accent(c.accent()[1]), label,
            ReportAction::Issue.into())], m);
    }
    g.end(c)
}

/// The report's file: its name and folder, «Открыть» and «Показать в Файлах».
fn file(c: &mut Ctx, g: &mut Group, d: &ReportDone, m: &mut dyn Measure) {
    let size = Size::M;
    let buttons = [(Tint::Clear, "Открыть", ReportAction::Open.into()), (Tint::Clear, "Показать в Файлах", ReportAction::Show.into())];
    let room = buttons.iter().map(|(_, l, _)| c.button_width(size, l, m)).sum::<f32>() + nova_paint::button::ROW_GAP;
    // The compositor gives the path as shown, `~` for the home.
    let (folder, name) = d.path.rsplit_once('/').unwrap_or(("", &d.path));
    let placed = g.row(c, Row::new("set-report-file", name, folder, Trail::Space(room, size.height())).icon(Icon::File, c.input.theme.accent.sky), m);
    c.row_buttons("set-report-file-btn", "Последний отчёт", placed.control.x + placed.control.w, placed.control.y, size, &buttons, m);
}

/// What the report found: its headline, then each finding with how sure it is.
fn found(c: &mut Ctx, g: &mut Group, d: &ReportDone, m: &mut dyn Measure) {
    let (px, py) = geo::FOUND_PAD;
    let shown: Vec<_> = d.lines.iter().take(SHOWN).collect();
    let more = d.lines.len().saturating_sub(SHOWN);
    let mut extra: Vec<String> = Vec::new();
    if d.lines.is_empty() {
        extra.push("Среди проверенного явных причин не найдено. Это не значит, что всё исправно: что не удалось проверить — в файле".into());
    }
    if more > 0 {
        extra.push(format!("Ещё {} — в файле.", nova_words::count(more, ["пункт", "пункта", "пунктов"])));
    }
    if d.gaps > 0 {
        extra.push(format!("Не удалось проверить: {} — список в файле, раздел «Чего не хватает».", nova_words::count(d.gaps, ["пункт", "пункта", "пунктов"])));
    }
    let rows = shown.len() + extra.len();
    let h = 2.0 * py + geo::HEADLINE + rows as f32 * (geo::GAP + geo::LINE);
    let r = g.custom(c, h, 0.0);
    let (left, inner) = (r.x + px, r.w - 2.0 * px);
    let head = c.ts(14.0, 600, c.text_color());
    let mut ty = r.y + py;
    let headline = if d.headline.is_empty() { "Отчёт собран" } else { &d.headline };
    c.text((left, ty + (geo::HEADLINE - 14.0 * 1.3) / 2.0), m.ellipsize(headline, inner, &head), head);
    ty += geo::HEADLINE;
    let text = c.ts(14.0, 400, c.text_color());
    let a = c.input.theme.accent.clone();
    let (bw, bh) = geo::BADGE;
    for (i, l) in shown.iter().enumerate() {
        ty += geo::GAP;
        let (word, colors) = match l.sure {
            Sure::Fact => ("Факт", a.danger_soft),
            Sure::Likely => ("Вероятно", a.night),
            Sure::Note => ("К сведению", a.slate),
        };
        let ink = colors[1];
        let badge = RectF::new(left, ty + (geo::LINE - bh) / 2.0, bw, bh);
        let tint = ink.with_alpha(0.16);
        c.plate(format!("set-report-sure-{i}"), badge, PlateStyle::fill(bh / 2.0, tint, tint));
        let bst = c.ts(11.5, 600, ink);
        let ww = m.text_width(word, &bst);
        c.text((badge.x + (bw - ww) / 2.0, badge.y + (bh - 11.5 * 1.3) / 2.0), word, bst);
        let tx = left + bw + 12.0;
        c.text((tx, ty + (geo::LINE - 14.0 * 1.3) / 2.0), m.ellipsize(&l.text, left + inner - tx, &text), text);
        ty += geo::LINE;
    }
    let note = c.ts(12.5, 400, c.text2());
    for line in extra {
        ty += geo::GAP;
        c.text((left, ty + (geo::LINE - 12.5 * 1.3) / 2.0), m.ellipsize(&line, inner, &note), note);
        ty += geo::LINE;
    }
}

/// Footnotes wrapped to the page's width: what the report hides is read
/// whole in a narrow window, never cut with «…».
fn notes(c: &mut Ctx, x: f32, y: f32, w: f32, bottom: f32, lines: &[&str], m: &mut dyn Measure) -> f32 {
    let st = c.ts(12.0, 400, c.text2());
    let wrapped: Vec<String> = lines.iter().flat_map(|l| nova_paint::wrap::lines(l, w - 4.0, 4, &st, m).lines).collect();
    let wrapped: Vec<&str> = wrapped.iter().map(String::as_str).collect();
    c.footnotes(x, y, w, bottom, &wrapped, m)
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::*;

    fn scene_of(model: ReportModel) -> crate::Scene {
        let t = theme();
        let view = SettingsView::from(model);
        crate::build_settings(&ShellInput { settings: Some(&view), ..input(&t, &[]) }, (1100.0, 1800.0), 800.0, Default::default(), &mut Mono)
    }

    fn has(s: &crate::Scene, want: &str) -> bool {
        texts(s).iter().any(|x| x.contains(want))
    }

    #[test]
    fn what_runs_here_then_the_report_step_by_step() {
        let s = scene_of(sample_model());
        for a in [ReportAction::Make, ReportAction::Issue, ReportAction::Show, ReportAction::Open] {
            assert!(s.hits.iter().any(|h| h.action == a.into()), "{a:?}");
        }
        for want in ["Navision", "Сборка 0b8c13a4 от 15.11.2026 · Ubuntu 26.04.1 LTS", "Актуальна", "Этот компьютер", "AMD Ryzen 9 9900X", "Обновления",
            "Последнее: сегодня, 13:14", "Новый отчёт", "Собрать отчёт", "Что войдёт:", "Графика", "Последний отчёт · 2026-11-14 18:05",
            "novaos-report-2026-11-14-18-05.md", "Найдено: 1 факт", "Факт", "Вероятно", "К сведению", "Драйвер видеокарты NVIDIA не загружен",
            "Отправить разработчикам", "Создать issue", "Не удалось проверить: 2 пункта"] {
            assert!(has(&s, want), "{want}: {:?}", texts(&s));
        }
        // In the mockup's order.
        let y = |id: &str| plate(&s, id).unwrap().y;
        assert!(y("set-about") < y("set-report") && y("set-report") < y("set-report-last"));
    }

    #[test]
    fn each_state_says_itself_in_place() {
        let idle = scene_of(ReportModel { folder: "~/Documents".into(), ..Default::default() });
        assert!(has(&idle, "Отчёта ещё нет") && has(&idle, "Проверяю…"), "{:?}", texts(&idle));
        assert!(idle.hits.iter().any(|h| h.action == ReportAction::Issue.into()), "«Создать issue» makes one first");
        let failed = scene_of(ReportModel { state: ReportState::Failed("нет места".into()), ..Default::default() });
        assert!(has(&failed, "Отчёт не собран") && has(&failed, "нет места"));
        let dev = scene_of(ReportModel { about: About { known: true, dev: true, build: "Сборка из рабочей папки · dev".into(), ..Default::default() },
            ..Default::default() });
        assert!(has(&dev, "dev") && has(&dev, "scripts/promote"), "a build of the working folder says so");
        let waiting = scene_of(ReportModel { about: About { known: true, waiting: true, ..Default::default() }, ..Default::default() });
        assert!(has(&waiting, "Новая версия ждёт перезапуска"));
    }

    #[test]
    fn what_it_hides_is_read_whole_in_a_narrow_window() {
        let t = theme();
        let view = SettingsView::from(sample_model());
        let s = crate::build_settings(&ShellInput { settings: Some(&view), ..input(&t, &[]) }, (640.0, 1800.0), 800.0, Default::default(), &mut Mono);
        let all = texts(&s).join(" ");
        assert!(all.contains("окружения в отчёте нет."), "the last footnote ends whole: {all}");
        assert!(!texts(&s).iter().any(|x| x.starts_with("Имя пользователя") && x.ends_with('…')), "no footnote is cut");
    }

    #[test]
    fn while_it_is_made_there_are_no_buttons_to_press_twice() {
        let s = scene_of(ReportModel { state: ReportState::Making { issue: false }, folder: "~/Documents".into(), ..Default::default() });
        assert!(!s.hits.iter().any(|h| h.action == ReportAction::Make.into() || h.action == ReportAction::Issue.into()));
        assert!(has(&s, "Отчёт собирается…"));
    }

    #[test]
    fn a_report_with_no_findings_does_not_say_all_is_well() {
        let mut m = sample_model();
        if let ReportState::Done(d) = &mut m.state {
            d.lines.clear();
        }
        let s = scene_of(m);
        assert!(has(&s, "Это не значит, что всё исправно"), "{:?}", texts(&s));
    }
}
