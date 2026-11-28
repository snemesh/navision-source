// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Открыть…» and «Сохранить как…» ask NovaOS's file chooser
//! (`nova_pick::Files`, waited for by `nova_pick::Choosing`).

use nova_pick::{Mode, Pick};
use std::path::Path;

/// What the chooser is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Files to open in new tabs.
    Open,
    /// Where to save document `id`.
    SaveAs(u64),
}

/// The request for `ask`, starting in `folder`; `name`: the name to suggest.
pub fn request(ask: &Ask, folder: &Path, name: &str, file: Option<&Path>) -> Pick {
    match ask {
        Ask::Open => Pick { mode: Mode::Open, title: "Открыть файлы".into(), accept: Some("Открыть".into()), multiple: true, folder: Some(folder.to_path_buf()), ..Pick::default() },
        Ask::SaveAs(_) => Pick {
            mode: Mode::Save,
            title: "Сохранить как".into(),
            accept: Some("Сохранить".into()),
            folder: Some(folder.to_path_buf()),
            name: Some(name.to_string()),
            file: file.map(Path::to_path_buf),
            ..Pick::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_say_what_is_asked() {
        let pick = request(&Ask::SaveAs(3), Path::new("/home/u"), "Без названия.txt", None);
        assert_eq!((pick.mode, pick.name.as_deref(), pick.accept.as_deref()), (Mode::Save, Some("Без названия.txt"), Some("Сохранить")));
        assert!(request(&Ask::Open, Path::new("/"), "", None).multiple);
    }
}
