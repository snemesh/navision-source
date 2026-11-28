// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Телефон: the iPhone app «Navision Connect» and this computer. «Доступ с телефона» switches listening on or off
//! (it takes effect when the agents' service starts again); «Подключить телефон» — the projects a new phone may see,
//! whether it may write, and the button that puts up a one-use QR with its five minutes running out; then the phones
//! paired, each revoked after a question. Without the phone service (not installed) the page says so, offers
//! «Установить» (switching access on installs it too: the owner's password in NovaOS's window) and nothing it cannot
//! do. The model is the window's own (`nova_settings::phone`).
use super::*;
use nova_settings::phone::{Access, Code, Phone, PhoneAction, PhoneModel, Pick, Service};

/// Телефон in the registry.
pub struct Page;

const ACCESS: &str = "Доступ с телефона";
const CONNECT: &str = "Подключить телефон";
const SAY: &str = "Может писать";
const DECIDE: &str = "Может отвечать на вопросы";
const PHONES: &str = "Телефоны";
const INSTALL: &str = "Установить";
const ITEMS: &[&str] = &[ACCESS, CONNECT, SAY, PHONES];
/// Under the switch: the service reads the file when it starts.
const RESTART: &str = "Включение действует сразу, выключение — после перезапуска службы агентов.";
/// Beside the QR.
const SCAN: &str = "Отсканируйте в приложении «Navision Connect». Привязку подтвердите в окне NovaOS, сверив шестизначный код.";

/// The QR's side and its quiet zone, in modules (four, as the standard asks).
const QR: f32 = 200.0;
const QUIET: u32 = 4;
/// The row with the QR: its padding around the code.
const QR_PAD: f32 = 16.0;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Телефон"
    }
    fn words(&self) -> &'static str {
        "телефон айфон iphone пульт привязка привязать qr код отозвать phone pair remote companion"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Телефон", "iPhone с приложением «Navision Connect»")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Smartphone, a.sky)
    }
    fn items(&self) -> &'static [&'static str] {
        ITEMS
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        tests::sample().into()
    }
}

impl From<PhoneModel> for SettingsView<'_> {
    fn from(v: PhoneModel) -> Self {
        SettingsView::new(section::PHONE, v)
    }
}

impl PageAction for PhoneAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            PhoneAction::Access(_) => fixed(Role::Switch, ACCESS),
            PhoneAction::Install => fixed(Role::Button, "Установить службу телефона"),
            PhoneAction::Project(_) => drawn(Role::Switch, "Проект"),
            PhoneAction::Say => fixed(Role::Switch, SAY),
            PhoneAction::Decide => fixed(Role::Switch, DECIDE),
            PhoneAction::Connect => drawn(Role::Button, CONNECT),
            PhoneAction::CloseCode => drawn(Role::Button, "Убрать код"),
            PhoneAction::Revoke(_) => drawn(Role::Button, "Отозвать"),
            PhoneAction::RevokeYes => drawn(Role::Button, "Отозвать"),
            PhoneAction::RevokeNo => drawn(Role::Button, "Отмена"),
        }
    }
    fn pressable(&self) -> bool {
        true
    }
}

/// The switch row's line under its title.
fn access_sub(v: &PhoneModel) -> String {
    match &v.access {
        Access::Checking => "Проверяю…".into(),
        Access::Off => "Приложение «Navision Connect» на iPhone в вашей сети или Tailscale".into(),
        Access::On(at) => format!("Слушает {}", at.join(", ")),
    }
}

/// Why «Подключить телефон» cannot make a code now; `None` when it can.
fn blocked(v: &PhoneModel) -> Option<&'static str> {
    match (&v.service, &v.access) {
        (Service::Missing, _) => Some("Служба телефона не установлена"),
        (Service::Installing, _) => Some("Служба телефона устанавливается…"),
        (Service::Checking, _) | (_, Access::Checking) => Some("Проверяю…"),
        (Service::Trouble(_), _) => Some("Служба телефона не отвечает"),
        (_, Access::Off) => Some("Сначала включите доступ с телефона"),
        _ if v.chosen().is_empty() => Some("Выберите хотя бы один проект"),
        _ if v.code == Code::Asking => Some("Готовлю код…"),
        _ => None,
    }
}

