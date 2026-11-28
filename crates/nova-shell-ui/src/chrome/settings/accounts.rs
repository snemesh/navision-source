// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Аккаунты, as the v2 mockup has it (`docs/design/settings-macos/v2`,
//! `#acc`): «Подключения» — Claude, Codex, Claude Desktop, Telegram, each
//! with how far it is and the button that does it, and the note that a
//! sign-in here is System Brain's too; then Диктовка and Wi‑Fi, rows that
//! open their sections; then «Свои серверы моделей». On the first login a
//! welcome stands over the rows: how many steps are done, and «Позже» and
//! «Готово» under them (each step's form in its own place: the terminal,
//! the Помощник window, Диктовка, Wi‑Fi).

use super::*;
use nova_paint::wrap;
use nova_settings::accounts::{Cli, Desktop, Network, Telegram};
use nova_settings::{AccountsAction, AccountsModel, Tone};

/// Аккаунты in the registry.
pub struct Page;

/// What the search finds on the page.
const ITEMS: &[&str] = &[CLAUDE, "Claude Desktop", "Свой сервер моделей", "Диктовка", "Wi‑Fi", "Telegram", CODEX];
const CLAUDE: &str = "Claude — аккаунт Anthropic";
const CODEX: &str = "Codex — аккаунт ChatGPT";
/// Under «Подключения»: one sign-in, System Brain's too.
pub(super) const SHARED: &str = "Вход делается один раз здесь. System Brain подхватывает эти подключения сам: в его настройках аккаунт сразу \
    виден как готовый, второй раз входить не нужно. Вход делает сама программа: пароль вы вводите в ней, а не в Navision.";
/// The welcome's text under its title.
const WELCOME: &str = "Navision установлена. Осталось войти в свои аккаунты и ввести ключи — каждый шаг можно пропустить и сделать позже в Настройках.";
const KEYRING: &str = "Ключи лежат в системной связке ключей и видны только вам. При первом входе этот раздел открывается сам, \
    с приветствием и кнопками «Позже» и «Готово».";

/// Geometry of the welcome.
mod hero {
    pub const PAD: f32 = 20.0;
    pub const TITLE: (f32, f32) = (20.0, 28.0);
    pub const TEXT: (f32, f32) = (13.5, 19.0);
    pub const TEXT_LINES: usize = 2;
    pub const GAP: f32 = 6.0;
    /// The progress bar under the text and the count beside it.
    pub const BAR_GAP: f32 = 14.0;
    pub const BAR: f32 = 6.0;
    pub const COUNT_GAP: f32 = 12.0;
}

/// Room for a row's status («Нужен вход») before its button.
pub(super) const STATUS_W: f32 = 124.0;
/// Between the status and the button.
pub(super) const STATUS_GAP: f32 = 10.0;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Аккаунты"
    }
    fn words(&self) -> &'static str {
        "аккаунт аккаунты вход войти ключ ключи первый запуск claude anthropic codex chatgpt openai account accounts login sign keys welcome telegram телеграм телеграмм qr"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Аккаунты", "Claude, Codex, Telegram, ключи и свои серверы")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::User, a.mint)
    }
    fn items(&self) -> &'static [&'static str] {
        ITEMS
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        AccountsModel { desktop: Desktop::Installed, network: Network::Connected("Дом".into()), ..Default::default() }.into()
    }
}

impl From<AccountsModel> for SettingsView<'_> {
    fn from(v: AccountsModel) -> Self {
        SettingsView::new(section::ACCOUNTS, v)
    }
}

impl PageAction for AccountsAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            AccountsAction::SignIn => drawn(Role::Button, "Войти"),
            AccountsAction::InstallClaude => drawn(Role::Button, "Установить"),
            AccountsAction::SignInCodex => drawn(Role::Button, "Войти в Codex"),
            AccountsAction::InstallCodex => drawn(Role::Button, "Установить Codex"),
            AccountsAction::OpenDesktop => drawn(Role::Button, "Открыть Claude Desktop"),
            AccountsAction::Servers => drawn(Role::Button, "Серверы моделей"),
            AccountsAction::AddServer => drawn(Role::Button, "Добавить сервер"),
            AccountsAction::Telegram => drawn(Role::Button, "Настроить Telegram"),
            AccountsAction::Done => drawn(Role::Button, "Готово"),
        }
    }
    fn pressable(&self) -> bool {
        true
    }
}

