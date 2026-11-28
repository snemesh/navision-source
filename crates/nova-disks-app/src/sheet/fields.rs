// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a sheet with text fields offers the window: which field has the
//! keyboard, the field itself, Tab between fields. The format form and the
//! size sheet both implement it, so clicks, keys and dictation reach
//! whichever sheet is open the same way.

use super::FieldId;
use nova_edit::Field;

pub trait Fields {
    /// The field with the keyboard.
    fn focus(&self) -> FieldId;
    fn set_focus(&mut self, id: FieldId);
    /// A field to edit (editing clears its «wrong» mark).
    fn field_mut(&mut self, id: FieldId) -> &mut Field;
    /// Tab: the next field (Shift: the one before).
    fn tab(&mut self, back: bool);
}

impl Fields for super::Form {
    fn focus(&self) -> FieldId {
        self.focus
    }
    fn set_focus(&mut self, id: FieldId) {
        self.focus = id;
    }
    fn field_mut(&mut self, id: FieldId) -> &mut Field {
        super::Form::field_mut(self, id)
    }
    fn tab(&mut self, back: bool) {
        super::Form::tab(self, back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;

    #[test]
    fn the_form_through_the_trait() {
        let s = server();
        let mut f = super::super::Form::partition(&s, &s.drives[3]);
        f.set_encrypt(true);
        let dynf: &mut dyn Fields = &mut f;
        assert_eq!(dynf.focus(), FieldId::Pass);
        dynf.tab(false);
        assert_eq!(dynf.focus(), FieldId::Name);
        dynf.field_mut(FieldId::Name).select_all();
        dynf.field_mut(FieldId::Name).type_text("X");
        assert_eq!(f.name.text(), "X");
    }
}
