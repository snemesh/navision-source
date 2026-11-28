// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The chosen program's card on «Процессы»: what it takes, its minute of
//! processor, who started it and how, its command; restart, end and kill
//! (each asks «Точно?» on the first click, and a dead one says why), and
//! questions for Помощник about it.

use super::chart::{self, digest, Line};
use super::lists::avatar;
use super::{look, Act, Question, View, D};
use crate::acts::{refusal, Status, Verb};
use crate::feed::MINUTE;
use crate::words;
use nova_anim::RectF;
use nova_app::Measure;
use nova_monitor::procs::{Group, Restart};
use nova_paint::{Icon, Tint};
use nova_words::{memory, rate};

/// The card for `gr` from the top of `r`; the y under it.
pub(super) fn card(d: &mut D, v: &View, gr: &Group, r: RectF, m: &mut dyn Measure) -> f32 {
    let h = height(d, v, gr, r.w, m);
    let t = RectF::new(r.x, r.y, r.w, h);
    d.tile("card", t);
    let (x, right) = (t.x + 22.0, t.x + t.w - 22.0);
    let w = right - x;
    let (ink, ink2, ink3) = (d.ink(), d.ink2(), d.ink3());
    avatar(d, RectF::new(x, t.y + 20.0, 44.0, 44.0), &gr.name, gr.kind);
    d.line_cut(x + 56.0, t.y + 18.0, 26.0, &gr.name, w - 56.0, d.ts(18.0, 700, ink), m);
    let kind = look::kind(gr.kind);
    d.line_cut(x + 56.0, t.y + 44.0, 18.0, &format!("{} · {}", look::kind_name(gr.kind).0, gr.starter), w - 56.0, d.ts(12.0, 500, d.hue(kind[1])), m);
    // Four numbers.
    let mut y = t.y + 82.0;
    let cw = (w - 10.0) / 2.0;
    let track = d.track();
    let stats = [
        ("процессор", words::fine_pct(gr.cpu)),
        ("память", memory(gr.rss)),
        ("диск", if gr.read + gr.write < 1000.0 { "—".into() } else { rate(gr.read + gr.write) }),
        ("потоки", gr.threads.to_string()),
    ];
    for (i, (label, value)) in stats.iter().enumerate() {
        let c = RectF::new(x + (i % 2) as f32 * (cw + 10.0), y + (i / 2) as f32 * 58.0, cw, 50.0);
        d.fill("stat", c, 14.0, track);
        d.line(c.x + 12.0, c.y + 5.0, 16.0, *label, d.ts(11.0, 500, ink3));
        d.line_cut(c.x + 12.0, c.y + 21.0, 24.0, value, cw - 20.0, d.ts(17.0, 700, ink), m);
    }
    y += 2.0 * 58.0 + 4.0;
    d.line(x, y, 18.0, "процессор за минуту", d.ts(11.0, 500, ink3));
    if let Some(hist) = v.feed.groups.get(&gr.key) {
        let hi = hist.max().max(0.02) * 1.15;
        let line = Line::new(hist.values(), MINUTE, hi, kind);
        let key = digest(("detail", gr.key.as_str()), line.values.iter().copied().chain([hi]));
        d.pic("detail-chart", key, RectF::new(x, y + 20.0, w, 70.0), |pw, ph, k| chart::area(pw, ph, k, &[line]));
        d.line_right(right, y, 18.0, &format!("пик {}", words::fine_pct(hist.max())), d.ts(11.0, 500, ink3), m);
    }
    y += 102.0;
    let head = gr.head();
    let owner = if gr.own { "ты".to_string() } else if head.uid == 0 { "root".into() } else { format!("пользователь {}", head.uid) };
    let facts = [
        ("Служба", if gr.unit.is_empty() { "—".to_string() } else { gr.unit.clone() }),
        ("Владелец", owner),
        ("Папка", gr.cwd.clone().unwrap_or_else(|| "—".into())),
        ("Процессов", gr.procs.len().to_string()),
        ("Работает", words::span(head.age)),
    ];
    for (label, value) in &facts {
        d.fact(x, right, y, label, value, None, m);
        y += 24.0;
    }
    y += 6.0;
    d.line(x, y, 18.0, "Команда", d.ts(11.0, 500, ink3));
    let cmd = if head.cmdline.is_empty() { format!("[{}]", head.comm) } else { head.cmdline.join(" ") };
    d.fill("cmd", RectF::new(x, y + 20.0, w, 30.0), 10.0, track);
    d.line_cut(x + 10.0, y + 20.0, 30.0, &cmd, w - 20.0, d.mono(11.5, 450, ink2), m);
    y += 62.0;
    // What can be done.
    let now = v.now;
    let mut bx = x;
    for (verb, label, icon) in VERBS {
        let armed = v.acts.is_armed(&gr.key, verb, now);
        let label = verb_label(v, gr, verb, label);
        let tint = if armed { Tint::Accent(look::BAD) } else { Tint::Clear };
        let dead = refusal(gr, verb);
        if bx + d.button_w(label, true, m) > right && bx > x {
            bx = x;
            y += 40.0;
        }
        let b = d.button(bx, y, label, Some(icon), tint, Act::Verb(gr.key.clone(), verb), dead, m);
        bx += b.w + 8.0;
    }
    y += 40.0;
    let how = match &gr.restart {
        Restart::UserUnit(u) => format!("Перезапуск: systemctl --user restart {u}"),
        Restart::Relaunch { .. } => "Перезапуск: завершить и запустить ту же команду снова".into(),
        Restart::Session => "Это сеанс NovaOS: его перезапускают из меню питания".into(),
        Restart::Root(_) => "Системная служба: ею управляет root".into(),
        Restart::No => "Завершить можно; «Убить» — если она не отвечает".into(),
    };
    let (line, color) = match v.acts.status.get(&gr.key) {
        Some(Status::Working(t)) => (t.clone(), look::kind(gr.kind)[1]),
        Some(Status::Done(t, _)) => (t.clone(), look::OK),
        Some(Status::Failed(t, _)) => (t.clone(), look::BAD),
        None => (how, ink3),
    };
    d.line_cut(x, y, 18.0, &line, w, d.ts(12.0, 500, if color == ink3 { ink3 } else { d.hue(color) }), m);
    y += 32.0;
    // Questions for Помощник.
    d.icon(RectF::new(x, y + 1.0, 16.0, 16.0), Icon::Spark, look::kind(nova_monitor::procs::Kind::Agent)[1]);
    d.line(x + 22.0, y, 18.0, "Спросить Помощника", d.ts(13.0, 650, ink));
    y += 28.0;
    let mut qx = x;
    for (q, label) in QUESTIONS {
        let bw = d.button_w(label, false, m);
        if qx + bw > right && qx > x {
            qx = x;
            y += 40.0;
        }
        d.button(qx, y, label, None, Tint::Clear, Act::Ask(gr.key.clone(), q), None, m);
        qx += bw + 8.0;
    }
    t.y + h
}