/// Where a row stands on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// «Подключения»: what the agents run on and reach.
    Connections,
    /// Диктовка and Wi‑Fi: each opens its own section.
    Keys,
    /// «Свои серверы моделей».
    Servers,
}

/// A row as the person reads it.
#[derive(Debug, Clone, PartialEq)]
struct Line {
    id: String,
    title: String,
    sub: String,
    status: &'static str,
    tone: Tone,
    group: Part,
    /// A button at its right; in [`Part::Keys`] the row itself opens.
    button: Option<(&'static str, Action)>,
}

impl Line {
    fn new(id: &str, title: &str, sub: impl Into<String>, (status, tone): (&'static str, Tone), button: Option<(&'static str, Action)>) -> Self {
        Line { id: id.into(), title: title.into(), sub: sub.into(), status, tone, group: Part::Connections, button }
    }

    fn in_group(self, group: Part) -> Self {
        Line { group, ..self }
    }
}

const CHECKING: (&str, Tone) = ("Проверяю…", Tone::Muted);
const READY: (&str, Tone) = ("Готово", Tone::Good);
const SIGNED_IN: (&str, Tone) = ("Вход выполнен", Tone::Good);
const SIGN_IN: (&str, Tone) = ("Нужен вход", Tone::Warn);
const UNSET: (&str, Tone) = ("Не задан", Tone::Muted);

/// An agent CLI's row: Claude Code or Codex, the user's own login of it.
fn cli(id: &str, title: &str, cli: &Cli, what: &str, sign_in: Action, install: Action) -> Line {
    match cli {
        Cli::Checking => Line::new(id, title, what, CHECKING, None),
        Cli::Missing => Line::new(id, title, format!("{what}: ставится в терминале"), ("Не установлен", Tone::Warn), Some(("Установить", install))),
        Cli::SignedOut => Line::new(id, title, format!("Вход в браузере: {what}"), SIGN_IN, Some(("Войти", sign_in))),
        Cli::Silent => Line::new(id, title, "Программа не ответила: войдите снова", ("Не отвечает", Tone::Warn), Some(("Войти", sign_in))),
        Cli::SignedIn(account) if account.is_empty() => Line::new(id, title, "Помощник и агенты работают на этом входе", SIGNED_IN, None),
        Cli::SignedIn(account) => Line::new(id, title, account.clone(), SIGNED_IN, None),
    }
}

/// The rows of `v`, in the order of the page.
fn lines(v: &AccountsModel) -> Vec<Line> {
    let act = |a: AccountsAction| Action::from(a);
    let open = |s: usize| Action::Settings(SettingsAction::Section(s));
    let claude = cli("claude", CLAUDE, &v.claude, "подписка Pro, Max или ключ API", act(AccountsAction::SignIn), act(AccountsAction::InstallClaude));
    let codex = cli("codex", CODEX, &v.codex, "подписка ChatGPT или ключ API", act(AccountsAction::SignInCodex), act(AccountsAction::InstallCodex));
    let desktop = match v.desktop {
        Desktop::Checking => Line::new("desktop", ITEMS[1], "Окно Claude на столе", CHECKING, None),
        Desktop::Missing => Line::new("desktop", ITEMS[1], "Не установлен: его ставит sudo novaos-setup", ("Нет", Tone::Muted), None),
        Desktop::Installed => Line::new("desktop", ITEMS[1], "Окно Claude на столе: откройте и войдите тем же аккаунтом", SIGN_IN,
            Some(("Открыть", act(AccountsAction::OpenDesktop)))),
        Desktop::Opened => Line::new("desktop", ITEMS[1], "Окно Claude на столе", READY, Some(("Открыть", act(AccountsAction::OpenDesktop)))),
    };
    // Telegram connects in the Помощник (the app key once, the QR code from the phone); tg says whether it is.
    let setup = Some(("Настроить", act(AccountsAction::Telegram)));
    let telegram = match &v.telegram {
        Telegram::Checking => Line::new("telegram", ITEMS[5], "Ваш аккаунт для агентов: вход по QR-коду с телефона", CHECKING, setup),
        Telegram::Missing => Line::new("telegram", ITEMS[5], "Программа tg не установлена: её ставит demo-knowledge", ("Нет", Tone::Muted), None),
        Telegram::SignedOut => Line::new("telegram", ITEMS[5], "Ваш аккаунт для агентов: вход по QR-коду с телефона", ("Не подключён", Tone::Muted), setup),
        Telegram::SignedIn(who) if who.is_empty() => Line::new("telegram", ITEMS[5], "Агенты читают и пишут от вашего имени", ("Подключён", Tone::Good), setup),
        Telegram::SignedIn(who) => Line::new("telegram", ITEMS[5], format!("{who} · агенты читают и пишут от вашего имени"), ("Подключён", Tone::Good), setup),
        Telegram::Silent(why) => Line::new("telegram", ITEMS[5], why.clone(), ("Не отвечает", Tone::Warn), setup),
    };
    let voice = if v.voice {
        Line::new("voice", ITEMS[3], "Ключ Soniox или OpenAI для распознавания речи · ключ сохранён", READY, Some(("", open(section::VOICE))))
    } else {
        Line::new("voice", ITEMS[3], "Ключ Soniox или OpenAI для распознавания речи", UNSET, Some(("", open(section::VOICE))))
    };
    let pick = Some(("", open(section::WIFI)));
    let network = match &v.network {
        Network::Missing => None,
        Network::Unknown => Some(Line::new("net", ITEMS[4], "Другие сети и Bluetooth — в пункте управления", CHECKING, pick)),
        Network::Off => Some(Line::new("net", ITEMS[4], "Wi‑Fi выключен", ("Выключен", Tone::Warn), pick)),
        Network::Disconnected => Some(Line::new("net", ITEMS[4], "Не подключено ни к одной сети", ("Нет сети", Tone::Warn), pick)),
        Network::Connected(name) => Some(Line::new("net", ITEMS[4], name.clone(), ("Подключено", Tone::Good), pick)),
    };
    let servers = v.servers.iter().enumerate().map(|(i, s)| {
        let status = match s.ok {
            Some(true) => ("Работает", Tone::Good),
            Some(false) => ("Не отвечает", Tone::Bad),
            None => CHECKING,
        };
        Line::new(&format!("server-{i}"), &s.name, s.sub.clone(), status, Some(("", act(AccountsAction::Servers)))).in_group(Part::Servers)
    });
    let add = if v.servers.is_empty() {
        Line::new("servers", ITEMS[2], "Необязательно: Ollama или своя LLM по адресу и ключу", UNSET, Some(("Добавить сервер", act(AccountsAction::AddServer))))
    } else {
        Line::new("servers", "Ещё один сервер", "Ollama или своя LLM по адресу и ключу", ("", Tone::Muted), Some(("Добавить сервер", act(AccountsAction::AddServer))))
    };
    let keys = std::iter::once(voice).chain(network).map(|l| l.in_group(Part::Keys));
    [claude, codex, desktop, telegram].into_iter().chain(keys).chain(servers).chain(std::iter::once(add.in_group(Part::Servers))).collect()
}

/// A row's icon and its colours.
fn icon_of(c: &Ctx, id: &str) -> (Icon, [Color; 2]) {
    let a = &c.input.theme.accent;
    match id {
        "claude" => (Icon::Agent, a.peach),
        "codex" => (Icon::Code, a.mint),
        "desktop" => (Icon::Monitor, a.rose),
        "voice" => (Icon::Mic, a.sky),
        "telegram" => (Icon::Spark, a.sky),
        "net" => (Icon::Wifi, c.accent()),
        _ => (Icon::Server, c.violet()),
    }
}

impl Body for AccountsModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let (x, w) = (area.x, area.w);
        let mut y = area.y;
        if self.welcome {
            y = welcome(c, self, x, y, w, m) + row::GROUP_GAP;
        }
        let lines = lines(self);
        let groups = [
            (Part::Connections, Some("Подключения"), "set-acc", Some(SHARED)),
            (Part::Keys, None, "set-acc-keys", None),
            (Part::Servers, Some("Свои серверы моделей"), "set-acc-servers", Some(KEYRING)),
        ];
        for (n, (group, title, id, note)) in groups.into_iter().enumerate() {
            if n > 0 {
                y += row::GROUP_GAP;
            }
            if let Some(title) = title {
                y = c.group_title(x, y, title);
            }
            let mut g = Group::new(c, id, x, y, w);
            for line in lines.iter().filter(|l| l.group == group) {
                draw_line(c, &mut g, line, m);
            }
            y = g.end(c);
            if let Some(note) = note {
                y = notes(c, x, y, w, &[note], m);
            }
        }
    }
}