/// A phone's rights as a person says them.
fn rights(p: &Phone) -> &'static str {
    match (p.say, p.decide) {
        (true, true) => "читать, писать и решать",
        (true, false) => "читать и писать",
        (false, true) => "читать и решать",
        (false, false) => "только читать",
    }
}

/// Minutes and seconds left: «4:59».
fn clock(left: u32) -> String {
    format!("{}:{:02}", left / 60, left % 60)
}

impl Body for PhoneModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w) = (area.x, area.w);
        let sky = c.input.theme.accent.sky;
        let mut g = Group::new(c, "set-phone-access", x, area.y, w);
        let on = matches!(self.access, Access::On(_));
        // While the service installs the switch waits: its answer may write the access file.
        let waits = self.access == Access::Checking || self.service == Service::Installing;
        let trail = if waits { Trail::None } else { Trail::Switch(on, PhoneAction::Access(!on).into()) };
        g.row(c, Row::new("set-phone-access", ACCESS, &access_sub(self), trail).icon(Icon::Smartphone, sky), m);
        let mut y = g.end(c);
        y = c.footnotes(x, y, w, f32::MAX, &[RESTART], m);
        if let Some(why) = service_note(&self.service) {
            y = service(c, &self.service, why, x, y + row::GROUP_GAP, w, m);
        }
        y = connect(c, self, x, y + row::GROUP_GAP, w, m);
        if self.service == Service::Ready {
            y = phones(c, self, x, y + row::GROUP_GAP, w, m);
        }
        if let Some(note) = &self.note {
            // A note may say two things, a line each: a line is cut where the page ends.
            let lines: Vec<&str> = note.lines().collect();
            c.footnotes(x, y, w, f32::MAX, &lines, m);
        }
    }
}

/// The service's trouble as a title and a line, or nothing when it answers (or is still asked).
fn service_note(s: &Service) -> Option<(&'static str, String)> {
    match s {
        Service::Missing => Some(("Служба телефона не установлена",
            "Установите её: NovaOS спросит пароль администратора".into())),
        Service::Installing => Some(("Устанавливаю службу телефона", "Подтвердите паролем администратора в окне NovaOS".into())),
        Service::Trouble(why) => Some(("Служба телефона не ответила", why.clone())),
        Service::Checking | Service::Ready => None,
    }
}

/// The service's row: what is wrong and, when it is not installed, «Установить»; returns the bottom.
fn service(c: &mut Ctx, s: &Service, (title, sub): (&str, String), x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let mut g = Group::new(c, "set-phone-service", x, y, w);
    let tone = if *s == Service::Installing { c.input.theme.accent.sky } else { c.input.theme.accent.rose };
    if *s != Service::Missing {
        g.row(c, Row::new("set-phone-service", title, &sub, Trail::None).icon(Icon::Server, tone), m);
        return g.end(c);
    }
    let size = Size::S;
    let room = c.button_width(size, INSTALL, m);
    let placed = g.row(c, Row::new("set-phone-service", title, &sub, Trail::Space(room, size.height())).icon(Icon::Server, tone), m);
    let buttons = [(Tint::Accent(c.accent()[1]), INSTALL, Action::from(PhoneAction::Install))];
    c.row_buttons("set-phone-install-btn", title, placed.control.x + placed.control.w, placed.control.y, size, &buttons, m);
    g.end(c)
}

