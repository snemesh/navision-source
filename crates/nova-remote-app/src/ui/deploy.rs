// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Развернуть»: the sheet that asks for the server's sudo password, and the
//! page that follows the install ([`nova_remote_client::deploy`]): its step,
//! the last line the server printed and, if it failed, why.

use super::{field, text, Act, Look, Page};
use nova_anim::RectF;
use nova_edit::Field;
use nova_paint::Measure;
use nova_remote_client::deploy::Progress;
use nova_remote_client::Server;

/// The sheet: whose password, the field and why the last try did not take.
#[derive(Debug)]
pub struct Sheet {
    pub server: Server,
    pub password: Field,
    pub error: Option<String>,
}

impl Sheet {
    pub fn new(server: Server) -> Self {
        Self {
            server,
            password: Field::new(""),
            error: None,
        }
    }
}

/// How the install goes, as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Now {
    Running(Progress),
    Failed(String),
}

const W: f32 = 480.0;
const PAD: f32 = 28.0;
/// How the password field shows: dots.
pub const HOW: field::How<'static> = field::How { hint: "", mono: true, secret: true };

/// The sheet over `under` (the list it was opened from).
pub fn sheet(
    look: &Look,
    size: (f32, f32),
    sheet: &Sheet,
    under: Page,
    m: &mut dyn Measure,
) -> Page {
    let p = look.p();
    let mut page = Page {
        prims: under.prims,
        hits: Vec::new(),
    };
    look.fill(
        &mut page.prims,
        "scrim",
        RectF::new(0.0, 0.0, size.0, size.1),
        0.0,
        p.scrim,
    );
    let x = ((size.0 - W) / 2.0).max(16.0);
    let mut y = 56.0;
    let rect = RectF::new(x, y, W, 330.0);
    look.tile(&mut page.prims, "deploy-sheet", rect, 16.0);
    let (x, w) = (x + PAD, W - 2.0 * PAD);
    y += PAD;
    text(
        &mut page.prims,
        x,
        y,
        &format!("Развернуть на {}", sheet.server.name),
        look.text(20.0, 600, p.text),
    );
    y += 32.0;
    let small = look.text(13.0, 400, p.text_secondary);
    for line in [
        "Mac возьмёт свежий main с GitHub, сервер соберёт его",
        "и поставит NovaOS для Remote Navision. Первый раз — до часа.",
    ] {
        text(&mut page.prims, x, y, &m.ellipsize(line, w, &small), small);
        y += 18.0;
    }
    y += 18.0;
    text(&mut page.prims, x, y, "Пароль sudo (пусто, если sudo без пароля)", look.text(12.0, 600, p.text_secondary));
    let well = RectF::new(x, y + 20.0, w, field::H);
    // Only dots: the password is never drawn.
    field::draw(look, &mut page, "deploy-field", &sheet.password, true, &HOW, well, Act::Password, m);
    y = well.y + well.h + 12.0;
    text(
        &mut page.prims,
        x,
        y,
        "Пароль уходит в sudo по SSH и нигде не сохраняется.",
        look.text(12.0, 400, p.text_tertiary),
    );
    if let Some(error) = &sheet.error {
        text(
            &mut page.prims,
            x,
            y + 20.0,
            error,
            look.text(12.0, 500, look.theme.accent.danger),
        );
    }
    let go = "Развернуть";
    let go_x = x + w - look.button_w(go, m);
    let by = rect.y + rect.h - PAD - 32.0;
    look.button(
        &mut page,
        "deploy-go",
        go,
        true,
        (go_x, by),
        Act::StartDeploy,
        m,
    );
    look.button(
        &mut page,
        "deploy-cancel",
        "Отмена",
        false,
        (go_x - 8.0 - look.button_w("Отмена", m), by),
        Act::Cancel,
        m,
    );
    page
}