/// One row of a group: its status, then its button, at its right; a row
/// of [`Part::Keys`] or a server opens as a whole, with «›». The text gives
/// way («…») so the controls stay beside it; a narrow window drops the
/// status before the text gets too short to read.
fn draw_line(c: &mut Ctx, g: &mut Group, line: &Line, m: &mut dyn Measure) {
    const DOT: f32 = 7.0;
    let id = format!("set-acc-{}", line.id);
    let (icon, colors) = icon_of(c, &line.id);
    let opens = line.button.as_ref().filter(|(label, _)| label.is_empty()).map(|(_, a)| a.clone());
    let tail = match (&opens, &line.button) {
        (Some(_), _) => LINK,
        (None, Some((label, _))) => c.button_width(Size::M, label, m),
        (None, None) => 0.0,
    };
    let st = c.ts(12.0, 500, c.text2());
    let sw = if line.status.is_empty() { 0.0 } else { DOT + 6.0 + m.text_width(line.status, &st) };
    let gap = if sw > 0.0 && tail > 0.0 { STATUS_GAP } else { 0.0 };
    let inner = g.width() - 2.0 * row::PAD - row::IC - row::IC_GAP;
    let status = sw > 0.0 && inner - (sw + gap + tail) - row::TRAIL_GAP >= MIN_TEXT;
    let room = if status { sw + gap + tail } else { tail };
    let max = inner - room - row::TRAIL_GAP;
    let (ts, ss) = (c.ts(row::TITLE.0, 500, c.text_color()), c.ts(row::SUB.0, 400, c.text2()));
    let (title, sub) = (m.ellipsize(&line.title, max, &ts), m.ellipsize(&line.sub, max, &ss));
    let h = if opens.is_some() { LINK } else { Size::M.height() };
    let trail = if room > 0.0 { Trail::Space(room, h) } else { Trail::None };
    let placed = g.row(c, Row::new(&id, &title, &sub, trail).icon(icon, colors), m);
    let (rect, at) = (placed.rect, placed.control);
    if status {
        super::speech::status(c, &format!("{id}-status"), at.x, at.y + at.h / 2.0, sw, line.status, line.tone, m);
    }
    if let Some(action) = opens {
        if c.hovered(rect, &action) {
            let shade = c.pal().line;
            c.plate(format!("{id}-hover"), RectF::new(rect.x + 3.0, rect.y + 3.0, rect.w - 6.0, rect.h - 6.0), PlateStyle::fill(row::GROUP_R - 3.0, shade, shade));
        }
        c.icon(RectF::new(at.x + at.w - LINK, at.y, LINK, LINK), Icon::ChevronRight, c.text2());
        c.hits.push(Hit { rect, action });
        return;
    }
    if let Some((label, action)) = &line.button {
        let bx = at.x + at.w - tail;
        let tint = if line.tone == Tone::Warn { Tint::Accent(c.accent()[1]) } else { Tint::Clear };
        let b = nova_paint::Button::new(label, Size::M).tint(tint).hovered(c.hovered(RectF::new(bx, at.y, tail, at.h), action));
        let rect = c.button(format!("{id}-btn"), bx, at.y, b, m);
        c.hits.push(Hit { rect, action: action.clone() });
    }
}

