// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Фокус: the mode of «Фокус» the control centre switches
//! («Не беспокоить», «Работа», «Сон», «Личное»), as data. The page is a
//! first one: the control centre's thread fills it ([`FocusModel`] grows by
//! `#[serde(default)]` fields).

use nova_system::FocusMode;
use serde::{Deserialize, Serialize};

/// What Фокус shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusModel {
    /// The mode on; none: Фокус is off.
    pub mode: Option<FocusMode>,
}

/// What Фокус's controls do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusAction {
    /// This mode on, or Фокус off: what the control centre's sheet does.
    Mode(Option<FocusMode>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_without_fields_is_focus_off() {
        assert_eq!(serde_json::from_str::<FocusModel>("{}").unwrap(), FocusModel::default());
        let a = FocusAction::Mode(Some(FocusMode::Sleep));
        assert_eq!(serde_json::from_str::<FocusAction>(&serde_json::to_string(&a).unwrap()).unwrap(), a);
    }
}
