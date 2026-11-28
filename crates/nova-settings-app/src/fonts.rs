// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The fonts the Settings window draws in besides the theme's: the
//! Помощник's «Внешний вид» shows each conversation font on its card and
//! its sample in the code font chosen there.

use nova_app::Fonts;
use nova_ipc::SectionModel;
use nova_settings::assistant_look::ChatFont;

/// The window's reading families and code font for the section shown.
pub(crate) fn of(model: Option<&SectionModel>) -> Fonts<'_> {
    let mono = match model {
        Some(SectionModel::AssistantLook(v)) => v.monos.get(v.mono).map(String::as_str),
        _ => None,
    };
    Fonts { read: &ChatFont::FAMILIES, mono }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_settings::AssistantLookModel;

    #[test]
    fn the_cards_families_and_the_chosen_code_font() {
        let model = SectionModel::AssistantLook(AssistantLookModel { monos: vec!["JetBrains Mono".into(), "IBM Plex Mono".into()], mono: 1, ..Default::default() });
        let f = of(Some(&model));
        assert_eq!(f.read, ChatFont::FAMILIES);
        assert_eq!(f.mono, Some("IBM Plex Mono"));
        assert_eq!(of(None).mono, None, "elsewhere the theme's");
    }
}
