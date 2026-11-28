// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Per-draw identity, separate from a run's shared raster and effect texture.
//! Smithay sees full run bounds through Scissor, so clip changes need identity
//! of their own even when geometry, text and sigma all stay the same.

use nova_anim::RectF;
use smithay::backend::renderer::element::Id;
use std::collections::HashMap;

#[derive(Hash, PartialEq, Eq)]
struct Key {
    source: Id,
    slot: usize,
    clip: Option<[u32; 4]>,
    alpha: u32,
}

#[derive(Default)]
pub(super) struct Instances {
    // Only draws of the preceding/current frame: no historical states,
    // count limit or clock. Memory follows the actual frame's span count.
    previous: HashMap<Key, Id>,
    current: HashMap<Key, Id>,
}

impl Instances {
    pub fn id(&mut self, source: Id, slot: usize, clip: Option<RectF>, alpha: f32) -> Id {
        let key = Key { source, slot, clip: clip.map(|r| [r.x, r.y, r.w, r.h].map(f32::to_bits)), alpha: alpha.to_bits() };
        if let Some(id) = self.current.get(&key) { return id.clone() }
        let id = self.previous.remove(&key).unwrap_or_else(Id::new);
        self.current.insert(key, id.clone());
        id
    }

    pub fn end_frame(&mut self) { self.previous = std::mem::take(&mut self.current); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_run_draws_keep_independent_clip_opacity_and_slot_identities() {
        let mut instances = Instances::default();
        let run = Id::new();
        let clip = Some(RectF::new(0.0, 0.0, 50.0, 20.0));
        let a = instances.id(run.clone(), 0, clip, 1.0);
        let b = instances.id(run.clone(), 1, clip, 1.0);
        assert_ne!(a, b);
        assert_ne!(a, instances.id(run.clone(), 0, clip, 0.5));
        assert_ne!(a, instances.id(run.clone(), 0, None, 1.0));
        instances.end_frame();
        assert_eq!(a, instances.id(run.clone(), 0, clip, 1.0));
        assert_eq!(b, instances.id(run, 1, clip, 1.0));
        instances.end_frame();
        instances.end_frame();
        assert!(instances.previous.is_empty());
    }
}
