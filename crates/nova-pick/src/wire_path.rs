// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Paths on the pick's wire as they are on disk: a UTF-8 path is a JSON
//! string (what older sides wrote and read), any other one the array of
//! its bytes, so a folder or file whose name is not UTF-8 neither panics
//! the request nor turns into another path.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

/// One path as it is written.
#[derive(Serialize)]
#[serde(untagged)]
enum Out<'a> {
    Text(&'a str),
    Bytes(&'a [u8]),
}

impl<'a> Out<'a> {
    fn of(path: &'a Path) -> Self {
        path.to_str().map_or_else(|| Out::Bytes(path.as_os_str().as_bytes()), Out::Text)
    }
}

/// One path as it is read.
#[derive(Deserialize)]
#[serde(untagged)]
enum In {
    Text(String),
    Bytes(Vec<u8>),
}

impl From<In> for PathBuf {
    fn from(path: In) -> Self {
        match path {
            In::Text(text) => text.into(),
            In::Bytes(bytes) => OsString::from_vec(bytes).into(),
        }
    }
}

/// `#[serde(with)]` for an `Option<PathBuf>`.
pub(crate) mod opt {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(path: &Option<PathBuf>, s: S) -> Result<S::Ok, S::Error> {
        path.as_deref().map(Out::of).serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<PathBuf>, D::Error> {
        Ok(Option::<In>::deserialize(d)?.map(PathBuf::from))
    }
}

/// `#[serde(with)]` for a `Vec<PathBuf>`.
pub(crate) mod vec {
    use super::*;

    pub(crate) fn serialize<S: Serializer>(paths: &[PathBuf], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(paths.iter().map(|p| Out::of(p)))
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<PathBuf>, D::Error> {
        Ok(Vec::<In>::deserialize(d)?.into_iter().map(PathBuf::from).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Both {
        #[serde(with = "opt")]
        one: Option<PathBuf>,
        #[serde(with = "vec")]
        many: Vec<PathBuf>,
    }

    fn raw(bytes: &[u8]) -> PathBuf {
        OsString::from_vec(bytes.to_vec()).into()
    }

    #[test]
    fn a_utf8_path_is_the_string_it_always_was() {
        let both = Both { one: Some("/home/u/Документы".into()), many: vec!["/a b".into()] };
        let line = serde_json::to_string(&both).unwrap();
        assert_eq!(line, r#"{"one":"/home/u/Документы","many":["/a b"]}"#);
        assert_eq!(serde_json::from_str::<Both>(&line).unwrap(), both);
    }

    #[test]
    fn a_path_that_is_not_utf8_comes_back_byte_for_byte() {
        let both = Both { one: Some(raw(b"/tmp/caf\xe9")), many: vec![raw(b"/x/\xff.txt"), "/y".into()] };
        let line = serde_json::to_string(&both).unwrap();
        assert_eq!(serde_json::from_str::<Both>(&line).unwrap(), both, "{line}");
        let none = Both { one: None, many: vec![] };
        assert_eq!(serde_json::from_str::<Both>(&serde_json::to_string(&none).unwrap()).unwrap(), none);
    }
}
