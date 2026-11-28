// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's explicit choices for a new task.

use crate::{Autonomy, Provider};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskAgent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<TaskLogin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Force a subscription instead of a model server. Omitting the login
/// lets the task role choose; Own selects the CLI's own sign-in.
// serde: closed — an unknown login selector must fail instead of charging a default subscription.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskLogin {
    Main,
    Own,
    Account(u32),
}

/// A chat started by the user with a specific executor or its project's task role.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatOn {
    pub provider: Provider,
    pub cwd: String,
    pub autonomy: Autonomy,
    pub model: Option<String>,
    pub profile: Option<String>,
    pub login: Option<TaskLogin>,
    pub parent: Option<u64>,
    pub project: Option<String>,
    #[serde(default)]
    pub inherit_tasks: bool,
}
