// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The CLIs' subscriptions of the user's own (`nova_agent::accounts`) a
//! task may run on: named in `start_task`'s `account` («на рабочей»),
//! listed in its description and errors, told back by `task_status`.

use nova_agent::accounts::Account;

/// Subscription `named` among `list`: its name in any case, or its number
/// (`2`, `#2`) as the list tells it.
pub(super) fn find<'a>(list: &'a [Account], named: &str) -> Option<&'a Account> {
    let named = named.trim();
    let id = named.trim_start_matches('#').parse::<u32>().ok();
    list.iter().find(|a| Some(a.id) == id || a.name.trim().to_lowercase() == named.to_lowercase())
}

/// The list as the tool's description and errors say it.
pub(super) fn said(list: &[Account]) -> String {
    if list.is_empty() {
        return "none: each CLI runs on the user's own login".into();
    }
    list.iter().map(|a| format!("«{}» ({}, #{})", a.name, a.provider.label(), a.id)).collect::<Vec<_>>().join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::Provider;

    fn list() -> Vec<Account> {
        vec![
            Account { id: 2, provider: Provider::CLAUDE, name: "Рабочая".into() },
            Account { id: 3, provider: Provider::CODEX, name: "Подписка 3".into() },
        ]
    }

    #[test]
    fn found_by_name_in_any_case_or_by_number() {
        let list = list();
        assert_eq!(find(&list, " рабочая ").map(|a| a.id), Some(2));
        assert_eq!(find(&list, "#3").map(|a| a.id), Some(3));
        assert_eq!(find(&list, "3").map(|a| a.id), Some(3));
        assert!(find(&list, "Личная").is_none());
    }

    #[test]
    fn said_with_their_clis_and_numbers() {
        assert_eq!(said(&list()), "«Рабочая» (Claude, #2); «Подписка 3» (Codex, #3)");
        assert!(said(&[]).starts_with("none"));
    }
}
