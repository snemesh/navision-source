// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session on a subscription of its own ([`nova_agent::accounts`]): its
//! CLI is pointed at that subscription's folder, in place of the agents'
//! usual one ([`crate::cli_dir`]). Done as the CLI starts, after the cage
//! is set: the folder lies where the cage lets the CLI write, as the usual
//! one does.

use nova_agent::accounts::{Account, Accounts};
use nova_agent::{Config, Provider};

/// Resolve the chosen subscription without falling back to a different login.
pub fn get(accounts: &Accounts, provider: Provider, id: Option<u32>) -> Result<Option<Account>, String> {
    id.map(|id| {
        let account = accounts.get(id)?.ok_or_else(|| nova_agent::words::accounts::no_account().to_string())?;
        if account.provider != provider {
            return Err(crate::words::chat::account_of_other_cli(&account.name, account.provider.label(), provider.label()));
        }
        Ok(account)
    }).transpose()
}

/// Point `config`'s CLI at its subscription, read from `accounts`; none
/// chosen: as it is. A subscription that is gone or of another CLI is
/// refused: the chat says why instead of running on another login.
pub fn put(config: &mut Config, accounts: &Accounts) -> Result<(), String> {
    let Some(id) = config.account else { return Ok(()) };
    let account = accounts.get(id)?.ok_or_else(|| nova_agent::words::accounts::no_account().to_string())?;
    point(config, &account)
}

fn point(config: &mut Config, account: &Account) -> Result<(), String> {
    if account.provider != config.provider {
        return Err(crate::words::chat::account_of_other_cli(&account.name, account.provider.label(), config.provider.label()));
    }
    let (var, folder) = account.env()?;
    config.env.retain(|(k, _)| *k != var);
    config.env.push((var, folder));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::Provider;

    #[test]
    fn a_subscription_of_another_cli_is_refused() {
        let mut config = Config::new(Provider::CLAUDE, "/p");
        config.account = Some(1);
        let codex = Account { id: 1, provider: Provider::CODEX, name: "Рабочая".into() };
        let why = point(&mut config, &codex).unwrap_err();
        assert!(why.contains("Рабочая"), "{why}");
        assert!(config.env.is_empty(), "nothing pointed");
    }

    #[test]
    fn no_subscription_chosen_leaves_the_cli_as_it_is() {
        let mut config = Config::new(Provider::CLAUDE, "/p");
        config.env.push(("CLAUDE_CONFIG_DIR".into(), "/agents".into()));
        put(&mut config, &Accounts::new("/nonexistent/accounts.json".into())).unwrap();
        assert_eq!(config.env, vec![("CLAUDE_CONFIG_DIR".to_string(), "/agents".to_string())]);
        config.account = Some(4);
        assert!(put(&mut config, &Accounts::new("/nonexistent/accounts.json".into())).is_err(), "a subscription that is gone");
    }
}
