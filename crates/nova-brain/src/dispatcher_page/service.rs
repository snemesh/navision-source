// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the form knows about nova-agentd: ready, still loading, down, or an older build without these settings.
use nova_settings::dispatcher::{Banner, DispatcherAction as A, Tone};

/// The service as the form saw it last.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Service {
    #[default]
    Loading,
    Ready,
    /// It answered, but does not know `dispatcher_settings`: a build older than this window.
    Old(Update),
    /// No answer: the socket is closed or the request failed on the way.
    Down(String),
}

/// What the install log says about the service's update (`~/.local/state/nova/apply.json`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Update {
    /// When the release this window runs was installed, local time.
    pub installed: Option<String>,
    /// The install holds the service back until its agents are done.
    pub waits_for_agents: bool,
    /// Agents working now (they would lose their current turn).
    pub working: Option<usize>,
}

/// Whether a service's refusal means it does not know the request at all (an older build).
pub fn unknown_request(message: &str) -> bool {
    message.contains("unknown variant") && message.contains("dispatcher_settings")
}

impl Service {
    pub fn usable(&self) -> bool { matches!(self, Service::Ready) }

    pub fn banner(&self, asking_restart: bool) -> Option<Banner> {
        match self {
            Service::Ready => None,
            Service::Loading => Some(Banner { tone: Tone::Off, title: "Загружаю настройки…".into(), ..Default::default() }),
            Service::Down(why) => Some(Banner {
                tone: Tone::Warn, title: "Служба Помощника не ответила".into(),
                lines: vec![format!("{why}."),
                    "Поля откроются для правки, когда настройки загрузятся. Несохранённый текст остаётся на этом компьютере.".into()],
                actions: vec![("Повторить".into(), A::Retry)],
            }),
            Service::Old(update) => {
                let mut lines = vec![match &update.installed {
                    Some(at) => format!("Окно уже обновлено (версия установлена {at}), а служба nova-agentd работает со старой версией, \
                        где настроек Диспетчера ещё нет."),
                    None => "Окно новее службы nova-agentd: в её версии настроек Диспетчера ещё нет.".into(),
                }];
                lines.push(if update.waits_for_agents {
                    "Новая версия службы уже установлена и включится сама, когда агенты закончат работу.".into()
                } else {
                    "Служба перейдёт на новую версию при следующем перезапуске.".into()
                });
                lines.push("Ваш текст не пропадёт: несохранённые правила хранятся на этом компьютере до сохранения.".into());
                let mut actions = vec![("Проверить снова".into(), A::Retry)];
                if asking_restart {
                    let working = match update.working {
                        Some(0) => "Сейчас ни один агент не работает.".to_string(),
                        Some(n) => format!("Ответы, которые пишут сейчас агенты ({n}), прервутся; чаты продолжатся с того же места."),
                        None => "Ответы, которые сейчас пишут агенты, прервутся; чаты продолжатся с того же места.".into(),
                    };
                    lines.push(format!("Перезапустить службу сейчас? {working}"));
                    actions = vec![("Перезапустить".into(), A::RestartService(true)), ("Не сейчас".into(), A::ClosePanel)];
                } else {
                    actions.push(("Перезапустить службу сейчас…".into(), A::RestartService(false)));
                }
                Some(Banner { tone: Tone::Bad, title: "Служба Помощника старее этого окна — сохранить пока нельзя".into(), lines, actions })
            }
        }
    }
}

/// When it was installed, on the wall clock: «15.11 21:29».
fn installed_at(t: jiff::civil::DateTime) -> String {
    t.strftime("%d.%m %H:%M").to_string()
}

/// Read what the install log says; blocking, on the worker. A missing or foreign log says nothing.
pub fn update_from(text: Option<&str>) -> Update {
    let Some(json) = text.and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok()) else { return Update::default() };
    let waits = json.get("wait_agents").and_then(|v| v.as_array())
        .is_some_and(|list| list.iter().any(|v| v.as_str() == Some("nova-agentd")));
    let installed = json.get("date").and_then(|v| v.as_str())
        .and_then(|d| d.parse::<jiff::Timestamp>().ok())
        .map(|t| installed_at(nova_time::local(t)));
    Update { installed, waits_for_agents: waits, working: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusal_of_an_older_service_is_told_in_words_with_a_way_out() {
        let refusal = "bad request: unknown variant `dispatcher_settings`, expected one of `list`, `create` at line 1 column 27";
        assert!(unknown_request(refusal));
        assert!(!unknown_request("Сначала загрузите настройки."));
        let update = update_from(Some(r#"{"date":"2026-11-15T19:29:28Z","wait_agents":["nova-agentd","nova-mcp"]}"#));
        assert!(update.waits_for_agents && update.installed.is_some());
        let banner = Service::Old(update).banner(false).unwrap();
        let text = banner.lines.join(" ");
        assert!(!text.contains("unknown variant"), "no protocol words: {text}");
        assert!(text.contains("включится сама") && text.contains("не пропадёт"));
        assert!(banner.actions.iter().any(|(_, a)| *a == A::Retry));
        assert!(banner.actions.iter().any(|(_, a)| *a == A::RestartService(false)));
        let asked = Service::Old(Update { working: Some(3), ..Default::default() }).banner(true).unwrap();
        assert!(asked.lines.last().unwrap().contains("(3)"));
        assert!(asked.actions.iter().any(|(_, a)| *a == A::RestartService(true)));
    }

    #[test]
    fn the_install_time_is_the_wall_clocks() {
        let wall = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", "2026-11-05 21:29:28").unwrap();
        assert_eq!(installed_at(wall), "05.11 21:29");
        let bad = update_from(Some(r#"{"date":"вчера"}"#));
        assert_eq!(bad.installed, None, "not RFC 3339: no time");
    }

    #[test]
    fn a_missing_install_log_still_explains_the_service() {
        assert_eq!(update_from(None), Update::default());
        assert_eq!(update_from(Some("not json")), Update::default());
        assert!(Service::Old(Update::default()).banner(false).unwrap().lines[1].contains("перезапуске"));
        assert!(Service::Ready.banner(false).is_none());
    }
}