const QUESTIONS: [(Question, &str); 4] =
    [(Question::What, "Что это?"), (Question::Why, "Почему столько ест?"), (Question::Close, "Можно закрыть?"), (Question::Own, "Свой вопрос…")];

const VERBS: [(Verb, &str, Icon); 3] =
    [(Verb::Restart, "Перезапустить", Icon::Restart), (Verb::End, "Завершить", Icon::Stop), (Verb::Kill, "Убить", Icon::Close)];

/// A verb's button label: «Точно …?» while armed.
fn verb_label(v: &View, gr: &Group, verb: Verb, label: &'static str) -> &'static str {
    match (v.acts.is_armed(&gr.key, verb, v.now), verb) {
        (false, _) => label,
        (true, Verb::Restart) => "Точно перезапустить?",
        (true, Verb::End) => "Точно завершить?",
        (true, Verb::Kill) => "Точно убить?",
    }
}

/// Rows the buttons of `widths` take in a line `w` wide, 8 apart.
fn rows(widths: &[f32], w: f32) -> usize {
    let (mut rows, mut used) = (1, 0.0);
    for &bw in widths {
        if used > 0.0 && used + bw > w {
            rows += 1;
            used = 0.0;
        }
        used += bw + 8.0;
    }
    rows
}

/// The card's height at width `w`: its parts, the buttons and questions in as many rows as they wrap to.
fn height(d: &D, v: &View, gr: &Group, w: f32, m: &mut dyn Measure) -> f32 {
    let inner = w - 44.0;
    let verbs: Vec<f32> = VERBS.iter().map(|(verb, label, _)| d.button_w(verb_label(v, gr, *verb, label), true, m)).collect();
    let asks: Vec<f32> = QUESTIONS.iter().map(|(_, label)| d.button_w(label, false, m)).collect();
    let (verbs, asks) = (rows(&verbs, inner), rows(&asks, inner));
    82.0 + 120.0 + 102.0 + 5.0 * 24.0 + 6.0 + 62.0 + 40.0 * verbs as f32 + 32.0 + 28.0 + 40.0 * asks as f32 + 14.0
}

/// What Помощник is asked about `gr`, the program described so it need not look it up first.
pub fn question(gr: &Group, q: Question) -> String {
    let head = gr.head();
    let cmd = if head.cmdline.is_empty() { head.comm.clone() } else { head.cmdline.join(" ") };
    let unit = if gr.unit.is_empty() { String::new() } else { format!(", unit {}", gr.unit) };
    let about = format!(
        "«{}» в Мониторинге NovaOS: {}, pid {}, команда `{cmd}`{unit}, запустил: {}; сейчас {} процессора, {} памяти.",
        gr.name,
        words::processes(gr.procs.len()),
        head.pid,
        gr.starter,
        words::fine_pct(gr.cpu),
        memory(gr.rss)
    );
    let ask = match q {
        Question::What => "Что это за программа и зачем она работает?",
        Question::Why => "Почему она столько ест и нормально ли это?",
        Question::Close => "Можно ли её закрыть или перезапустить без вреда?",
        Question::Own => "",
    };
    if ask.is_empty() { format!("{about}\n") } else { format!("{about}\n{ask}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_monitor::procs::{Kind, Proc};

    #[test]
    fn buttons_wrap_into_rows() {
        assert_eq!(rows(&[100.0, 100.0, 100.0], 400.0), 1);
        assert_eq!(rows(&[150.0, 150.0, 150.0], 400.0), 2, "the third does not fit after two and 16 of gaps");
        assert_eq!(rows(&[500.0, 100.0], 400.0), 2, "a button wider than the line still takes a row of its own");
    }

    #[test]
    fn the_question_carries_the_program() {
        let p = Proc { pid: 42, ppid: 1, comm: "chrome".into(), cmdline: vec!["chrome".into(), "--x".into()], uid: 1000, cpu: 0.2, rss: 1 << 30, read: 0.0, write: 0.0, threads: 30, age: 60 };
        let g = Group {
            key: "k".into(),
            name: "Chrome".into(),
            kind: Kind::App,
            unit: "app-nova-chrome-42.scope".into(),
            starter: "ты, из NovaOS".into(),
            cwd: None,
            procs: vec![p],
            head: 0,
            restart: Restart::No,
            own: true,
            cpu: 0.2,
            rss: 1 << 30,
            read: 0.0,
            write: 0.0,
            threads: 30,
        };
        let q = question(&g, Question::Why);
        assert!(q.contains("pid 42") && q.contains("`chrome --x`") && q.contains("20 %") && q.ends_with("нормально ли это?"), "{q}");
        assert!(question(&g, Question::Own).ends_with('\n'), "the user's own question goes after it");
    }
}
