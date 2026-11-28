// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The speed test sheet (`kind === 'bench'` of the mockup): two tiles with
//! the read and write rates, the run's bar and what it is doing, the chart
//! of the result, the write toggle (dead with its reason, or with the line
//! of what it unmounts) and «Начать», «Остановить», «Ещё раз».

use super::{chart, Col, GAP};
use crate::sheet::{BenchSheet, Toggle};
use crate::speed::{words, Run, State};
use crate::ui::{Act, Frame};
use nova_anim::RectF;
use nova_app::Measure;
use nova_disks::bench::{BenchResult, Phase};
use nova_paint::{PlateStyle, Tint};

/// `.bench .tile`: 12 × 14 padding around a 14 px eyebrow and a 30 px value.
const TILE_H: f32 = 12.0 + 14.0 + 2.0 + 30.0 + 12.0;

fn tiles(c: &mut Col, read: Option<f64>, write: Option<f64>, m: &mut dyn Measure) {
    let tw = (c.w - 10.0) / 2.0;
    for (i, (label, rate)) in [("Чтение", read), ("Запись", write)].into_iter().enumerate() {
        let r = RectF::new(c.x + i as f32 * (tw + 10.0), c.y, tw, TILE_H);
        c.d.tile("bench", r, 16.0);
        let eb = c.d.mono(10.5, 500, c.d.ink2(), 0.12);
        c.d.line(r.x + 14.0, r.y + 12.0, 14.0, label.to_uppercase(), eb);
        let (n, unit) = match rate {
            Some(bps) => words::rate_num(bps),
            None => ("—".to_string(), "ГБ/с"),
        };
        let vs = nova_paint::TextStyle { tracking: -0.02, ..c.d.ts(26.0, 700, c.d.ink()) };
        let vy = r.y + 12.0 + 14.0 + 2.0;
        c.d.line(r.x + 14.0, vy, 30.0, n.clone(), vs);
        let us = c.d.ts(13.0, 500, c.d.ink2());
        let nx = r.x + 14.0 + m.text_width(&n, &vs) + 4.0;
        // The unit sits on the value's baseline.
        c.d.line(nx, vy + 6.0, 24.0, unit, us);
    }
    c.y += TILE_H + GAP;
}

/// `.job .bar`: 6 px, the accent running left to right.
fn bar(c: &mut Col, done: f32) {
    let r = RectF::new(c.x, c.y, c.w, 6.0);
    let track = c.d.p.track;
    c.d.fill("bench-bar", r, 3.0, track);
    if done > 0.0 {
        let style = PlateStyle { across: true, ..PlateStyle::fill(3.0, c.d.acc[0], c.d.acc[1]) };
        c.d.plate("bench-fill", RectF::new(r.x, r.y, (r.w * done.min(1.0)).max(6.0), 6.0), style);
    }
    c.y += 6.0 + 8.0;
}

/// What the run is doing, or what the saved result says.
fn status(run: Option<&Run>, saved: Option<&BenchResult>) -> Option<(String, bool)> {
    let summary = |r: &BenchResult| {
        let mut parts = Vec::new();
        if let Some(s) = r.read_stats() {
            parts.push(format!("чтение от {} до {}", words::rate(s.min), words::rate(s.max)));
        }
        if let Some(a) = r.access_time() {
            parts.push(format!("доступ {}", words::access(a)));
        }
        let mut text = parts.join(", ");
        if !r.direct && !r.read.is_empty() {
            text.push_str(" · без O_DIRECT, цифры завышены кэшем");
        }
        text
    };
    match run {
        Some(r) => Some(match &r.state {
            State::Running => match r.phase {
                Phase::Freeing => ("Отмонтирую тома на диске: система может спросить пароль администратора.".into(), false),
                Phase::Restoring => ("Монтирую тома обратно…".into(), false),
                Phase::Opening => ("Открываю диск: система может спросить пароль администратора.".into(), false),
                Phase::Transfer => (format!("{} по всему диску: {} из 100 замеров.", if r.write { "Читаю и пишу" } else { "Читаю" }, r.result.read.len()), false),
                Phase::Access => ("Время доступа: случайные чтения по 4 КБ.".into(), false),
            },
            State::Done | State::Stopped | State::Failed(_) => {
                let (text, failed) = match &r.state {
                    State::Done => (format!("Готово: {}.", summary(&r.result)), false),
                    State::Failed(why) => (why.clone(), true),
                    _ => ("Остановлено.".into(), false),
                };
                match r.restored.as_ref().map(|b| (b.clean(), words::restored(b))) {
                    Some((true, _)) => (format!("{text} Тома снова смонтированы."), failed),
                    Some((false, Some(problem))) => (format!("{text} {problem}"), true),
                    _ => (text, failed),
                }
            }
        }),
        None => saved.map(|s| (format!("Замер от {}: {}.", words::day(s.when, words::now()), summary(s)), false)),
    }
}

