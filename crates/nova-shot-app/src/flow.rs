// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The AI arrow's round: the arrows change → they settle → the picture is
//! written with its marks → the agent is shown it → its answer streams
//! into the card → the picture and the answer go to the clipboard, and
//! the answer next to the picture as Markdown.

use crate::{
    ai::State,
    prompts::agent,
    save::{Job, Outcome},
    window::ShotWindow,
};
use nova_app::Cx;
use nova_shot::ai::{clipboard_text, markdown, message, INSTRUCTIONS};
use std::time::Instant;

impl ShotWindow {
    /// The document may have changed: the AI arrows are looked at again.
    pub(crate) fn changed(&mut self, now: Instant) {
        if self.pressing {
            return;
        }
        if let Some(doc) = &self.doc {
            self.analyst.note(doc.ai_arrows(), now);
        }
        self.tick(now);
    }

    /// AI arrows from the command line, drawn as if by hand; the AI is
    /// asked about them once they settle.
    pub(crate) fn draw_ai_arrows(&mut self, arrows: &[(nova_shot::Pt, nova_shot::Pt)]) {
        let Some(doc) = self.doc.as_mut() else { return };
        if arrows.is_empty() {
            return;
        }
        let tool = doc.tool;
        doc.set_tool(nova_shot::ToolKind::AiArrow);
        for (from, to) in arrows {
            doc.press(*from, 1.0, 1);
            doc.drag(*to, false);
            doc.release();
        }
        doc.set_tool(tool);
        doc.escape();
        let now = Instant::now();
        self.changed(now);
        // No need to wait: they are all there.
        self.ask_again(now);
    }

    /// Ask now with the same arrows (another prompt, «Заново»).
    pub(crate) fn ask_again(&mut self, now: Instant) {
        if let Some(doc) = &self.doc {
            self.analyst.again(doc.ai_arrows(), now);
        }
        self.tick(now);
    }

    /// Settled arrows start a round: first the picture is written.
    pub(crate) fn tick(&mut self, now: Instant) {
        if self.pressing {
            return;
        }
        let Some(doc) = self.doc.as_mut() else { return };
        if self.analyst.take_due(now).is_none() {
            return;
        }
        // A new answer is coming: the card opens to show it.
        self.folded = false;
        doc.end_typing();
        let dirty = doc.dirty();
        let job = Job {
            write: dirty.then(|| self.path.clone()),
            claim: self.claim.clone(),
            unchanged: Self::unchanged(&self.path, self.fresh, dirty),
            analyze: true,
            ..Job::new(doc.export(), doc.fonts(), doc.family().to_owned(), doc.changes())
        };
        self.saver.start(job, &self.waker);
    }

    /// The picture is written: show it to the agent with the arrows.
    fn show_to_agent(&mut self) {
        let (Some(doc), path) = (&self.doc, self.path.clone()) else { return };
        let crop = doc.crop();
        let size = (crop.w.round() as u32, crop.h.round() as u32);
        // The places of the arrows in the written picture (it is the crop).
        let arrows: Vec<_> = doc.ai_arrows().into_iter().map(|(n, a, b)| (n, (a.0 - crop.x, a.1 - crop.y), (b.0 - crop.x, b.1 - crop.y))).collect();
        let text = message(self.prompts.prompt(), &arrows, size);
        let settings = std::fs::read_to_string(nova_app::look::settings_path()).unwrap_or_default();
        let mut who = agent(&settings);
        if let Some(program) = &self.agent_program {
            who.program = Some(program.clone());
        }
        self.analyst.ask(&who, path, &text, INSTRUCTIONS, self.waker.clone());
    }

    /// The answer is there: the picture and it go to the clipboard.
    pub(crate) fn answered(&mut self) {
        self.copy_answer();
    }

    /// The picture as written and the answer: to the clipboard, and the
    /// answer next to the picture.
    pub(crate) fn copy_answer(&mut self) {
        let Some(doc) = &self.doc else { return };
        if self.analyst.text.trim().is_empty() {
            return;
        }
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let job = Job {
            unchanged: Self::unchanged(&self.path, self.fresh, false),
            copy: true,
            text: Some(clipboard_text(&self.analyst.text, &self.path)),
            markdown: Some(markdown(&self.analyst.text, &name)),
            answer: Some(self.answer.clone()),
            ..Job::new(doc.export(), doc.fonts(), doc.family().to_owned(), doc.changes())
        };
        self.saver.start(job, &self.waker);
    }

