// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The limits of one account's subscription as the service last heard them ([`AccountLimits`]).

use crate::{Limits, Provider};
use serde::{Deserialize, Serialize};

/// The latest limits of one account's subscription, as an agent of it
/// last told them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountLimits {
    pub provider: Provider,
    /// Who is signed in, as the CLI says it («max · me@example.com»).
    pub account: String,
    pub limits: Limits,
    /// When they were told, Unix ms.
    #[serde(default)]
    pub seen: i64,
    /// The account the provider's CLI is signed in to now: the one new
    /// sessions of the subscription run on.
    #[serde(default)]
    pub current: bool,
    /// The logins signed in to it now: `None` the CLI's user's own, `Some`
    /// a subscription of its own ([`crate::accounts`], by id), as
    /// [`super::SessionInfo::account`] names them. Several logins of one CLI are
    /// current at once, each on its own account: a chat's limits are those
    /// of the account its login is on. Empty when not current, and from
    /// an older service (then any current one of the provider).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logins: Vec<Option<u32>>,
    /// Every window known of the account: the week, the week of one model,
    /// Codex's five hours ([`crate::usage::window`]); `limits` is the fullest of them. An
    /// older service: none, `limits` alone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<Limits>,
    /// The plan as the provider names it («max», «pro»); empty: not known.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plan: String,
    /// When they were last read from the provider itself, Unix ms
    /// ([`super::Request::RefreshLimits`]); 0: only heard from chats.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fetched: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl AccountLimits {
    /// Whether every window they count has started over (`now`: Unix
    /// seconds): what they say is no longer so.
    pub fn stale(&self, now: i64) -> bool {
        self.shown(now).is_none()
    }

    /// Whether a chat of `provider` on `login` runs on this account now
    /// (an older service names no logins: any current one of the provider).
    pub fn runs(&self, provider: Provider, login: Option<u32>) -> bool {
        self.provider == provider && self.current && (self.logins.is_empty() || self.logins.contains(&login))
    }
}
