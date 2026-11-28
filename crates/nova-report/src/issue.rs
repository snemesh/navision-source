// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An issue from a report, the way that needs no key of anyone's: GitHub's
//! own form for a new issue (`…/issues/new?title=…&body=…`) opens in the
//! user's browser with the title and the summary filled in. They sign in
//! there if they have not, read and change the text, attach the report's
//! file and press «Create» themselves: nothing is published without them,
//! and NovaOS keeps no token. The address is kept under [`URL_LIMIT`]: the
//! summary is cut to fit, and the full report goes as the attached file.

use crate::model::Kind;
use crate::Report;
use nova_paths::uri::percent_encode;
use std::fmt::Write;

pub use nova_settings::report::{repo, REPO, REPO_ENV};
/// The longest address opened. Why: GitHub answers 414 to a request line
/// past about 8 KB, and a Cyrillic letter takes six characters encoded.
/// What it cuts: lines of the summary from its end, then the evidence; the
/// file attached by hand has all of it.
pub const URL_LIMIT: usize = 7_500;

/// The issue's title: the first fact of the summary, else a plain one.
pub fn title(r: &Report) -> String {
    let first = r.findings.iter().find(|f| f.kind == Kind::Fact).or(r.findings.first());
    let what = first.map_or("Тормозит система".to_string(), |f| f.title.chars().take(90).collect());
    format!("Отчёт о системе: {what}")
}

/// The issue's text with at most `lines` of the summary's findings and
/// their evidence when `evidence`.
fn body(r: &Report, file: &str, lines: usize, evidence: bool) -> String {
    let mut out = String::new();
    out.push_str("## Что происходит\n\n<!-- Опишите своими словами: что тормозит, когда началось, что делали в этот момент -->\n\n");
    let _ = writeln!(out, "## Сводка отчёта\n\n**{}.**\n", crate::markdown::headline(r));
    for f in r.findings.iter().take(lines) {
        let _ = writeln!(out, "- {} [{}]: {}", f.kind.word(), f.area.word(), f.title);
        if evidence {
            if let Some(e) = f.evidence.first() {
                let _ = writeln!(out, "  - `{}`", e.replace('`', "'"));
            }
        }
    }
    if r.findings.len() > lines {
        let _ = writeln!(out, "- … ещё {} в файле отчёта", r.findings.len() - lines);
    }
    let _ = writeln!(out, "\n{}\n", r.about);
    let _ = writeln!(out, "## Полный отчёт\n\nПеретащите сюда файл `{file}` — в нём все подробности, без личных данных.");
    out
}

/// The address of the form for a new issue about `r`, whose file is named `file`.
pub fn url(r: &Report, file: &str) -> String {
    let make = |body: &str| format!("https://github.com/{}/issues/new?labels=bug&title={}&body={}", repo(), percent_encode(title(r).as_bytes()),
        percent_encode(body.as_bytes()));
    let mut lines = r.findings.len();
    let mut evidence = true;
    loop {
        let url = make(&body(r, file, lines, evidence));
        if url.len() <= URL_LIMIT || (lines == 0 && !evidence) {
            return url;
        }
        if evidence {
            evidence = false;
        } else {
            lines -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Area, Finding};

    fn report(n: usize) -> Report {
        let f = |i| Finding::new(Kind::Fact, Area::Driver,
            format!("Драйвер видеокарты NVIDIA не загружен, пункт {i}")).evidence("NVIDIA Corporation GP104 [GeForce GTX 1070] [10de:1b81]".repeat(3));
        Report { about: "Ubuntu 26.04.1 LTS, ядро 7.0.0-43".into(), findings: (0..n).map(f).collect(), ..Default::default() }
    }

    #[test]
    fn the_form_is_for_the_public_repository_with_title_and_summary() {
        let r = report(2);
        let u = url(&r, "novaos-report.md");
        assert!(u.starts_with("https://github.com/snemesh/navision/issues/new?labels=bug&title="), "{u}");
        let body = String::from_utf8(nova_paths::uri::percent_decode(u.split("&body=").nth(1).unwrap()).unwrap()).unwrap();
        assert!(body.contains("Драйвер видеокарты NVIDIA не загружен, пункт 1") && body.contains("novaos-report.md"), "{body}");
        assert!(title(&r).starts_with("Отчёт о системе: Драйвер"));
    }

    #[test]
    fn a_long_summary_is_cut_to_fit_the_address() {
        let u = url(&report(60), "f.md");
        assert!(u.len() <= URL_LIMIT, "{}", u.len());
        let body = String::from_utf8(nova_paths::uri::percent_decode(u.split("&body=").nth(1).unwrap()).unwrap()).unwrap();
        assert!(body.contains("ещё") && body.contains("в файле отчёта"), "what is cut is said");
    }
}
