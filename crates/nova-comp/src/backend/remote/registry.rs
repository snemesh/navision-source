// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The registry of the shell's motions for a Remote Navision client: how
//! each [`Motion`], each ticker and each element drawn past the shell's
//! scene shows on the Mac. A new [`Motion`] does not build without its
//! line in [`on_client`]; a new ticker or element fails the tests without
//! its mark. Part B's tasks change the decisions that live in their
//! animations' modules (`ON_CLIENT`), not this file.

use crate::frame::clock::Motion;

/// How a motion shows on the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OnClient {
    /// The client moves it itself with the shell's shared code, when it
    /// draws what this field of `nova_remote_protocol::scene::local::Draws`
    /// (by its name) says.
    Shared { flag: &'static str },
    /// The server's frames carry it, for this reason.
    Frames(&'static str),
    /// Only the server shows it, for this reason: the owner's decision.
    Server(&'static str),
}

/// What a ticker, or an element drawn past the scene, moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    /// These motions: the client's decision for each is [`on_client`]'s.
    Moves(&'static [Motion]),
    /// Something with no [`Motion`] of its own, decided here.
    Own(OnClient),
    /// Nothing that moves on screen, for this reason.
    Still(&'static str),
}

/// Tickers or elements by name, each with its mark.
pub(crate) type Marks = &'static [(&'static str, Mark)];

/// The client's decision for `motion`. A line `Server(...)` is the
/// owner's to write. The glass buttons and the segment plates move in the
/// menus, the control centre and the command bar alike
/// (`nova-remote-client/src/local/press.rs`); `flag` names the part each
/// shows in first.
pub(crate) const fn on_client(motion: Motion) -> OnClient {
    use OnClient::{Server, Shared};
    match motion {
        Motion::Press => Shared { flag: "menus" },
        Motion::Launch => Shared { flag: "dock" },
        Motion::Toast => Shared { flag: "toast" },
        Motion::Hud => Shared { flag: "hud" },
        Motion::Notice => Shared { flag: "notice" },
        Motion::Accent => crate::chrome::appearance::ON_CLIENT,
        Motion::Wallpaper => crate::chrome::wallpaper::ON_CLIENT,
        Motion::Dock => Shared { flag: "dock" },
        Motion::Bar => crate::chrome::dock_bar::ON_CLIENT,
        Motion::Night => Server("на Mac свой Night Shift — решение владельца"),
        Motion::Control => Shared { flag: "control" },
        Motion::Minimize => crate::windows::minimize::ON_CLIENT,
        Motion::Dialog => Shared { flag: "windows" },
        // Open, close, move and the morph with snapshots (inventory #22).
        Motion::Window => Shared { flag: "windows" },
        Motion::Theme => Shared { flag: "reveal" },
        Motion::Segment => Shared { flag: "control" },
        Motion::CommandBar => Shared { flag: "command" },
        Motion::Spark => Shared { flag: "windows" },
        Motion::Desk => crate::windows::desk_slide::ON_CLIENT,
        Motion::Menu => Shared { flag: "menus" },
        Motion::TabDrop => crate::windows::tabs::drop::ON_CLIENT,
    }
}

/// The client's test that checks `motion`, step by step, against the
/// shell's own (`nova-remote-client` or `nova-remote-app`, by its name),
/// for a motion the client moves itself; `None` where there is none yet
/// (the registry's tests keep that list, which only shrinks).
pub(crate) const fn sync_test(motion: Motion) -> Option<&'static str> {
    match motion {
        Motion::Press => Some("a_glass_button_lights_under_the_macs_pointer_as_on_the_server"),
        Motion::Launch => None,
        Motion::Toast => Some("the_clients_toast_is_the_servers_as_it_slides_in_and_at_rest"),
        Motion::Hud => Some("the_clients_indicator_is_the_servers_as_it_comes_in_and_at_rest"),
        Motion::Notice => Some("the_clients_banner_is_the_servers_as_it_slides_in_and_at_rest"),
        Motion::Accent => Some("recolor_runs_on_client_clock"),
        Motion::Wallpaper => Some("dissolves_like_the_server"),
        Motion::Dock => Some("it_slides_away_on_its_own_clock_where_the_server_rests_it"),
        Motion::Bar => Some("bar_draws_in_like_the_server"),
        Motion::Night => None,
        Motion::Control => Some("it_opens_as_the_servers_does_prim_for_prim"),
        Motion::Minimize => Some("minimize_flies_like_the_server"),
        Motion::Dialog => None,
        Motion::Window => Some("morph_layers_match_server"),
        Motion::Theme => None,
        Motion::Segment => Some("a_segment_plate_slides_to_the_servers_new_choice_as_on_the_server"),
        Motion::CommandBar => Some("it_opens_and_its_rows_move_as_on_the_server"),
        Motion::Spark => None,
        Motion::Desk => Some("the_strip_matches_the_compositor_in_the_overview"),
        Motion::Menu => Some("a_menu_grows_in_and_fades_out_on_the_clients_clock_as_on_the_server"),
        Motion::TabDrop => Some("tab_reveal_like_server"),
    }
}

