// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Голосовой ввод → «Словарь» in the compositor: the user's
//! dictionary (`nova_voice::Dictionary`) as the page shows it. The file is
//! read on a thread each time the page opens (an agent or the user may have
//! changed it) and written by the disk thread after every change;
//! `nova-voxd` reads it at its next recording.

use crate::frame::clock::Redraw;
use crate::state::NovaState;
use nova_settings::{DictAction, DictModel, Field, FieldId};
use nova_voice::Dictionary;
use smithay::reexports::calloop::channel;

#[derive(Debug, Default)]
pub struct DictPage {
    dict: Dictionary,
    /// Each word and its spellings joined, for the page.
    rows: Vec<(String, String)>,
    /// Shown in place of the section.
    pub open: bool,
    note: String,
}

impl DictPage {
    fn set(&mut self, dict: Dictionary) {
        self.rows = dict.words.iter().map(|w| (w.word.clone(), w.heard.join(", "))).collect();
        self.dict = dict;
    }

    /// Add `word` heard as `heard` (spellings at commas) → the file's new
    /// content, or why nothing was added.
    pub fn add(&mut self, word: &str, heard: &str) -> Result<Vec<u8>, &'static str> {
        if word.trim().is_empty() {
            return Err("Сначала напишите слово — как оно должно печататься");
        }
        let known = self.dict.words.iter().any(|w| nova_voice::dictionary::same_word(&w.word, word.trim()));
        if !known && self.dict.words.len() >= nova_voice::dictionary::MAX_WORDS {
            return Err("Словарь полон: удалите слово, которое больше не нужно");
        }
        let mut dict = self.dict.clone();
        dict.add(word, heard);
        self.note = format!("«{}» добавлено: работает со следующей записи", word.trim());
        self.set(dict);
        serde_json::to_vec_pretty(&self.dict).map_err(|_| "Не удалось сохранить словарь")
    }

    /// Remove the word at `index` of the rows → the file's new content.
    pub fn remove(&mut self, index: usize) -> Option<Vec<u8>> {
        let word = self.rows.get(index)?.0.clone();
        let mut dict = self.dict.clone();
        dict.remove(&word);
        self.note = format!("«{word}» удалено");
        self.set(dict);
        serde_json::to_vec_pretty(&self.dict).ok()
    }

    /// What the shell draws, with the page's fields.
    pub fn model(&self, fields: &super::page::fields::Fields) -> DictModel {
        DictModel {
            open: self.open,
            rows: self.rows.clone(),
            word: Field { placeholder: "Как писать: Novision".into(), ..fields.view(FieldId::DictWord) },
            heard: Field { placeholder: "Как слышится: на Vision, нова вижн".into(), ..fields.view(FieldId::DictHeard) },
            note: self.note.clone(),
        }
    }
}

impl NovaState {
    /// A control of the dictionary page.
    pub(crate) fn dict_action(&mut self, action: DictAction) {
        let fields = &mut self.voice.page.fields;
        match action {
            DictAction::Open => {
                self.voice.dict.open = true;
                self.voice.dict.note.clear();
                fields.press(FieldId::DictWord, 0);
                self.dict_load();
            }
            DictAction::Close => {
                self.voice.dict.open = false;
                if matches!(fields.focus, Some(FieldId::DictWord | FieldId::DictHeard)) {
                    fields.blur();
                }
            }
            DictAction::Add => {
                let (word, heard) = (fields.text(FieldId::DictWord).to_string(), fields.text(FieldId::DictHeard).to_string());
                match self.voice.dict.add(&word, &heard) {
                    Ok(bytes) => {
                        crate::fs::disk::write(Dictionary::path(), bytes, "dictionary");
                        fields.clear(FieldId::DictWord);
                        fields.clear(FieldId::DictHeard);
                        fields.press(FieldId::DictWord, 0);
                    }
                    Err(why) => why.clone_into(&mut self.voice.dict.note),
                }
            }
            DictAction::Remove(i) => {
                if let Some(bytes) = self.voice.dict.remove(i) {
                    crate::fs::disk::write(Dictionary::path(), bytes, "dictionary");
                }
            }
        }
        self.frame.redraw(Redraw::Voice);
    }

    /// Enter in a field of the dictionary: from the word on to how it is
    /// heard, from there it adds.
    pub(crate) fn dict_enter(&mut self, id: FieldId) {
        if id == FieldId::DictWord {
            self.voice.page.fields.press(FieldId::DictHeard, usize::MAX);
            self.frame.redraw(Redraw::Voice);
        } else {
            self.dict_action(DictAction::Add);
        }
    }

    /// Read the file on a thread; it lands on the page in the event loop.
    fn dict_load(&mut self) {
        let (tx, rx) = channel::channel::<Dictionary>();
        let watched = self.loop_handle.insert_source(rx, |event, _, state| {
            if let channel::Event::Msg(dict) = event {
                state.voice.dict.set(dict);
                state.frame.redraw(Redraw::Voice);
            }
        });
        if let Err(err) = watched {
            tracing::warn!(error = %err.error, "dictionary: cannot watch the read");
            return;
        }
        let spawned = nova_panic::spawn("read-dictionary", move || {
            let _ = tx.send(Dictionary::load(&Dictionary::path()));
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "dictionary: no thread to read it");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_added_replaced_and_removed_with_the_file_s_content() {
        let mut page = DictPage::default();
        assert!(page.add("  ", "x").is_err(), "no word, nothing added");
        let bytes = page.add("Novision", "на Vision, нова вижн").unwrap();
        let saved: Dictionary = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved.words[0].heard, vec!["на Vision".to_string(), "нова вижн".into()]);
        assert_eq!(page.rows, vec![("Novision".to_string(), "на Vision, нова вижн".to_string())]);
        assert!(page.note.contains("«Novision» добавлено"));
        page.add("novision", "новижн").unwrap();
        assert_eq!(page.rows.len(), 1, "the same word replaces its entry");
        page.add("NovaOS", "нова ос").unwrap();
        let bytes = page.remove(0).unwrap();
        let saved: Dictionary = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved.words.iter().map(|w| w.word.as_str()).collect::<Vec<_>>(), ["NovaOS"]);
        assert!(page.remove(9).is_none());
    }
}