/// «Подключить телефон»: the projects, «Может писать», «Может отвечать на вопросы», the button, and the code once made; returns the bottom.
fn connect(c: &mut Ctx, v: &PhoneModel, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, CONNECT);
    let mut g = Group::new(c, "set-phone-connect", x, y, w);
    let violet = c.violet();
    match &v.projects {
        None => { g.row(c, Row::new("set-phone-projects", "Проекты", v.projects_note.as_deref().unwrap_or("Читаю проекты…"), Trail::None), m); }
        Some(list) if list.is_empty() => {
            g.row(c, Row::new("set-phone-projects", "Проектов пока нет", "Создайте проект в Помощнике: телефон видит только выбранные", Trail::None), m);
        }
        Some(list) => for (i, Pick { name, chosen, .. }) in list.iter().enumerate() {
            let id = format!("set-phone-project-{i}");
            g.row(c, Row::new(&id, name, "", Trail::Switch(*chosen, PhoneAction::Project(i).into())).icon(Icon::Briefcase, violet), m);
        },
    }
    let say_sub = "Сообщения в чаты проектов; без этого — только чтение";
    g.row(c, Row::new("set-phone-say", SAY, say_sub, Trail::Switch(v.say, PhoneAction::Say.into())).icon(Icon::Edit, c.input.theme.accent.mint), m);
    let decide_sub = "Вопросы и разрешения агентов, с Face ID";
    g.row(c, Row::new("set-phone-decide", DECIDE, decide_sub, Trail::Switch(v.decide, PhoneAction::Decide.into())).icon(Icon::Shield, violet), m);
    let size = Size::M;
    let bw = c.button_width(size, CONNECT, m);
    let why = blocked(v);
    let sub = why.unwrap_or("Одноразовый код на 5 минут для приложения «Navision Connect»");
    let placed = g.row(c, Row::new("set-phone-go", "Код привязки", sub, Trail::Space(bw, size.height())), m);
    let action: Action = PhoneAction::Connect.into();
    let hovered = why.is_none() && c.hovered(placed.control, &action);
    let b = nova_paint::Button::new(CONNECT, size).tint(Tint::Accent(c.accent()[1])).hovered(hovered).disabled(why.is_some());
    let rect = c.button("set-phone-go-btn", placed.control.x + placed.control.w - bw, placed.control.y, b, m);
    if why.is_none() {
        c.hits.push(Hit { rect, action });
    }
    let mut y = g.end(c);
    match &v.code {
        Code::Shown { size, modules, left, of } => y = code(c, x, y + row::GROUP_GAP, w, (*size, modules), (*left, *of), m),
        Code::Failed(why) => {
            y += row::GROUP_GAP;
            let mut g = Group::new(c, "set-phone-failed", x, y, w);
            g.row(c, Row::new("set-phone-failed", "Код не получен", why, Trail::None).icon(Icon::Smartphone, c.input.theme.accent.rose), m);
            y = g.end(c);
        }
        Code::None | Code::Asking => {}
    }
    y
}

/// The QR on a white card (dark on light in any theme, as scanners want), the words and the time left beside it, in
/// a group ringed in the accent: it waits for the phone. Returns the bottom.
fn code(c: &mut Ctx, x: f32, y: f32, w: f32, (size, modules): (u32, &[bool]), (left, of): (u32, u32), m: &mut dyn Measure) -> f32 {
    let pal = c.input.theme.palette(c.input.mode);
    let ring = [(0.0, 0.0, 3.0, pal.ring_gap), (0.0, 0.0, 5.0, c.accent()[0])];
    let mut g = Group::new(c, "set-phone-code", x, y, w).ringed(&ring);
    let r = g.custom(c, QR + 2.0 * QR_PAD, 0.0);
    let card = RectF::new(r.x + QR_PAD, r.y + QR_PAD, QR, QR);
    qr(c, card, size, modules);
    let (tx, tw) = (card.x + QR + 24.0, (r.x + r.w - QR_PAD) - (card.x + QR + 24.0));
    let title = c.ts(17.0, 700, c.text_color());
    let mut ty = card.y + 4.0;
    c.text((tx, ty), m.ellipsize("Код для «Navision Connect»", tw, &title), title);
    ty += 28.0;
    let st = c.ts(row::SUB.0 + 0.5, 400, c.text2());
    for line in nova_paint::wrap::lines(SCAN, tw, 4, &st, m).lines {
        c.text((tx, ty), line, st);
        ty += 18.0;
    }
    ty += 12.0;
    const RING: f32 = 18.0;
    let sweep = (360 * left).checked_div(of).unwrap_or(0) as u16;
    let ring = RectF::new(tx, ty, RING, RING);
    c.icon(ring, Icon::Ring, c.text2());
    c.icon(ring, Icon::Sweep(sweep), c.accent()[1]);
    let tone = if left <= 60 { c.input.theme.accent.warning } else { c.text_color() };
    c.text((tx + RING + 8.0, ty), format!("Действует ещё {}", clock(left)), c.ts(13.0, 600, tone));
    let size_b = Size::M;
    let by = card.y + QR - size_b.height();
    let close = [(Tint::Clear, "Убрать код", Action::from(PhoneAction::CloseCode))];
    c.button_row("set-phone-code-btn", tx + c.button_width(size_b, "Убрать код", m), by, size_b, &close, m);
    g.end(c)
}

