// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The toast over the dock, drawn by the client: the server says that a
//! toast came and what it says; the client slides it in, keeps it its
//! while and lets it go on its own clock (`nova_shell_live::Toast`), as
//! the compositor does.

use nova_anim::RectF;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToastModel {
    /// Grows by one per toast the server showed: a new one slides in
    /// from where the one before it is, the same one does not again.
    pub serial: u64,
    pub text: String,
    /// The part of the screen the shell is laid out in (logical points of the screen).
    pub zone: RectF,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::local::{Draws, Model, Part, Slot};
    use crate::wire;

    #[test]
    fn a_toast_goes_as_its_slot_and_its_model() {
        let model = Model::Toast(ToastModel { serial: 3, text: "Редактор: появится в следующих версиях".into(), zone: RectF::new(0.0, 0.0, 1280.0, 800.0) });
        assert_eq!(model.part(), Part::Toast);
        let back: Model = wire::decode(&wire::encode(&model).unwrap()).unwrap();
        assert_eq!(back, model);
        let slot = Slot { part: Part::Toast, at: 12 };
        assert_eq!(wire::decode::<Slot>(&wire::encode(&slot).unwrap()).unwrap(), slot);
        assert!(Draws::ALL.asks(Part::Toast) && !Draws::default().asks(Part::Toast));
    }
}
