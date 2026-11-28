// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A small JSON file of the user's (apps.json, pins.json) read whole, whose
//! next save replaces it whole: one that is there but cannot be read is kept
//! beside it as `<name>.broken`, so a slip of a hand edit costs the user
//! nothing they cannot put back.

use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};

/// The value in the JSON file at `path`; the default when there is no file.
/// A file that cannot be read as `T` (not JSON, not UTF-8, of another shape)
/// is the default too, its bytes kept as `<name>.broken` (off this thread,
/// [`super::disk`]); `what` names it in the log.
pub(crate) fn load<T: DeserializeOwned + Default>(path: &Path, what: &'static str) -> T {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return T::default(),
        Err(err) => {
            tracing::warn!(%err, path = %path.display(), what, "cannot read the file; nothing in it counts");
            return T::default();
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(err) => {
            let kept = broken_path(path);
            tracing::warn!(%err, path = %path.display(), kept = %kept.display(), what, "ignoring a broken file; a copy is kept");
            super::disk::write(kept, bytes, what);
            T::default()
        }
    }
}

/// `<name>.broken` beside `path`.
fn broken_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".broken");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default, serde::Deserialize, Debug, PartialEq)]
    struct File {
        #[serde(default)]
        names: Vec<String>,
    }

    #[test]
    fn a_good_file_is_read_and_leaves_no_copy() {
        let dir = std::env::temp_dir().join(format!("nova-kept-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("names.json");
        assert_eq!(load::<File>(&path, "names"), File::default(), "no file: the default");
        std::fs::write(&path, r#"{"names":["a"]}"#).unwrap();
        assert_eq!(load::<File>(&path, "names").names, ["a"]);
        std::fs::write(&path, r#"{"names":3}"#).unwrap();
        assert_eq!(load::<File>(&path, "names"), File::default(), "another shape: the default");
        crate::fs::disk::flush();
        let kept = std::fs::read_to_string(dir.join("names.json.broken"));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(kept.unwrap(), r#"{"names":3}"#);
    }

    #[test]
    fn the_copy_is_named_beside() {
        assert_eq!(broken_path(Path::new("/c/nova/apps.json")), Path::new("/c/nova/apps.json.broken"));
    }
}
