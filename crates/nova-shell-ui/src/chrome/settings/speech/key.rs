// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The provider's key: a field that always shows dots, «Вставить» from the
//! clipboard, «Сохранить» once something is typed, «Проверить» — a real
//! word read with the stored key — and «Удалить»; how the key is doing in
//! plain words under it; where keys are made, and what the provider's key
//! is and is not (a ChatGPT sign-in does not cover OpenAI's speech API).

use super::*;

/// The tab.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct KeyPanel<'a> {
    /// «Ключ API OpenAI».
    pub title: &'a str,
    pub field: FieldView<'a>,
    /// A key is in the keyring.
    pub stored: bool,
    /// A keyring job or a check runs: the buttons wait.
    pub busy: bool,
    pub status: &'a str,
    pub tone: Tone,
    /// One line about the key, and where to get one.
    pub note: &'a str,
    pub site: &'a str,
}

pub(super) fn panel(c: &mut Ctx, p: &KeyPanel, area: RectF, m: &mut dyn Measure) {
    let (x, w) = (area.x, area.w);
    let mut g = Group::new(c, "set-speech-key", x, area.y, w);
    let head = g.custom(c, 56.0, 0.0);
    let ic = RectF::new(head.x + row::PAD, head.y + 14.0, row::IC, row::IC);
    c.squircle("set-speech-key-ic", ic, Icon::Key, c.input.theme.accent.peach);
    let ts = c.ts(row::TITLE.0, 500, c.text_color());
    let tx = ic.x + row::IC + row::IC_GAP;
    let tw = head.x + head.w - row::PAD - tx;
    c.text((tx, head.y + 10.0), m.ellipsize(p.title, tw, &ts), ts);
    status(c, "set-speech-key-status", tx, head.y + 38.0, tw, p.status, p.tone, m);

    // The field and its buttons under the head.
    let line = g.custom(c, 56.0, 0.0);
    let typed = !p.field.text.is_empty();
    let mut buttons: Vec<(&str, Option<Icon>, Tint, SpeechAction)> = vec![("Вставить", Some(Icon::Copy), Tint::Clear, SpeechAction::KeyPaste)];
    if typed {
        buttons.push(("Сохранить", None, Tint::Accent(c.accent()[1]), SpeechAction::KeySave));
    } else if p.stored {
        buttons.push(("Проверить", Some(Icon::Check), Tint::Accent(c.accent()[1]), SpeechAction::KeyCheck));
        buttons.push(("Удалить", Some(Icon::Trash), Tint::Clear, SpeechAction::KeyDelete));
    }
    let widths: Vec<f32> = buttons.iter().map(|(l, i, ..)| button_width(l, *i, m)).collect();
    let room: f32 = widths.iter().sum::<f32>() + 8.0 * (buttons.len() as f32 - 1.0);
    let by = line.y + (line.h - Size::M.height()) / 2.0;
    let mut bx = line.x + line.w - row::PAD - room;
    let fx = line.x + row::PAD;
    let placeholder = if p.stored { "Вставьте новый ключ, чтобы заменить" } else { "Вставьте ключ API" };
    let shown = FieldView { placeholder, ..p.field };
    let at = |b| Action::from(SpeechAction::Caret(FieldId::SpeechKey, b));
    c.field("set-speech-key-field", RectF::new(fx, line.y + (line.h - field::H) / 2.0, bx - 10.0 - fx, field::H), &shown, 1, &at, m);
    for (i, ((label, icon, tint, action), bw)) in buttons.into_iter().zip(widths).enumerate() {
        button(c, &format!("set-speech-key-btn-{i}"), bx, by, label, icon, tint, Action::from(action), p.busy, m);
        bx += bw + 8.0;
    }
    let y = g.end(c);
    let site = if p.site.is_empty() { String::new() } else { format!("Ключ создаётся на {}", p.site) };
    c.footnotes(x, y, w, area.y + area.h, &[p.note, &site, "Ключи хранятся в системной связке ключей, не в settings.json"], m);
}

#[cfg(test)]
mod tests {
    use super::super::super::super::testkit::*;
    use super::super::tests::*;
    use super::*;

    fn key(p: KeyPanel<'static>) -> Scene {
        scene_of(SpeechView { providers: providers(), tabs: TABS, tab: 3, panel: SpeechPanel::Key(p), ..Default::default() }, (1920.0, 1080.0))
    }

    #[test]
    fn the_buttons_follow_what_there_is_to_do() {
        let none = actions(&key(KeyPanel { title: "Ключ API OpenAI", status: "Нужен ключ", tone: Tone::Warn, ..Default::default() }));
        assert!(none.contains(&SpeechAction::KeyPaste) && !none.contains(&SpeechAction::KeyCheck) && !none.contains(&SpeechAction::KeyDelete));
        let typed = actions(&key(KeyPanel { field: FieldView { text: "sk-1", caret: 4, anchor: 4, masked: true, focused: true, ..Default::default() }, ..Default::default() }));
        assert!(typed.contains(&SpeechAction::KeySave));
        let stored = actions(&key(KeyPanel { stored: true, ..Default::default() }));
        assert!(stored.contains(&SpeechAction::KeyCheck) && stored.contains(&SpeechAction::KeyDelete) && !stored.contains(&SpeechAction::KeySave));
        let busy = actions(&key(KeyPanel { stored: true, busy: true, ..Default::default() }));
        assert!(!busy.contains(&SpeechAction::KeyCheck), "a running check takes no other");
    }

    #[test]
    fn the_key_is_never_shown_and_the_page_says_where_keys_come_from() {
        let s = key(KeyPanel {
            title: "Ключ API OpenAI",
            field: FieldView { text: "sk-secret", caret: 9, anchor: 9, masked: true, focused: true, ..Default::default() },
            status: "Ключ не подошёл: OpenAI не принял ключ",
            tone: Tone::Bad,
            note: "Подписка ChatGPT (вход в Codex) не даёт доступа к API речи — нужен ключ API",
            site: "platform.openai.com/api-keys",
            ..Default::default()
        });
        let t = texts(&s);
        assert!(!t.iter().any(|t| t.contains("secret")), "{t:?}");
        assert!(t.contains(&"Ключ создаётся на platform.openai.com/api-keys") && t.iter().any(|t| t.starts_with("Подписка ChatGPT")), "{t:?}");
        assert_eq!(plate_style(&s, "set-speech-key-status-dot").top, theme().accent.danger);
    }
}
