// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A banner of the Помощник at the top right, where macOS shows its
//! notifications: a session finished, failed, waits for an approval or
//! asks a question or waits for its answer while the person looked elsewhere.
//! The violet disc with the spark says
//! whose it is, the first line what happened and to which session, the
//! second what was said, a third how many more came with it. A click opens
//! the session; the cross puts the banner away. It comes in from the right.

use super::*;

pub const W: f32 = 340.0;
const RADIUS: f32 = 20.0;
const PAD: f32 = 14.0;
const DISC: f32 = 36.0;
const ICON: f32 = 18.0;
const CLOSE: f32 = 20.0;
const LINE: f32 = 18.0;
/// It slides in from this far to the right.
const SLIDE: f32 = 24.0;
/// Under the key's indicator when that shows too.
const GAP: f32 = 8.0;

/// What happened, as the banner's first line says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeHead {
    Finished,
    Failed,
    Approval,
    /// The agent asks a question with options.
    Question,
    /// A task ended its turn asking the person in words (#1280).
    Asks,
    /// The system's own: the graphics driver's check at login (#1630).
    Gpu,
}

impl NoticeHead {
    fn words(self) -> &'static str {
        match self {
            NoticeHead::Finished => "Готово",
            NoticeHead::Failed => "Ошибка",
            NoticeHead::Approval => "Ждёт разрешения",
            NoticeHead::Question => "Спрашивает",
            NoticeHead::Asks => "Ждёт вашего ответа",
            NoticeHead::Gpu => "Видеокарта",
        }
    }
}

/// What the banner shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoticeView<'a> {
    pub head: NoticeHead,
    /// The session's title; empty: a chat with no message yet.
    pub title: &'a str,
    /// A task of the voice, not a chat.
    pub task: bool,
    /// What was said; a line each, at `\n` (the system's banner says
    /// under it what a click and the cross do).
    pub text: &'a str,
    /// Other sessions' news in the same banner.
    pub more: usize,
    /// How far in it is, 0 to 1.
    pub shown: f32,
    /// It stands at the very top ([`hud_top`] of the scene's windows when
    /// none: a client that draws it alone is told).
    pub top: Option<bool>,
}

/// A click on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeAction {
    /// Open the session it is about.
    Open,
    /// Put it away, with what came with it.
    Close,
}

/// «и ещё 3 сессии».
fn more_words(n: usize) -> String {
    format!("и ещё {}", nova_words::count(n, ["сессия", "сессии", "сессий"]))
}

fn height(v: &NoticeView) -> f32 {
    let lines = 1 + v.text.lines().filter(|l| !l.is_empty()).count() + usize::from(v.more > 0);
    PAD * 2.0 + LINE * lines as f32
}

