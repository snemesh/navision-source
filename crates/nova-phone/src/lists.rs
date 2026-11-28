// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Read-only project lists; absent decision metadata remains explicitly unavailable.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: u64,
    pub session: u64,
    pub project: String,
    pub title: String,
    pub status: TaskStatus,
}

/// Existing session execution state, not a claim that a task goal is completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Asleep,
    Idle,
    Working,
    Waiting,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// Existing card id, absent for a question in words; never an answer capability.
    pub id: Option<String>,
    pub task: u64,
    pub project: String,
    pub prompt: String,
    /// Decisions does not expose structured options; null means unavailable.
    pub options: Option<Vec<String>>,
    /// Decisions has no card revision; null must never be used as freshness proof.
    pub revision: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_state_and_unavailable_question_metadata_are_honest() {
        assert_eq!(serde_json::from_str::<TaskStatus>("\"future\"").unwrap(), TaskStatus::Unknown);
        let question = Question { id: None, task: 4, project: "p".into(), prompt: "Продолжить?".into(), options: None, revision: None };
        let value = serde_json::to_value(&question).unwrap();
        assert!(value["id"].is_null() && value["options"].is_null() && value["revision"].is_null());
        assert_eq!(serde_json::from_value::<Question>(value).unwrap(), question);
    }
}