/// Every ticker of [`crate::tick::table::TICKERS`] by its name, with its mark.
pub(crate) static TICKER_MARKS: Marks = &[
    ("profile", Mark::Still("статистика кадров (NOVA_FRAME_STATS)")),
    ("voice", Mark::Own(crate::dictation::orb::ON_CLIENT)),
    ("wheel", Mark::Own(OnClient::Frames("щелчок колеса раздаётся приложению, прокрутка приходит кадрами окна"))),
    ("launch", Mark::Moves(&[Motion::Launch])),
    ("clock", Mark::Still("часы панели сменили минуту: одна перерисовка")),
    ("lock", Mark::Own(OnClient::Shared { flag: "lock" })),
    ("ambient", Mark::Own(OnClient::Shared { flag: "wall" })),
    ("panel output", Mark::Still("выбирает монитор, где открываются панели")),
    ("assistants", Mark::Still("ответы агентов на проверку Настроек")),
    ("servers", Mark::Still("ответы серверов моделей Настройкам")),
    ("windows", Mark::Still("окна моделей для Настроек → Контекст")),
    ("subscriptions", Mark::Still("подписки агентов и их вход — «Подпискам»")),
    ("logins", Mark::Still("файлы входа CLI — Аккаунтам и «Агентам», пока они открыты")),
    ("telegram", Mark::Still("подключён ли Telegram (tg status) — Аккаунтам")),
    ("shot", Mark::Own(crate::screen::shot::ON_CLIENT)),
    ("toast", Mark::Moves(&[Motion::Toast])),
    ("launch card", Mark::Still("карточка запуска: её секунды раз в секунду, окно программы её убирает")),
    ("hud", Mark::Moves(&[Motion::Hud])),
    ("press", Mark::Moves(&[Motion::Press])),
    ("recolor", Mark::Moves(&[Motion::Accent])),
    ("night", Mark::Moves(&[Motion::Night])),
    ("dialogs", Mark::Moves(&[Motion::Dialog])),
    ("menus", Mark::Moves(&[Motion::Menu])),
    ("window motion", Mark::Moves(&[Motion::Window])),
    ("tab drop", Mark::Moves(&[Motion::TabDrop])),
    ("reveal", Mark::Moves(&[Motion::Theme])),
    ("segments", Mark::Moves(&[Motion::Segment])),
    ("desk slide", Mark::Moves(&[Motion::Desk])),
    ("control", Mark::Moves(&[Motion::Control])),
    ("command bar", Mark::Moves(&[Motion::CommandBar])),
    ("minimize", Mark::Moves(&[Motion::Minimize])),
    ("wallpaper", Mark::Moves(&[Motion::Wallpaper])),
    ("dock and bar", Mark::Moves(&[Motion::Dock, Motion::Bar])),
    ("agents", Mark::Own(crate::agent::service::ON_CLIENT)),
    ("notices", Mark::Moves(&[Motion::Notice])),
    ("spark", Mark::Moves(&[Motion::Spark])),
    ("app looks", Mark::Still("обновляет вид программ после смены темы")),
    ("layout desktops", Mark::Still("возвращает монитору его стол после перезапуска")),
    ("agent", Mark::Own(crate::agent::hands::halo::ON_CLIENT)),
    ("record", Mark::Still("запись экрана в файл")),
    ("pending restart", Mark::Still("перезапуск, ждущий агентов")),
    ("ipc events", Mark::Still("события для подписчиков nova-ctl")),
    ("programs", Mark::Still("«Программы» узнают о смене списка")),
    ("settings watch", Mark::Still("Настройки узнают о смене своего раздела")),
    ("toplevels", Mark::Still("список окон для панелей задач")),
    ("locker", Mark::Still("следит за программой блокировки")),
    ("space", Mark::Still("раскладка окон после их смены")),
    ("popups", Mark::Still("убирает закрытые всплывающие окна")),
    ("idle", Mark::Still("простой: гашение экрана и блокировка")),
];

