// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The report as one Markdown file a person reads and sends as it is: who
//! made it and when, what it holds and what it hides, the summary (facts,
//! what is likely, what to know), what was not checked, then the technical
//! details section by section.

use crate::model::{Finding, Kind, Section};
use crate::Report;
use std::fmt::Write;

/// What the report holds and leaves out, said at its top and on the page
/// of Settings before it is made.
pub const PRIVACY: &str = "Отчёт сделан на этом компьютере и сам никуда не отправляется. \
Имя пользователя и компьютера, адреса в сети, e-mail, серийные номера, ключи и токены в нём заменены; \
переписок, паролей, истории браузера и переменных окружения в нём нет. Перед отправкой его можно прочитать целиком.";

/// A table cell: no line breaks, `|` escaped.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

/// A line inside a fenced block: no fence of its own.
fn fenced(s: &str) -> String {
    s.replace("```", "ʼʼʼ")
}

/// The summary's first line.
pub fn headline(r: &Report) -> String {
    let count = |k: Kind| r.findings.iter().filter(|f| f.kind == k).count();
    let (facts, likely) = (count(Kind::Fact), count(Kind::Likely));
    let gaps = r.gaps.len();
    let not_checked = if gaps > 0 { format!("; не проверено: {}", nova_words::count(gaps, ["пункт", "пункта", "пунктов"])) } else { String::new() };
    match (facts, likely) {
        (0, 0) => format!("Среди проверенного явных причин не найдено{not_checked}"),
        _ => format!(
            "Найдено: {}, {}{not_checked}",
            nova_words::count(facts, ["факт", "факта", "фактов"]),
            nova_words::count(likely, ["вероятная причина", "вероятные причины", "вероятных причин"])
        ),
    }
}

fn finding(out: &mut String, f: &Finding) {
    let _ = write!(out, "- **[{}]** {}", f.area.word(), f.title);
    if !f.advice.is_empty() {
        let _ = write!(out, ". *{}*", f.advice);
    }
    out.push('\n');
    for e in &f.evidence {
        let _ = writeln!(out, "  - `{}`", e.replace('`', "'"));
    }
}

/// The summary: headline, findings by kind, what was not checked.
pub fn summary(r: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "**{}.**\n", headline(r));
    if !r.findings.iter().any(|f| f.kind != Kind::Note) {
        out.push_str("Это не значит, что всё исправно: по одному снимку нельзя найти любую неисправность, а часть сведений прочитать не удалось (ниже).\n\n");
    }
    for (kind, title) in [(Kind::Fact, "Факты"), (Kind::Likely, "Вероятные причины (не доказаны)"), (Kind::Note, "К сведению")] {
        let list: Vec<&Finding> = r.findings.iter().filter(|f| f.kind == kind).collect();
        if list.is_empty() {
            continue;
        }
        let _ = writeln!(out, "### {title}\n");
        for f in list {
            finding(&mut out, f);
        }
        out.push('\n');
    }
    out
}

fn section(out: &mut String, s: &Section) {
    let _ = writeln!(out, "### {}\n", s.title);
    if !s.rows.is_empty() {
        out.push_str("| | |\n|---|---|\n");
        for (k, v) in &s.rows {
            let _ = writeln!(out, "| {} | {} |", cell(k), cell(v));
        }
        out.push('\n');
    }
    for b in &s.blocks {
        let more = if b.more > 0 { format!(" — последние {}, ещё {} раньше не показаны", b.lines.len(), b.more) } else { String::new() };
        let _ = writeln!(out, "**{}**{more}\n\n```text", b.caption);
        for l in &b.lines {
            let _ = writeln!(out, "{}", fenced(l));
        }
        out.push_str("```\n\n");
    }
}

/// The whole report.
pub fn render(r: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Отчёт о системе NovaOS\n");
    let _ = writeln!(out, "Сделан: {} · {}\n", r.made, r.about);
    let _ = writeln!(out, "> {PRIVACY}\n");
    out.push_str("## Сводка\n\n");
    out.push_str(&summary(r));
    if !r.gaps.is_empty() {
        out.push_str("## Чего не хватает (не проверено)\n\n");
        for g in &r.gaps {
            let _ = writeln!(out, "- {} — {}", g.what, g.why);
        }
        out.push('\n');
    }
    out.push_str("## Технические подробности\n\n");
    for s in &r.sections {
        section(&mut out, s);
    }
    let _ = writeln!(out, "---\nСобран за {} с программой nova-report.", nova_words::decimal(r.took, 1));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Area, Gap};

    fn report() -> Report {
        let mut s = Section::new("Графика");
        s.row("Карта card1", "NVIDIA | GTX 1070");
        s.block("Ядро: графика", vec!["NVRM: Xid ```79```".into()], 5);
        Report {
            made: "2026-11-14 18:05:33 +0100".into(),
            about: "Ubuntu 26.04.1 LTS, ядро 7.0.0-43".into(),
            findings: vec![Finding::new(Kind::Fact, Area::Driver, "Драйвер NVIDIA не загружен").advice("Проверить nvidia-smi").evidence("GP104 `GTX 1070`")],
            gaps: vec![Gap::new("SMART", "udisks2 не ответил")],
            sections: vec![s],
            took: 2.34,
        }
    }

    #[test]
    fn the_file_has_summary_gaps_and_details_in_order() {
        let md = render(&report());
        let at = |s: &str| md.find(s).unwrap_or_else(|| panic!("{s} in\n{md}"));
        assert!(at("# Отчёт о системе NovaOS") < at("## Сводка"));
        assert!(at("## Сводка") < at("## Чего не хватает") && at("## Чего не хватает") < at("## Технические подробности"));
        assert!(md.contains("**Найдено: 1 факт, 0 вероятных причин; не проверено: 1 пункт.**"));
        assert!(md.contains("- **[драйвер]** Драйвер NVIDIA не загружен. *Проверить nvidia-smi*"));
        assert!(md.contains("  - `GP104 'GTX 1070'`"), "a backtick inside code is no end of it");
        assert!(md.contains("| Карта card1 | NVIDIA \\| GTX 1070 |"));
        assert!(md.contains("NVRM: Xid ʼʼʼ79ʼʼʼ"), "no fence inside a block");
        assert!(md.contains("Собран за 2,3 с"));
    }

    #[test]
    fn no_findings_is_not_all_in_order() {
        let mut r = report();
        r.findings.clear();
        let md = render(&r);
        assert!(md.contains("Среди проверенного явных причин не найдено; не проверено: 1 пункт"));
        assert!(md.contains("Это не значит, что всё исправно"));
    }
}
