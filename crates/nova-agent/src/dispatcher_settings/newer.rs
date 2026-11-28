// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The settings file as written, record by record: a record this build cannot read — a scope of a newer build,
//! met after going back to an older one — is kept aside and written back as it was, and the rest is read. One
//! such record made the whole file unreadable, and with it every Dispatcher's and project task's start.

use super::{Catalog, Record};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// [`Catalog`] as the file holds it.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Raw {
    records: Vec<Value>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl From<Raw> for Catalog {
    fn from(raw: Raw) -> Self {
        let (mut records, mut newer) = (Vec::new(), Vec::new());
        for value in raw.records {
            match serde_json::from_value::<Record>(value.clone()) {
                Ok(record) => records.push(record),
                Err(err) => {
                    tracing::warn!(%err, "a dispatcher settings record of a newer build is kept as it is");
                    newer.push(value);
                }
            }
        }
        Catalog { records, extra: raw.extra, newer }
    }
}

impl From<Catalog> for Raw {
    fn from(catalog: Catalog) -> Self {
        let records = catalog.records.iter().filter_map(|r| serde_json::to_value(r).ok()).chain(catalog.newer).collect();
        Raw { records, extra: catalog.extra }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatcher_settings::{Scope, Settings};

    #[test]
    fn a_record_of_a_newer_scope_is_written_back_as_it_was() {
        let mut catalog = Catalog::default();
        catalog.save(Scope::System, 0, Settings { instructions: "свои".into(), ..Default::default() }, "r".into(), 1).unwrap();
        let mut file = serde_json::to_value(&catalog).unwrap();
        let mut team = file["records"][0].clone();
        team["scope"] = serde_json::json!({ "kind": "team", "id": "t1" });
        file["records"].as_array_mut().unwrap().push(team.clone());
        let read: Catalog = serde_json::from_value(file).unwrap();
        assert_eq!((read.records.len(), read.newer.len()), (1, 1));
        let again = serde_json::to_value(&read).unwrap();
        assert_eq!(again["records"][1], team, "kept for the newer build");
    }
}