/// The banner, under the indicator of a key that shows `hud` far in (none: no indicator).
pub(super) fn notice(c: &mut Ctx, v: &NoticeView, hud: Option<f32>, m: &mut dyn Measure) {
    let shown = v.shown.clamp(0.0, 1.0);
    if shown <= 0.0 {
        return;
    }
    let z = c.input.zone;
    let sh = c.shell();
    let fullscreen = v.top.unwrap_or_else(|| hud_top(c.input.windows));
    let mut y = if fullscreen { z.y + sh.screen_inset } else { control_rect(z, &sh).y };
    if let Some(hud) = hud {
        y += hud::H * hud.clamp(0.0, 1.0) + GAP;
    }
    let h = height(v).max(DISC + PAD * 2.0);
    let x = (z.x + z.w - sh.screen_inset - W).max(z.x + sh.screen_inset) + SLIDE * (1.0 - shown);
    let r = RectF::new(x, y, W, h);
    let start = c.prims.len();
    c.glass_pane("notice", r, RADIUS, &c.glass_drops());
    c.hits.push(Hit { rect: r, action: Action::Notice(NoticeAction::Open) });
    let disc = RectF::new(r.x + PAD, r.y + PAD, DISC, DISC);
    let glow = c.glow((4.0, 12.0, -4.0), c.violet()[1]);
    c.raised("notice-disc", disc, c.gradient(DISC / 2.0, c.violet()), &glow);
    c.icon(RectF::new(disc.x + (DISC - ICON) / 2.0, disc.y + (DISC - ICON) / 2.0, ICON, ICON), Icon::Spark, c.on_accent());

    let (x0, x1) = (disc.x + DISC + 12.0, r.x + r.w - PAD - CLOSE - 6.0);
    let close = RectF::new(r.x + r.w - PAD - CLOSE, r.y + PAD - 1.0, CLOSE, CLOSE);
    c.plate("notice-close", close, c.tile(CLOSE / 2.0));
    c.icon(RectF::new(close.x + 5.0, close.y + 5.0, CLOSE - 10.0, CLOSE - 10.0), Icon::Close, c.text2());
    c.hits.push(Hit { rect: close, action: Action::Notice(NoticeAction::Close) });

    let title = match (v.title.is_empty(), v.task) {
        // The system's banner names a problem, not a session.
        (false, _) if v.head == NoticeHead::Gpu => v.title.to_string(),
        (false, _) => format!("«{}»", v.title),
        (true, true) => "задача".into(),
        (true, false) => "новый чат".into(),
    };
    let head = c.ts(13.0, 600, c.text_color());
    let body = c.ts(12.0, 500, c.text2());
    let mut ly = r.y + PAD;
    c.text((x0, ly), m.ellipsize(&format!("{} — {title}", v.head.words()), x1 - x0, &head), head);
    let said = v.text.lines().filter(|l| !l.is_empty()).map(str::to_string);
    for line in said.chain((v.more > 0).then(|| more_words(v.more))) {
        ly += LINE;
        c.text((x0, ly), m.ellipsize(&line, r.x + r.w - PAD - x0, &body), body);
    }
    c.fade_from(start, shown);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn view() -> NoticeView<'static> {
        NoticeView { head: NoticeHead::Approval, title: "тесты NovaOS", task: true, text: "$ sudo apt install ripgrep", more: 0, shown: 1.0, top: None }
    }

    #[test]
    fn a_banner_at_the_top_right_opens_its_session_or_goes() {
        let t = theme();
        let s = build(&ShellInput { notice: Some(view()), ..input(&t, &[]) }, &mut Mono);
        let r = plate(&s, "notice").expect("the banner");
        let z = input(&t, &[]).zone;
        assert!(r.x + r.w > z.x + z.w - 40.0 && r.y < z.y + 80.0, "top right: {r:?}");
        assert!(texts(&s).iter().any(|t| t.starts_with("Ждёт разрешения — «тесты NovaOS»")), "{:?}", texts(&s));
        assert!(texts(&s).contains(&"$ sudo apt install ripgrep"));
        let asked = build(&ShellInput { notice: Some(NoticeView { head: NoticeHead::Question, text: "Какой формат?", ..view() }), ..input(&t, &[]) }, &mut Mono);
        assert!(texts(&asked).iter().any(|t| t.starts_with("Спрашивает — «тесты NovaOS»")), "{:?}", texts(&asked));
        let close = plate(&s, "notice-close").unwrap();
        let at = |x: f32, y: f32| s.hit_test(x, y).cloned();
        assert_eq!(at(close.x + 10.0, close.y + 10.0), Some(Action::Notice(NoticeAction::Close)), "the cross over the banner");
        assert_eq!(at(r.x + 60.0, r.y + r.h - 6.0), Some(Action::Notice(NoticeAction::Open)));
        assert!(plate(&build(&input(&t, &[]), &mut Mono), "notice").is_none());
    }

    #[test]
    fn a_question_in_words_says_it_waits_for_the_answer() {
        let t = theme();
        let asks = NoticeView { head: NoticeHead::Asks, text: "По #1209 жду вашего решения", ..view() };
        let s = build(&ShellInput { notice: Some(asks), ..input(&t, &[]) }, &mut Mono);
        assert!(texts(&s).iter().any(|t| t.starts_with("Ждёт вашего ответа — «тесты")), "#1280: {:?}", texts(&s));
        assert!(texts(&s).contains(&"По #1209 жду вашего решения"));
    }

    #[test]
    fn the_graphics_banner_names_the_problem_and_says_what_a_click_does() {
        let t = theme();
        let gpu = NoticeView { head: NoticeHead::Gpu, title: "рисует процессор", task: false, text: "Починю: поставлю драйвер NVIDIA\nНажмите — починить, × — не сейчас", ..view() };
        let s = build(&ShellInput { notice: Some(gpu), ..input(&t, &[]) }, &mut Mono);
        let all = texts(&s);
        // Whole, not cut with «…»: the words are chosen to fit the banner.
        assert!(all.contains(&"Видеокарта — рисует процессор"), "no quotes, not a session: {all:?}");
        assert!(all.contains(&"Починю: поставлю драйвер NVIDIA") && all.contains(&"Нажмите — починить, × — не сейчас"), "{all:?}");
        let one = plate(&build(&ShellInput { notice: Some(view()), ..input(&t, &[]) }, &mut Mono), "notice").unwrap();
        assert!(plate(&s, "notice").unwrap().h > one.h, "the hint is a line more");
    }

    #[test]
    fn the_banner_alone_hits_its_cross_too() {
        let t = theme();
        let s = crate::build_notice(&ShellInput { notice: Some(view()), ..input(&t, &[]) }, None, &mut Mono);
        let close = plate(&s, "notice-close").expect("the cross");
        assert_eq!(s.hit_test(close.x + 10.0, close.y + 10.0), Some(&Action::Notice(NoticeAction::Close)), "topmost first, as in build");
    }

    #[test]
    fn a_group_says_how_many_more_and_slides_in() {
        let t = theme();
        let one = plate(&build(&ShellInput { notice: Some(view()), ..input(&t, &[]) }, &mut Mono), "notice").unwrap();
        let s = build(&ShellInput { notice: Some(NoticeView { more: 3, ..view() }), ..input(&t, &[]) }, &mut Mono);
        assert!(texts(&s).contains(&"и ещё 3 сессии"));
        assert!(plate(&s, "notice").unwrap().h > one.h, "a line more");
        let coming = build(&ShellInput { notice: Some(NoticeView { shown: 0.3, ..view() }), ..input(&t, &[]) }, &mut Mono);
        assert!(plate(&coming, "notice").unwrap().x > one.x, "it comes from the right");
        let untitled = build(&ShellInput { notice: Some(NoticeView { title: "", task: false, head: NoticeHead::Finished, text: "", ..view() }), ..input(&t, &[]) }, &mut Mono);
        assert!(texts(&untitled).iter().any(|t| t.starts_with("Готово — новый чат")));
    }

    #[test]
    fn russian_counts_agree() {
        assert_eq!(more_words(1), "и ещё 1 сессия");
        assert_eq!(more_words(4), "и ещё 4 сессии");
        assert_eq!(more_words(11), "и ещё 11 сессий");
        assert_eq!(more_words(22), "и ещё 22 сессии");
        assert_eq!(more_words(5), "и ещё 5 сессий");
    }
}