    /// Save the own prompt and ask with it.
    pub(crate) fn save_sheet(&mut self, now: Instant) {
        let Some(sheet) = self.sheet.take() else { return };
        self.prompts.own = sheet.text().to_owned();
        self.prompts.preset = nova_shot::ai::PRESETS.len();
        self.prompts.save_to(&self.prompts_path);
        self.ask_again(now);
    }

    /// A prompt picked in the menu: another one asks again (an empty own
    /// prompt is written first); the one in use only closes the menu.
    pub(crate) fn pick_prompt(&mut self, i: usize, now: Instant) {
        self.menu = false;
        if !self.prompts.choose(i) {
            return;
        }
        if self.prompts.own_chosen() && self.prompts.own.trim().is_empty() {
            self.sheet = Some(crate::sheet::Sheet::default());
            return;
        }
        self.prompts.save_to(&self.prompts_path);
        self.ask_again(now);
    }

    /// The answer and the picture's path to a new Помощник chat.
    pub(crate) fn hand_on(&mut self) {
        if self.analyst.text.trim().is_empty() {
            return;
        }
        let question = clipboard_text(&self.analyst.text, &self.path);
        self.handoff.send(question, &self.waker);
    }

    /// A save or a copy finished.
    pub(crate) fn finished(&mut self, cx: &mut Cx, done: Outcome) {
        let mut ok = true;
        match &done.written {
            Some(Ok(path)) => {
                if let Some(doc) = self.doc.as_mut() {
                    doc.mark_saved(done.changes);
                }
                // The marked copy's own file, which its first write took.
                (self.path, self.fresh, self.claim) = (path.clone(), false, None);
                self.originals.kept |= done.original;
                tracing::info!(path = %path.display(), "saved");
            }
            Some(Err(err)) => {
                ok = false;
                if done.analyze {
                    self.analyst.fail(format!("Снимок не сохранён: {err}"));
                }
                self.say(format!("Не сохранено: {err}"));
            }
            None => {}
        }
        if done.analyze && ok && self.analyst.state == State::Waiting {
            self.show_to_agent();
        }
        match &done.copied {
            Some(Ok(())) if ok && done.with_text => self.say("Снимок и описание скопированы"),
            Some(Ok(())) if ok => self.say("Скопировано в буфер обмена"),
            Some(Err(err)) => {
                ok = false;
                self.say(format!("Не скопировано: {err}"));
            }
            _ if ok && done.written.is_some() && !done.analyze => self.say("Сохранено"),
            _ => {}
        }
        if done.close && ok {
            cx.close();
        }
        cx.redraw();
    }
}

