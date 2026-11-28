// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Textures made from pixels on the CPU (pictures, text, icons, the orb,
//! wallpaper miniatures), kept by key within a budget of bytes and an age
//! in frames: what the current frame draws always stays, the rest goes
//! oldest first once over the budget, and anything no frame drew for a
//! while goes anyway. What the GPU would not take is remembered, so it is
//! not tried again every frame.

use std::collections::HashMap;
use std::hash::Hash;
use wgpu::{BindGroup, Device, Queue, Texture};

/// A texture with the bind group that samples it.
#[derive(Clone)]
pub(crate) struct Tex {
    pub texture: Texture,
    pub group: BindGroup,
    pub size: (u32, u32),
}

struct Entry<V> {
    value: V,
    bytes: usize,
    used: u64,
}

/// What is kept of each key: a texture, or `None` when the GPU would not
/// take it (`V` is `Option<Tex>`), or more (text: whether it is white glyphs).
pub(crate) struct Textures<K, V = Option<Tex>> {
    map: HashMap<K, Entry<V>>,
    bytes: usize,
    budget: usize,
    max_age: u64,
    frame: u64,
}

impl<K: Hash + Eq + Clone, V: Clone> Textures<K, V> {
    /// Keeps up to `budget` bytes besides the current frame's, and nothing
    /// no frame drew for `max_age` frames.
    pub fn new(budget: usize, max_age: u64) -> Self {
        Self { map: HashMap::new(), bytes: 0, budget, max_age, frame: 0 }
    }

    /// What is kept of `key`, marked as drawn this frame; `None` when nothing is.
    pub fn get<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: std::borrow::Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let frame = self.frame;
        self.map.get_mut(key).map(|e| {
            e.used = frame;
            e.value.clone()
        })
    }

    /// Keep `value` as `key`, costing `bytes`.
    pub fn insert(&mut self, key: K, value: V, bytes: usize) {
        let entry = Entry { value, bytes, used: self.frame };
        self.bytes += bytes;
        if let Some(old) = self.map.insert(key, entry) {
            self.bytes -= old.bytes;
        }
    }

    /// Call once per frame drawn: the old and the over-budget go.
    pub fn end_frame(&mut self) {
        let frame = self.frame;
        let max_age = self.max_age;
        let mut freed = 0;
        self.map.retain(|_, e| {
            let keep = frame - e.used < max_age;
            if !keep {
                freed += e.bytes;
            }
            keep
        });
        self.bytes -= freed;
        if self.bytes > self.budget {
            let mut old: Vec<(u64, K)> = self.map.iter().filter(|(_, e)| e.used < frame).map(|(k, e)| (e.used, k.clone())).collect();
            old.sort_unstable_by_key(|(used, _)| *used);
            for (_, k) in old {
                if self.bytes <= self.budget {
                    break;
                }
                if let Some(e) = self.map.remove(&k) {
                    self.bytes -= e.bytes;
                }
            }
        }
        self.frame += 1;
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }
}

/// A texture of `size` holding `rgba` (premultiplied, rows packed), for
/// sampling; `None` when it is bigger than the GPU takes.
pub(crate) fn upload(device: &Device, queue: &Queue, pipelines: &crate::gpu::Pipelines, rgba: &[u8], size: (u32, u32), label: &str) -> Option<Tex> {
    let max = device.limits().max_texture_dimension_2d;
    if size.0 == 0 || size.1 == 0 || size.0 > max || size.1 > max || rgba.len() < (size.0 * size.1 * 4) as usize {
        tracing::warn!(w = size.0, h = size.1, max, label, "a picture the GPU does not take: not drawn");
        return None;
    }
    let extent = wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &rgba[..(size.0 * size.1 * 4) as usize],
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.0 * 4), rows_per_image: Some(size.1) },
        extent,
    );
    let view = texture.create_view(&Default::default());
    let group = pipelines.texture_group(device, &view);
    Some(Tex { texture, group, size })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cache's bookkeeping without a GPU: entries that failed cost bytes too.
    #[test]
    fn the_old_and_the_over_budget_go_but_not_this_frame() {
        let mut t: Textures<u32> = Textures::new(100, 3);
        t.insert(1, None, 60);
        t.end_frame();
        t.insert(2, None, 60);
        assert_eq!(t.bytes(), 120);
        t.end_frame();
        assert_eq!((t.len(), t.bytes()), (1, 60), "over budget: the older one goes");
        assert!(t.get(&2).is_some());
        for _ in 0..4 {
            t.end_frame();
        }
        assert!(t.get(&2).is_none(), "drawn by no frame for a while: gone");
        assert_eq!(t.bytes(), 0);
    }
}