/// The «›» of a row that opens a section.
const LINK: f32 = 14.0;
/// The least a row's text keeps beside its status and button: below it the status goes.
const MIN_TEXT: f32 = 220.0;

/// Footnotes wrapped to the page's width: read whole, never cut with «…».
fn notes(c: &mut Ctx, x: f32, y: f32, w: f32, lines: &[&str], m: &mut dyn Measure) -> f32 {
    let st = c.ts(12.0, 400, c.text2());
    let wrapped: Vec<String> = lines.iter().flat_map(|l| nova_paint::wrap::lines(l, w - 4.0, 4, &st, m).lines).collect();
    let wrapped: Vec<&str> = wrapped.iter().map(String::as_str).collect();
    c.footnotes(x, y, w, f32::MAX, &wrapped, m)
}

/// The welcome at `y`: its title, what is left to do, and how many steps
/// are done; returns its bottom.
fn welcome(c: &mut Ctx, v: &AccountsModel, x: f32, y: f32, w: f32, m: &mut dyn Measure) -> f32 {
    let text_st = c.ts(hero::TEXT.0, 400, c.text2());
    let inner = w - 2.0 * hero::PAD;
    let text = wrap::lines(WELCOME, inner, hero::TEXT_LINES, &text_st, m).lines;
    let h = hero::PAD + hero::TITLE.1 + hero::GAP + text.len() as f32 * hero::TEXT.1 + hero::BAR_GAP + hero::TEXT.1 + hero::PAD;
    let mut g = Group::new(c, "set-acc-welcome", x, y, w);
    let r = g.custom(c, h, 0.0);
    let (left, mut ty) = (r.x + hero::PAD, r.y + hero::PAD);
    let title = c.ts(hero::TITLE.0, 700, c.text_color());
    c.text((left, ty + (hero::TITLE.1 - hero::TITLE.0 * 1.3) / 2.0), m.ellipsize("Добро пожаловать в Navision", inner, &title), title);
    ty += hero::TITLE.1 + hero::GAP;
    for line in text {
        c.text((left, ty + (hero::TEXT.1 - hero::TEXT.0 * 1.3) / 2.0), line, text_st);
        ty += hero::TEXT.1;
    }
    let (done, of) = v.progress();
    let count_st = c.ts(12.0, 500, c.text2());
    let count = format!("{done} из {of} готово");
    let cw = m.text_width(&count, &count_st);
    let cy = ty + hero::BAR_GAP + hero::TEXT.1 / 2.0;
    // «Позже» closes the window: it comes again at the next login until
    // «Готово». In the welcome itself, so they show however long the page is.
    let buttons = [(Tint::Clear, "Позже", Action::Settings(SettingsAction::Close)), (Tint::Accent(c.accent()[1]), "Готово", AccountsAction::Done.into())];
    let placed = c.button_row("set-acc-end", left + inner, cy - Size::M.height() / 2.0, Size::M, &buttons, m);
    let right = placed.first().map_or(left + inner, |r| r.x - hero::COUNT_GAP);
    let track = RectF::new(left, cy - hero::BAR / 2.0, (right - left - cw - hero::COUNT_GAP).max(0.0), hero::BAR);
    let p = c.pal().track;
    c.plate("set-acc-progress", track, PlateStyle::fill(hero::BAR / 2.0, p, p));
    if done > 0 && of > 0 {
        let [a, b] = c.accent();
        let fill = RectF::new(track.x, track.y, (track.w * done as f32 / of as f32).round(), track.h);
        c.plate("set-acc-progress-bar", fill, PlateStyle::fill(hero::BAR / 2.0, a, b));
    }
    c.text((right - cw, cy - 12.0 * 1.3 / 2.0), count, count_st);
    g.end(c)
}

