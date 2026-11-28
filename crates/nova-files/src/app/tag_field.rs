// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The field a tag's name is typed in: a tag of the sidebar renamed in
//! place (its menu's «Переименовать»), or a tag added to what «Свойства»
//! are about, chips before the caret as in Finder's «Теги» (Enter adds,
//! ⌫ in the empty field takes the last off). And the chips of
//! «Свойства»: their tags, taken off one by one.

use super::{FilesApp, Focus};
use crate::{tags::same, Field};

/// What a tag's name is typed for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagFor {
    /// The sidebar's tag of this name, renamed.
    Rename(String),
    /// A tag put on what «Свойства» are about.
    Add,
}

impl FilesApp {
    /// What the tag field is typed for, while it has the keys.
    pub fn tag_field_for(&self) -> Option<&TagFor> {
        self.fields.tag.as_ref().map(|(f, _)| f)
    }

    /// Rename the sidebar's tag `name`: its name in a field, all selected.
    pub fn start_tag_rename(&mut self, name: &str) {
        self.commit_rename();
        self.menu = None;
        let mut field = Field::new(name);
        field.select_all();
        self.fields.tag = Some((TagFor::Rename(name.to_owned()), field));
        self.fields.search = false;
        self.fields.naming = false;
    }

    /// Give «Свойства»' tag field the keys (a click on it, «Теги…»).
    pub fn start_tag_add(&mut self) {
        if self.props.is_none() {
            self.open_props();
        }
        if self.props.is_some() && self.focus() != Some(Focus::Tag) {
            self.commit_rename();
            self.fields.tag = Some((TagFor::Add, Field::default()));
            self.fields.search = false;
            self.fields.naming = false;
        }
    }

    pub(super) fn tag_field_empty(&self) -> bool {
        self.fields.tag.as_ref().is_none_or(|(_, f)| f.is_empty())
    }

    /// Enter: the tag is renamed, or put on; adding goes on with an empty field.
    pub(super) fn commit_tag_field(&mut self) {
        let Some((what, field)) = self.fields.tag.take() else { return };
        // As the files will carry it (a comma is a space), so the toast names it right too.
        let name = crate::tags::name(field.text());
        match what {
            TagFor::Rename(old) => {
                if !name.is_empty() && name != old && !self.rename_tag(&old, &name) {
                    self.toast(format!("Тег «{name}» уже есть"));
                }
            }
            TagFor::Add => {
                if !name.is_empty() {
                    self.add_props_tag(&name);
                }
                self.fields.tag = Some((TagFor::Add, Field::default()));
            }
        }
    }

    pub(super) fn cancel_tag_field(&mut self) {
        self.fields.tag = None;
    }

    /// The tag field lets go of the keys (a click elsewhere): a rename is kept.
    pub fn leave_tag_field(&mut self) {
        match self.fields.tag.as_ref().map(|(w, _)| w.clone()) {
            Some(TagFor::Rename(_)) => self.commit_tag_field(),
            Some(TagFor::Add) => self.fields.tag = None,
            None => {}
        }
    }

    /// The tags of what «Свойства» are about (its first item's).
    pub fn props_tags(&self) -> Vec<String> {
        let Some(p) = self.props.as_ref() else { return Vec::new() };
        let info = || p.info.as_ref()?.as_ref().ok().map(|i| i.tags.clone());
        p.entry.as_ref().map(|e| e.tags.clone()).or_else(info).unwrap_or_default()
    }

    /// Tag `name` on everything «Свойства» are about.
    pub fn add_props_tag(&mut self, name: &str) {
        if let Some(paths) = self.props.as_ref().map(|p| p.paths.clone()) {
            self.tag_paths(&paths, name);
        }
    }

    /// Tag `name` off everything «Свойства» are about (a chip's ✕).
    pub fn remove_props_tag(&mut self, name: &str) {
        let Some(paths) = self.props.as_ref().map(|p| p.paths.clone()) else { return };
        let rest: Vec<String> = self.props_tags().into_iter().filter(|t| !same(t, name)).collect();
        if paths.len() == 1 {
            self.set_tags(paths, rest);
        } else {
            self.untag_paths(paths, name);
        }
    }

    /// ⌫ in the empty field: the last tag comes off.
    pub(super) fn untag_last(&mut self) {
        if let Some(last) = self.props_tags().last().cloned() {
            self.remove_props_tag(&last);
        }
    }

    /// The tags of «Свойства» follow a change made on the disk.
    pub(super) fn props_retagged(&mut self, changed: &[(std::path::PathBuf, Vec<String>, Vec<String>)]) {
        let Some(p) = self.props.as_mut() else { return };
        let first = p.paths.first().cloned();
        for (_, _, after) in changed.iter().filter(|(path, _, _)| Some(path) == first.as_ref()) {
            if let Some(e) = p.entry.as_mut() {
                e.tags = after.clone();
            }
            if let Some(Ok(i)) = p.info.as_mut() {
                i.tags = after.clone();
            }
        }
    }
}
