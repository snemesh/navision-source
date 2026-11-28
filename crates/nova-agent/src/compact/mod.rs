// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A long conversation (the dispatcher's, a chat's, a task's) compacted ahead of its window's end
//! (`docs/system-brain/compaction.md`): at a calm moment ([`policy`]) a
//! quick model sums up what the journal says since the last digest
//! ([`prompt`]), the code checks that nothing open was lost ([`digest`]),
//! the digests are kept as files with a list of them ([`index`]), and the
//! next turn runs in a new CLI session that hears the working state, the
//! chronicle and the journal after it ([`head`]). The journal itself is
//! never replaced: every digest says which stretch of it it covers.
//!
//! The pure core: the service reads and writes the files around it.

pub mod digest;
pub mod head;
pub mod index;
pub mod policy;
pub mod prompt;
pub mod shape;

use serde::{Deserialize, Serialize};

/// What a session keeps of its compaction ([`crate::wire::SessionInfo::compaction`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compaction {
    /// The newest digest whose working state stands (its number in the
    /// index); 0: none yet.
    #[serde(default)]
    pub digest: u32,
    /// The last seq of the journal the digests cover.
    #[serde(default)]
    pub upto: u64,
    /// Made, not applied yet: once the agent is not at work, its next start
    /// is a new session that hears the digest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub due: bool,
}

impl Compaction {
    /// Whether a digest stands at all.
    pub fn any(&self) -> bool {
        self.digest > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compaction_reads_back_and_an_old_record_reads_as_none() {
        let c = Compaction { digest: 7, upto: 5980, due: true };
        let line = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Compaction>(&line).unwrap(), c);
        let bare: Compaction = serde_json::from_str("{}").unwrap();
        assert!(!bare.any() && !bare.due);
        assert!(!serde_json::to_string(&Compaction { due: false, ..c }).unwrap().contains("due"));
    }
}
