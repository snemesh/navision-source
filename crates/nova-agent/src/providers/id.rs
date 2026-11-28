// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`Provider`]: which agent CLI a session runs on, as an open id
//! ("claude", "codex", whatever an adapter names itself). It is what
//! settings, journals and the service's protocol keep, so it stays a plain
//! string on the wire: values written before adapters existed read the same.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::HashSet,
    fmt,
    sync::{Mutex, OnceLock, PoisonError},
};

/// An agent CLI's id. Cheap to copy; what it does is its adapter's
/// ([`Provider::adapter`]). An id no adapter has (a journal of a CLI no
/// longer known) is kept as it is and starts nothing.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Provider(&'static str);

/// The most ids read with no adapter behind them that are kept apart. Such
/// an id is kept for the process (a `&'static str`), so it is bounded: a
/// client of the socket writing made-up names must not grow the service's
/// memory. Real ones are a CLI removed since its journals were written —
/// a handful in a machine's life; 64 leaves them all their own names. Past
/// it an id reads as [`UNKNOWN`]: its sessions still list and start
/// nothing, only their CLI's name shows as «unknown»; nothing else breaks.
const UNKNOWN_IDS: usize = 64;
const UNKNOWN: &str = "unknown";

/// The longest id kept as it is, for the same reason: ids are a word
/// («claude», «gemini-cli»); a longer one is no CLI's and reads as [`UNKNOWN`].
const ID_CHARS: usize = 64;

impl Provider {
    /// An adapter's own id ([`crate::providers::CliAdapter::id`]).
    pub const fn new(id: &'static str) -> Provider {
        Provider(id)
    }

    /// Ids of the adapters NovaOS ships, for defaults and tests; others
    /// need no name here.
    pub const CLAUDE: Provider = crate::providers::claude::ID;
    pub const CODEX: Provider = crate::providers::codex::ID;

    pub fn as_str(self) -> &'static str {
        self.0
    }

    /// The id `id` names: an adapter's, else one kept as it is.
    pub fn named(id: &str) -> Provider {
        if let Some(a) = crate::providers::all().into_iter().find(|a| a.id().0 == id) {
            return a.id();
        }
        static SEEN: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
        let mut seen = SEEN.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = seen.get(id) {
            return Provider(known);
        }
        if seen.len() >= UNKNOWN_IDS || id.chars().count() > ID_CHARS {
            return Provider(UNKNOWN);
        }
        let kept: &'static str = Box::leak(id.to_string().into_boxed_str());
        seen.insert(kept);
        Provider(kept)
    }

    /// Its adapter; `None` for an id no adapter has.
    pub fn adapter(self) -> Option<&'static dyn crate::providers::CliAdapter> {
        crate::providers::get(self)
    }

    /// Its name for people: the adapter's, else the id.
    pub fn label(self) -> &'static str {
        self.adapter().map_or(self.0, |a| a.label())
    }

    /// The CLI's program name.
    pub fn program(self) -> &'static str {
        self.adapter().map_or(self.0, |a| a.program())
    }
}

/// The first adapter of the registry: Claude Code.
impl Default for Provider {
    fn default() -> Self {
        crate::providers::all().first().map_or(Provider::CLAUDE, |a| a.id())
    }
}

impl fmt::Debug for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Provider({})", self.0)
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Serialize for Provider {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for Provider {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let id = std::borrow::Cow::<str>::deserialize(d)?;
        Ok(Provider::named(&id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_values_read_as_the_same_ids() {
        let read: Vec<Provider> = serde_json::from_str(r#"["claude","codex"]"#).unwrap();
        assert_eq!(read, [Provider::CLAUDE, Provider::CODEX]);
        assert_eq!(serde_json::to_string(&Provider::CODEX).unwrap(), r#""codex""#);
        assert_eq!(Provider::CLAUDE.label(), "Claude");
    }

    #[test]
    fn an_id_with_no_adapter_is_kept_and_starts_nothing() {
        let p: Provider = serde_json::from_str(r#""gone-cli""#).unwrap();
        assert_eq!((p.as_str(), p.label(), p.adapter().is_none()), ("gone-cli", "gone-cli", true));
        assert_eq!(Provider::named("gone-cli"), p, "read twice, the same id");
        assert_eq!(Provider::named(&"x".repeat(ID_CHARS + 1)).as_str(), UNKNOWN);
    }
}
