// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Instances of one kind for a frame, in a storage buffer that grows to the
//! most a frame has needed and is written again each frame drawn.

use bytemuck::Pod;
use wgpu::{BindGroup, BindGroupLayout, Buffer, Device, Queue};

pub(crate) struct Batch<T> {
    pub items: Vec<T>,
    buffer: Option<Buffer>,
    group: Option<BindGroup>,
    label: &'static str,
}

/// The fewest instances a buffer is made for: a frame of the shell draws a
/// few hundred, so it rarely grows past its first size.
const FIRST: usize = 256;

impl<T: Pod> Batch<T> {
    pub fn new(label: &'static str) -> Self {
        Self { items: Vec::new(), buffer: None, group: None, label }
    }

    /// Index of `item` among this frame's instances.
    pub fn push(&mut self, item: T) -> u32 {
        self.items.push(item);
        (self.items.len() - 1) as u32
    }

    /// The instances onto the GPU, and the bind group that reads them with
    /// `globals`. The buffer is made again only when they outgrow it (by
    /// doubling); it never shrinks, as a frame as big may come again.
    pub fn upload(&mut self, device: &Device, queue: &Queue, layout: &BindGroupLayout, globals: &Buffer) -> Option<&BindGroup> {
        if self.items.is_empty() {
            return None;
        }
        let size = std::mem::size_of_val(self.items.as_slice()) as u64;
        if self.buffer.as_ref().is_none_or(|b| b.size() < size) {
            let cap = self.items.len().next_power_of_two().max(FIRST) * std::mem::size_of::<T>();
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(self.label),
                size: cap as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(self.label),
                layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: buffer.as_entire_binding() },
                ],
            }));
            self.buffer = Some(buffer);
        }
        queue.write_buffer(self.buffer.as_ref()?, 0, bytemuck::cast_slice(&self.items));
        self.group.as_ref()
    }

    pub fn group(&self) -> Option<&BindGroup> {
        self.group.as_ref()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }
}