/// The page while it installs, or after it failed.
pub fn page(
    look: &Look,
    size: (f32, f32),
    server: &Server,
    now: &Now,
    m: &mut dyn Measure,
) -> Page {
    let p = look.p();
    let mut page = Page::default();
    look.fill(
        &mut page.prims,
        "bg",
        RectF::new(0.0, 0.0, size.0, size.1),
        0.0,
        p.solid_window,
    );
    let w = 480.0_f32.min(size.0 - 32.0);
    let x = ((size.0 - w) / 2.0).max(16.0);
    let mut y = (size.1 / 2.0 - 140.0).max(24.0);
    text(
        &mut page.prims,
        x,
        y,
        &format!("Разворачиваю {}", server.name),
        look.text(20.0, 600, p.text),
    );
    text(
        &mut page.prims,
        x,
        y + 28.0,
        &server.ssh,
        look.mono(12.0, p.text_secondary),
    );
    y += 64.0;
    let card = RectF::new(x, y, w, 96.0);
    look.tile(&mut page.prims, "deploy-card", card, 14.0);
    let (title, line, color) = match now {
        Now::Running(progress) => {
            let step = if progress.step.is_empty() {
                "Вхожу по SSH"
            } else {
                progress.step.as_str()
            };
            (step.to_owned(), progress.last.clone(), look.accent())
        }
        Now::Failed(why) => ("Не вышло".to_owned(), why.clone(), look.theme.accent.danger),
    };
    look.fill(
        &mut page.prims,
        "deploy-dot",
        RectF::new(x + 18.0, y + 24.0, 10.0, 10.0),
        5.0,
        color,
    );
    text(
        &mut page.prims,
        x + 38.0,
        y + 18.0,
        &m.ellipsize(&title, w - 56.0, &look.text(15.0, 600, p.text)),
        look.text(15.0, 600, p.text),
    );
    let small = look.mono(12.0, p.text_secondary);
    text(
        &mut page.prims,
        x + 18.0,
        y + 54.0,
        &m.ellipsize(&line, w - 36.0, &small),
        small,
    );
    y = card.y + card.h + 20.0;
    match now {
        Now::Running(_) => {
            let note = "Можно закрыть: сборка идёт на сервере, «Развернуть» снова покажет её ход.";
            let style = look.text(12.0, 400, p.text_tertiary);
            text(&mut page.prims, x, y, &m.ellipsize(note, w, &style), style);
            let hide = "К списку";
            look.button(
                &mut page,
                "deploy-hide",
                hide,
                false,
                (x + w - look.button_w(hide, m), y + 28.0),
                Act::Cancel,
                m,
            );
        }
        Now::Failed(_) => {
            let again = look.button(
                &mut page,
                "deploy-again",
                "Повторить",
                true,
                (x, y),
                Act::Deploy(server.name.clone()),
                m,
            );
            look.button(
                &mut page,
                "deploy-back",
                "К списку",
                false,
                (again.x + again.w + 8.0, y),
                Act::Cancel,
                m,
            );
        }
    }
    page
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;
    use nova_theme::Mode;

    fn server() -> Server {
        Server::new("", "user@ubuntu", 22).unwrap()
    }

    #[test]
    fn the_password_is_never_drawn() {
        let theme = theme();
        let mut sheet = Sheet::new(server());
        sheet.password.type_text("s3cret");
        let page = super::sheet(
            &Look {
                theme: &theme,
                mode: Mode::Light,
            },
            (920.0, 600.0),
            &sheet,
            Page::default(),
            &mut Mono,
        );
        let texts = texts(&page);
        assert!(texts.iter().all(|t| !t.contains("s3cret")), "{texts:?}");
        assert!(texts.contains(&"••••••"));
        assert_eq!(
            page.hit(press(&page, &Act::StartDeploy)),
            Some(&Act::StartDeploy)
        );
        assert_eq!(page.hit(press(&page, &Act::Cancel)), Some(&Act::Cancel));
    }

    #[test]
    fn the_page_says_the_step_or_why_it_failed() {
        let theme = theme();
        let look = Look {
            theme: &theme,
            mode: Mode::Dark,
        };
        let running = Now::Running(Progress {
            step: "NovaOS".into(),
            last: "Compiling nova-core".into(),
        });
        let page = page(&look, (920.0, 600.0), &server(), &running, &mut Mono);
        assert!(texts(&page).contains(&"NovaOS") && texts(&page).contains(&"Compiling nova-core"));
        assert_eq!(page.hit(press(&page, &Act::Cancel)), Some(&Act::Cancel));
        let failed = Now::Failed("Пароль sudo на ubuntu не подошёл".into());
        let page = super::page(&look, (920.0, 600.0), &server(), &failed, &mut Mono);
        assert!(texts(&page).contains(&"Пароль sudo на ubuntu не подошёл"));
        assert_eq!(
            page.hit(press(&page, &Act::Deploy("ubuntu".into()))),
            Some(&Act::Deploy("ubuntu".into()))
        );
    }
}