#[cfg(test)]
mod tests {
    use crate::{ai::State, ui::Act, window::tests::*};
    use nova_app::{App, Cx};
    use nova_shot::ToolKind;
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    #[test]
    fn an_ai_arrow_writes_the_picture_and_asks_the_agent() {
        let (mut w, path) = window();
        // An agent that is no agent: it exits at once.
        w.agent_program = Some("/bin/false".into());
        draw(&mut w);
        let v = w.view.unwrap();
        w.act(&mut Cx::default(), Act::Tool(ToolKind::AiArrow));
        drag(&mut w, (v.rect.x + 40.0, v.rect.y + 40.0), (v.rect.x + 300.0, v.rect.y + 200.0));
        assert_eq!(w.doc.as_ref().unwrap().ai_arrows().len(), 1);
        assert!(w.analyst.next_wake(Instant::now()).is_some(), "it waits for the arrows to settle");
        assert!(!w.saver.busy(), "nothing yet");
        // Once settled: the picture is written, then the agent is asked.
        std::thread::sleep(Duration::from_millis(1200));
        w.tick(Instant::now());
        assert_eq!(w.analyst.state, State::Waiting);
        settle(&mut w);
        assert!(!w.doc.as_ref().unwrap().dirty(), "the picture with the arrow is written");
        let until = Instant::now() + Duration::from_secs(10);
        while w.analyst.state == State::Running && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
            w.wake(&mut Cx::default());
        }
        assert!(matches!(w.analyst.state, State::Failed(_)), "{:?}", w.analyst.state);
        // The card shows it, with a way to ask again.
        draw(&mut w);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn the_menu_picks_a_prompt_and_the_answer_goes_on_to_pomoshnik() {
        let (mut w, path) = window();
        let kept = Arc::new(crate::handoff::tests::Kept::default());
        w.handoff = crate::handoff::Handoff::new(kept.clone());
        w.analyst.text = "Кнопка съехала".into();
        w.analyst.state = State::Done;
        draw(&mut w);
        w.act(&mut Cx::default(), Act::Preset);
        assert!(w.menu, "the prompt's name opens the menu");
        draw(&mut w);
        w.act(&mut Cx::default(), Act::Prompt(1));
        assert!(!w.menu && w.prompts.preset == 1);
        assert!(w.prompts_path.exists(), "the choice is kept");
        w.act(&mut Cx::default(), Act::AiSend);
        let until = Instant::now() + Duration::from_secs(5);
        while kept.0.lock().unwrap().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
            w.wake(&mut Cx::default());
        }
        let asked = kept.0.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].starts_with("Кнопка съехала") && asked[0].ends_with(&format!("Снимок: {}", path.display())), "{asked:?}");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    /// Two «Разметки» on one picture that is not a PNG: each writes its
    /// marks into a copy of its own («never over another file»), and a
    /// window's next save goes to the copy it wrote first.
    #[test]
    fn two_windows_on_one_picture_keep_their_own_copies() {
        const SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200"><rect width="400" height="200" fill="#336699"/></svg>"##;
        let dir = std::env::temp_dir().join(format!("nova-shot-two-windows-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("photo.svg");
        std::fs::write(&src, SVG).unwrap();
        let open = || {
            let mut w = crate::window::ShotWindow::open(src.clone(), nova_app::prints::waker());
            w.originals = crate::original::Originals::new(dir.join("originals"), &w.path);
            w
        };
        let (mut a, mut b) = (open(), open());
        assert_eq!(a.path, b.path, "both want the same name");
        let pngs = || std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".png")).count();
        assert_eq!(pngs(), 0, "nothing is written before a mark");
        let mark_and_save = |w: &mut crate::window::ShotWindow, at: f32| {
            draw(w);
            let v = w.view.unwrap();
            drag(w, (v.rect.x + at, v.rect.y + 20.0), (v.rect.x + at + 80.0, v.rect.y + 90.0));
            w.save(true, false, false);
            settle(w);
        };
        mark_and_save(&mut a, 20.0);
        let first = std::fs::read(&a.path).expect("the first copy is written");
        mark_and_save(&mut b, 200.0);
        assert_ne!(a.path, b.path, "the second window takes another name");
        assert_eq!(b.path, dir.join("photo (пометки 2).png"), "the window goes on with the copy it wrote");
        assert_eq!(std::fs::read(&a.path).unwrap(), first, "the first window's marks stay");
        assert_eq!(pngs(), 2);
        let a_path = a.path.clone();
        mark_and_save(&mut a, 100.0);
        assert_eq!(a.path, a_path, "the next save goes to the window's own copy");
        assert_ne!(std::fs::read(&a.path).unwrap(), first, "with the new mark");
        assert_eq!(pngs(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }
    /// The answer beside `shot.png`: a `shot.md` of the user's stays as it
    /// was, the answer goes to `shot (2).md`.
    #[test]
    fn the_answer_does_not_replace_the_users_own_md() {
        let (mut w, path) = window();
        let notes = path.with_extension("md");
        std::fs::write(&notes, "# Мои заметки о дизайне\n").unwrap();
        w.analyst.text = "Кнопка съехала.".into();
        w.copy_answer();
        settle(&mut w);
        let own = std::fs::read_to_string(&notes).unwrap();
        let answer = std::fs::read_to_string(path.with_file_name("shot (2).md"));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        assert_eq!(own, "# Мои заметки о дизайне\n", "the user's shot.md was overwritten by the answer");
        assert!(answer.unwrap().starts_with("Кнопка съехала."));
    }

    /// The window's next answer goes to the `.md` its first one wrote.
    #[test]
    fn the_next_answer_goes_to_the_windows_own_md() {
        let (mut w, path) = window();
        let md = path.with_extension("md");
        let _ = std::fs::remove_file(&md);
        w.analyst.text = "Первый ответ.".into();
        w.copy_answer();
        settle(&mut w);
        let first = std::fs::read_to_string(&md);
        w.analyst.text = "Второй ответ.".into();
        w.copy_answer();
        settle(&mut w);
        let second = std::fs::read_to_string(&md);
        let mds = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".md")).count();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
        assert!(first.unwrap().starts_with("Первый ответ."));
        assert!(second.unwrap().starts_with("Второй ответ."), "the second answer replaces the window's own first one");
        assert_eq!(mds, 1, "no second file");
    }
}
