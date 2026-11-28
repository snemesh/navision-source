// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where agents test applications. Desktop numbers are one-based.
use serde::{Deserialize, Serialize};

pub const MAX_WORKSPACE: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Testing {
    pub workspace: usize,
    /// Empty: the desktop owner's Linux account.
    pub user: String,
}
impl Default for Testing {
    fn default() -> Self { Self { workspace: 5, user: String::new() } }
}
impl Testing {
    pub fn workspace(&self) -> usize { self.workspace.clamp(1, MAX_WORKSPACE) }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TestingModel {
    pub workspace: usize,
    pub accounts: Vec<String>,
    pub account: usize,
}

impl Default for TestingModel {
    fn default() -> Self {
        Self { workspace: 5, accounts: vec!["Моя учётная запись".into()], account: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_settings_choose_fifth_desktop_and_owner() {
        let t: Testing = serde_json::from_str("{}").unwrap();
        assert_eq!(t.workspace(), 5);
        assert!(t.user.is_empty());
        assert_eq!(Testing { workspace: 0, ..t.clone() }.workspace(), 1);
        assert_eq!(Testing { workspace: usize::MAX, ..t }.workspace(), MAX_WORKSPACE);
    }
}