/// The modules: a white card with the quiet zone, each row's dark runs as one plate (an id by its row and start).
fn qr(c: &mut Ctx, card: RectF, size: u32, modules: &[bool]) {
    c.plate("set-phone-qr", card, PlateStyle::fill(10.0, Color::WHITE, Color::WHITE));
    if size == 0 || modules.len() != (size * size) as usize {
        return;
    }
    let cell = (card.w / (size + 2 * QUIET) as f32).floor().max(1.0);
    let side = cell * size as f32;
    let (ox, oy) = (card.x + ((card.w - side) / 2.0).round(), card.y + ((card.h - side) / 2.0).round());
    let ink = Color::hex(0x111114);
    for row in 0..size {
        let mut col = 0;
        while col < size {
            if !modules[(row * size + col) as usize] { col += 1; continue; }
            let start = col;
            while col < size && modules[(row * size + col) as usize] { col += 1; }
            let rect = RectF::new(ox + start as f32 * cell, oy + row as f32 * cell, (col - start) as f32 * cell, cell);
            c.plate(format!("set-phone-qr-{row}-{start}"), rect, PlateStyle::fill(0.0, ink, ink));
        }
    }
}

/// The phones paired, each with «Отозвать», and the question when asked; returns the bottom.
fn phones(c: &mut Ctx, v: &PhoneModel, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let y = c.group_title(x, y, PHONES);
    let mut g = Group::new(c, "set-phone-list", x, y, w);
    if v.phones.is_empty() {
        g.row(c, Row::new("set-phone-none", "Привязанных телефонов нет", "Привяжите телефон кнопкой «Подключить телефон»", Trail::None), m);
    }
    let size = Size::S;
    for (i, p) in v.phones.iter().enumerate() {
        let id = format!("set-phone-{i}");
        let asked = v.confirm == Some(i);
        let title = if asked { format!("Отозвать телефон {}?", p.short()) } else { format!("Телефон {}", p.short()) };
        let sub = if asked { "Он сразу потеряет доступ; вернуть — только новой привязкой".to_string() }
            else { format!("{} · {}", if p.projects.is_empty() { "без проектов".into() } else { p.projects.join(", ") }, rights(p)) };
        let buttons: Vec<(Tint, &str, Action)> = if asked {
            vec![(Tint::Accent(c.input.theme.accent.danger), "Отозвать", PhoneAction::RevokeYes.into()), (Tint::Clear, "Отмена", PhoneAction::RevokeNo.into())]
        } else {
            vec![(Tint::Clear, "Отозвать", PhoneAction::Revoke(i).into())]
        };
        let room = buttons.iter().map(|(_, l, _)| c.button_width(size, l, m)).sum::<f32>() + nova_paint::button::ROW_GAP * (buttons.len() - 1) as f32;
        let tone = if asked { c.input.theme.accent.rose } else { c.input.theme.accent.sky };
        let placed = g.row(c, Row::new(&id, &title, &sub, Trail::Space(room, size.height())).icon(Icon::Smartphone, tone), m);
        c.row_buttons(&format!("{id}-btn"), &title, placed.control.x + placed.control.w, placed.control.y, size, &buttons, m);
    }
    g.end(c)
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    pub(super) fn sample() -> PhoneModel {
        PhoneModel {
            access: Access::On(vec!["192.0.2.36:47811".into()]),
            service: Service::Ready,
            projects: Some(vec![Pick { id: "p1".into(), name: "NovaOS".into(), chosen: true }, Pick { id: "p2".into(), name: "Пульт".into(), chosen: false }]),
            say: true,
            code: Code::Shown { size: 3, modules: vec![true, false, true, false, true, false, true, true, false], left: 299, of: 300 },
            phones: vec![Phone { device: "a1b2c3d4".repeat(8), projects: vec!["NovaOS".into()], say: true, decide: false }],
            ..Default::default()
        }
    }

    fn scene_of(v: PhoneModel) -> Scene {
        scene_on(&theme(), (1920.0, 2400.0), v.into())
    }

    fn has_text(s: &Scene, text: &str) -> bool {
        texts(s).contains(&text)
    }

    fn hit_of(s: &Scene, action: &Action) -> Option<RectF> {
        s.hits.iter().find(|h| h.action == *action).map(|h| h.rect)
    }

    #[test]
    fn the_page_shows_access_the_code_and_the_phones() {
        let s = scene_of(sample());
        assert!(has_text(&s, ACCESS) && has_text(&s, "Действует ещё 4:59") && has_text(&s, "Телефон a1b2 c3d4"), "{:?}", texts(&s));
        assert!(plate(&s, "set-phone-qr").is_some(), "the QR's card");
        assert!(plate(&s, "set-phone-qr-0-0").is_some() && plate(&s, "set-phone-qr-2-0").is_some(), "dark runs of the code");
        assert!(hit_of(&s, &PhoneAction::Connect.into()).is_some(), "a project chosen: the button presses");
        assert!(hit_of(&s, &PhoneAction::Revoke(0).into()).is_some());
    }

    #[test]
    fn without_the_service_the_page_says_so_and_offers_nothing_it_cannot_do() {
        let s = scene_of(PhoneModel { service: Service::Missing, code: Code::None, ..sample() });
        assert!(has_text(&s, "Служба телефона не установлена"));
        assert!(hit_of(&s, &PhoneAction::Connect.into()).is_none(), "no code without the service");
        assert!(hit_of(&s, &PhoneAction::Revoke(0).into()).is_none(), "no list without the service");
        assert!(!has_text(&s, PHONES));
        assert!(hit_of(&s, &PhoneAction::Install.into()).is_some(), "«Установить» is offered right there");
        assert!(hit_of(&s, &PhoneAction::Access(false).into()).is_some(), "the switch stays as it is: on");
    }

    #[test]
    fn while_the_service_installs_the_switch_and_the_button_wait() {
        let s = scene_of(PhoneModel { service: Service::Installing, access: Access::Off, code: Code::None, ..sample() });
        assert!(has_text(&s, "Устанавливаю службу телефона"), "{:?}", texts(&s));
        assert!(hit_of(&s, &PhoneAction::Install.into()).is_none(), "one install at a time");
        assert!(hit_of(&s, &PhoneAction::Access(true).into()).is_none(), "the switch waits for the install");
        assert!(hit_of(&s, &PhoneAction::Connect.into()).is_none());
        let ready = scene_of(sample());
        assert!(hit_of(&ready, &PhoneAction::Install.into()).is_none(), "an installed service is never offered again");
    }

    #[test]
    fn revoking_asks_first() {
        let s = scene_of(PhoneModel { confirm: Some(0), ..sample() });
        assert!(has_text(&s, "Отозвать телефон a1b2 c3d4?"));
        assert!(hit_of(&s, &PhoneAction::RevokeYes.into()).is_some() && hit_of(&s, &PhoneAction::RevokeNo.into()).is_some());
    }

    #[test]
    fn the_button_says_why_it_waits() {
        let off = PhoneModel { access: Access::Off, ..sample() };
        assert_eq!(blocked(&off), Some("Сначала включите доступ с телефона"));
        let none = PhoneModel { projects: Some(Vec::new()), ..sample() };
        assert_eq!(blocked(&none), Some("Выберите хотя бы один проект"));
        assert_eq!(blocked(&sample()), None);
        assert_eq!((clock(300), clock(59)), ("5:00".to_string(), "0:59".to_string()));
        assert_eq!(rights(&Phone { say: false, decide: false, ..Default::default() }), "только читать");
    }
}