#[cfg(test)]
mod tests {
    use super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;
    use nova_settings::ServerRow;

    fn fresh() -> AccountsModel {
        AccountsModel { welcome: true, claude: Cli::SignedOut, codex: Cli::SignedOut, desktop: Desktop::Installed, network: Network::Connected("Дом".into()),
            telegram: Telegram::SignedOut, ..Default::default() }
    }

    fn button(l: &Line) -> Option<Action> {
        l.button.clone().map(|b| b.1)
    }

    #[test]
    fn each_row_says_how_far_it_is_and_offers_the_next_step() {
        let rows = lines(&fresh());
        let ids: Vec<&str> = rows.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["claude", "codex", "desktop", "telegram", "voice", "net", "servers"]);
        assert_eq!((rows[0].status, button(&rows[0])), ("Нужен вход", Some(AccountsAction::SignIn.into())));
        assert_eq!((rows[1].status, button(&rows[1])), ("Нужен вход", Some(AccountsAction::SignInCodex.into())), "Codex signs in here too");
        assert_eq!(button(&rows[2]), Some(AccountsAction::OpenDesktop.into()));
        assert_eq!(button(&rows[3]), Some(AccountsAction::Telegram.into()), "Telegram's steps in Помощник");
        assert_eq!(button(&rows[4]), Some(Action::Settings(SettingsAction::Section(section::VOICE))), "the key in its own section");
        assert_eq!((rows[5].status, rows[5].sub.as_str()), ("Подключено", "Дом"));
        assert_eq!(button(&rows[6]), Some(AccountsAction::AddServer.into()), "no servers yet");
        assert_eq!(rows.iter().map(|l| l.group).collect::<Vec<_>>(),
            [Part::Connections, Part::Connections, Part::Connections, Part::Connections, Part::Keys, Part::Keys, Part::Servers]);