pub(super) fn sheet(c: &mut Col, f: &Frame, b: &BenchSheet, m: &mut dyn Measure) {
    let acc = c.d.acc;
    c.header(nova_paint::Icon::Gauge, acc, "Тест скорости", &b.about, m);
    let drive = f.snap.drive(&b.drive).or_else(|| f.images.iter().find(|d| d.id == b.drive));
    let run = f.speed.run_of(&b.drive);
    let saved = drive.and_then(|d| f.speed.last(d));
    let shown = run.map(|r| &r.result).filter(|r| !r.read.is_empty()).or(saved.filter(|_| run.is_none_or(|r| r.state != State::Running)));
    tiles(c, shown.and_then(|r| r.read_stats()).map(|s| s.avg), shown.and_then(|r| r.write_stats()).map(|s| s.avg), m);
    let running = run.is_some_and(|r| r.state == State::Running);
    bar(c, run.map_or(0.0, |r| if r.state == State::Done { 1.0 } else { r.done }));
    match status(run, saved) {
        Some((text, failed)) => {
            let color = if failed { c.d.danger() } else { c.d.ink2() };
            c.hint(&text, color, m);
        }
        None => c.y += GAP - 8.0,
    }
    if let Some(r) = shown.filter(|r| !r.read.is_empty()) {
        chart::chart(c, r, m);
    }
    c.option("Проверять запись", &b.small(), b.write && b.no_write.is_none(), Toggle::Write, b.no_write.as_deref(), m);
    if let Some(line) = b.frees_line() {
        c.y -= GAP - 2.0;
        let ink = c.d.ink();
        c.hint(&line, ink, m);
    }
    let pri = Tint::Accent(acc[1]);
    let main = if running {
        ("Остановить", Act::BenchStop, Tint::Clear)
    } else if run.is_some() {
        ("Ещё раз", Act::SheetNext, pri)
    } else {
        ("Начать", Act::SheetNext, pri)
    };
    c.footer(None, &[("Закрыть", Act::SheetCancel, Tint::Clear), main], m);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::bench::Sample;

    #[test]
    fn status_lines() {
        let mut run = Run { id: 1, drive: Default::default(), write: true, phase: Phase::Transfer, done: 0.3, result: BenchResult::default(), state: State::Running, restored: None };
        run.result.read = vec![Sample { offset: 0, rate: 6.9e9 }; 30];
        assert_eq!(status(Some(&run), None).unwrap().0, "Читаю и пишу по всему диску: 30 из 100 замеров.");
        run.phase = Phase::Opening;
        assert!(status(Some(&run), None).unwrap().0.contains("пароль"));
        run.state = State::Failed("Нужен агент паролей".into());
        assert_eq!(status(Some(&run), None), Some(("Нужен агент паролей".into(), true)));
        run.state = State::Done;
        run.result.direct = true;
        assert_eq!(status(Some(&run), None).unwrap().0, "Готово: чтение от 6,9 ГБ/с до 6,9 ГБ/с.");
        assert_eq!(status(None, None), None);
        run.restored = Some(nova_disks::bench::Restored { mounted: vec!["/srv/ssd".into()], ..Default::default() });
        assert_eq!(status(Some(&run), None).unwrap().0, "Готово: чтение от 6,9 ГБ/с до 6,9 ГБ/с. Тома снова смонтированы.");
        run.restored = Some(nova_disks::bench::Restored { failed: vec![("/srv/ssd".into(), nova_disks::OpError::Busy("x".into()))], ..Default::default() });
        let (text, red) = status(Some(&run), None).unwrap();
        assert!(red && text.contains("/srv/ssd не смонтировался обратно"), "{text}");
        run.state = State::Running;
        run.phase = Phase::Freeing;
        assert!(status(Some(&run), None).unwrap().0.starts_with("Отмонтирую"));
    }
}