/// Every element of [`crate::render::PAST_THE_SCENE`] by its name, with its mark.
pub(crate) static OVERLAY_MARKS: Marks = &[
    ("dock flights", Mark::Moves(&[Motion::Minimize])),
    ("shot overlay", Mark::Own(crate::screen::shot::ON_CLIENT)),
    ("night tint", Mark::Moves(&[Motion::Night])),
    ("halo", Mark::Own(crate::agent::hands::halo::ON_CLIENT)),
    ("tab reveal", Mark::Moves(&[Motion::TabDrop])),
    ("theme reveal", Mark::Moves(&[Motion::Theme])),
];

/// The table «motion → how the client shows it», one line a motion, for
/// the documentation (a test prints it).
pub(crate) fn table() -> String {
    let line = |m: Motion| match on_client(m) {
        OnClient::Shared { flag } => format!("{m:?} — общий код на часах клиента, флаг Draws.{flag}"),
        OnClient::Frames(why) => format!("{m:?} — кадрами с сервера: {why}"),
        OnClient::Server(why) => format!("{m:?} — только на сервере: {why}"),
    };
    every_motion().into_iter().map(line).collect::<Vec<_>>().join("\n")
}

/// Every [`Motion`], each once, by a chain of full `match`: each motion
/// names the one after it, the last `None`, so a new [`Motion`] does not
/// build without its line here. [`table`] and the tests take it.
pub(crate) fn every_motion() -> Vec<Motion> {
    let mut all = Vec::new();
    let mut next = Some(Motion::Press);
    while let Some(motion) = next {
        // A motion named twice would loop the chain for ever.
        assert!(!all.contains(&motion), "every_motion names {motion:?} twice: {all:?}");
        all.push(motion);
        next = match motion {
            Motion::Press => Some(Motion::Launch),
            Motion::Launch => Some(Motion::Toast),
            Motion::Toast => Some(Motion::Hud),
            Motion::Hud => Some(Motion::Notice),
            Motion::Notice => Some(Motion::Accent),
            Motion::Accent => Some(Motion::Wallpaper),
            Motion::Wallpaper => Some(Motion::Dock),
            Motion::Dock => Some(Motion::Bar),
            Motion::Bar => Some(Motion::Night),
            Motion::Night => Some(Motion::Control),
            Motion::Control => Some(Motion::Minimize),
            Motion::Minimize => Some(Motion::Dialog),
            Motion::Dialog => Some(Motion::Window),
            Motion::Window => Some(Motion::Theme),
            Motion::Theme => Some(Motion::Segment),
            Motion::Segment => Some(Motion::CommandBar),
            Motion::CommandBar => Some(Motion::Spark),
            Motion::Spark => Some(Motion::Desk),
            Motion::Desk => Some(Motion::Menu),
            Motion::Menu => Some(Motion::TabDrop),
            Motion::TabDrop => None,
        };
    }
    all
}

// Only the tests read the registry; this keeps it built, and its full
// `match` checked, in every build.
const _: (fn() -> String, [Marks; 2], &[&str]) = (table, [TICKER_MARKS, OVERLAY_MARKS], crate::render::PAST_THE_SCENE);
const _: fn(Motion) -> Option<&'static str> = sync_test;

#[cfg(test)]
mod tests;