        let signed = AccountsModel { claude: Cli::SignedIn("max · me@example.com".into()), codex: Cli::SignedIn("ChatGPT".into()),
            telegram: Telegram::SignedIn("владелец".into()), network: Network::Missing, ..fresh() };
        let rows = lines(&signed);
        assert_eq!((rows[0].status, rows[0].sub.as_str(), rows[0].button.is_none()), ("Вход выполнен", "max · me@example.com", true));
        assert_eq!((rows[1].status, rows[1].button.is_none()), ("Вход выполнен", true), "signed in once: no second sign-in");
        assert_eq!(rows[3].status, "Подключён");
        assert!(rows[3].sub.starts_with("владелец"));
        assert!(rows.iter().all(|l| l.id != "net"), "no Wi‑Fi: no row");
        let missing = lines(&AccountsModel { claude: Cli::Missing, codex: Cli::Missing, telegram: Telegram::Missing, ..fresh() });
        assert_eq!(button(&missing[0]), Some(AccountsAction::InstallClaude.into()));
        assert_eq!(button(&missing[1]), Some(AccountsAction::InstallCodex.into()));
        assert!(missing[3].button.is_none(), "no tg: nothing to set up");
    }

    #[test]
    fn each_server_is_a_row_and_one_more_can_be_added() {
        let row = |name: &str, ok| ServerRow { name: name.into(), ok, sub: "192.0.2.29:8080 · m".into(), ..Default::default() };
        let rows = lines(&AccountsModel { servers: vec![row("DemoAI", Some(true)), row("Ollama", Some(false)), row("Third", None)], ..fresh() });
        let servers: Vec<&Line> = rows.iter().filter(|l| l.group == Part::Servers).collect();
        assert_eq!(servers.iter().map(|l| (l.title.as_str(), l.status)).collect::<Vec<_>>(),
            [("DemoAI", "Работает"), ("Ollama", "Не отвечает"), ("Third", "Проверяю…"), ("Ещё один сервер", "")]);
        assert_eq!(button(servers[0]), Some(AccountsAction::Servers.into()), "a server opens the Помощник's «Агенты»");
        assert_eq!(button(servers[3]), Some(AccountsAction::AddServer.into()));
    }

    #[test]
    fn the_first_login_has_the_welcome_and_its_way_out() {
        let t = theme();
        let s = scene(&t, fresh().into());
        let words = texts(&s);
        assert!(words.contains(&"Добро пожаловать в Navision") && words.contains(&"1 из 4 готово"), "{words:?}");
        let actions: Vec<Action> = s.hits.iter().map(|h| h.action.clone()).collect();
        for a in [Action::from(AccountsAction::Done), Action::Settings(SettingsAction::Close), AccountsAction::SignIn.into(), AccountsAction::OpenDesktop.into(),
            AccountsAction::SignInCodex.into()] {
            assert!(actions.contains(&a), "{a:?}");
        }
        let bar = plate(&s, "set-acc-progress-bar").unwrap();
        let track = plate(&s, "set-acc-progress").unwrap();
        assert_eq!(bar.w, (track.w / 4.0).round(), "a quarter done");
    }

    #[test]
    fn after_it_the_page_is_the_three_groups_alone() {
        let t = theme();
        let s = scene(&t, AccountsModel { welcome: false, ..fresh() }.into());
        let words = texts(&s);
        assert!(!words.contains(&"Добро пожаловать в Navision"));
        assert!(!s.hits.iter().any(|h| h.action == Action::from(AccountsAction::Done)));
        for w in ["Подключения", "Свои серверы моделей", CLAUDE, CODEX] {
            assert!(words.contains(&w), "{w}: {words:?}");
        }
        let (a, b, c) = (plate(&s, "set-acc").unwrap(), plate(&s, "set-acc-keys").unwrap(), plate(&s, "set-acc-servers").unwrap());
        assert_eq!(a.h, 4.0 * row::H_SUB, "four connections");
        assert!(a.y + a.h < b.y && b.y + b.h < c.y, "in the mockup's order");
        // Диктовка opens as a whole row.
        let voice = s.hits.iter().find(|h| h.action == Action::Settings(SettingsAction::Section(section::VOICE))).unwrap().rect;
        assert_eq!((voice.x, voice.w), (b.x, b.w));
    }

    #[test]
    fn the_welcome_holds_its_buttons_above_the_rows() {
        let t = theme();
        let s = scene(&t, fresh().into());
        let (hero, rows) = (plate(&s, "set-acc-welcome").unwrap(), plate(&s, "set-acc").unwrap());
        assert!(plate(&s, "set-acc-claude-status-dot").is_some() && plate(&s, "set-acc-codex-status-dot").is_some(), "each with its status");
        let done = s.hits.iter().find(|h| h.action == Action::from(AccountsAction::Done)).unwrap().rect;
        assert!(done.y > hero.y && done.y + done.h < hero.y + hero.h && done.y < rows.y, "in the welcome, above the rows: seen without scrolling");
    }

    #[test]
    fn a_long_line_gives_way_and_the_button_stays_beside_it() {
        let t = theme();
        let long = Telegram::Silent("нет сессионной шины D-Bus, а через неё — связки ключей: tg запущен вне сеанса рабочего стола".into());
        let s = scene_on(&t, (1280.0, 720.0), SettingsView::from(AccountsModel { telegram: long, ..fresh() }));
        let row = plate(&s, "set-acc").unwrap();
        let tg = s.hits.iter().find(|h| h.action == Action::from(AccountsAction::Telegram)).unwrap().rect;
        assert!(tg.y + tg.h <= row.y + 4.0 * row::H_SUB, "«Настроить» in its row, not pushed under it");
        assert!(texts(&s).iter().any(|x| x.ends_with('…')), "the line is cut instead");
        assert!(s.hits.iter().any(|h| h.action == Action::from(AccountsAction::SignIn)));
    }
}
