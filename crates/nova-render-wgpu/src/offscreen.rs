// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A GPU without a window, and pixels read back from a texture: what tests,
//! golden pictures and snapshots draw with. [`headless`] takes any adapter,
//! a software one (lavapipe, llvmpipe, WARP) included, so it works on a CI
//! runner; [`software`] takes only a software one, for pictures compared
//! pixel for pixel with a reference drawn on the CPU: a real GPU (RADV on
//! the build server) rounds blending and gradients its own way.

use wgpu::{Adapter, Backend, Device, DeviceType, Queue, Texture};

/// A device on the first adapter found, hardware first, then a software
/// one; `None` when the machine has neither (the caller skips). One for the
/// whole process, shared: lavapipe crashes (SIGSEGV) when tests in parallel
/// threads each make and drop their own, so without a hardware adapter this
/// is [`software`]'s device.
pub fn headless() -> Option<(Device, Queue)> {
    static ONE: std::sync::OnceLock<Option<(Device, Queue)>> = std::sync::OnceLock::new();
    ONE.get_or_init(|| hardware().or_else(|| software().inspect(|_| set_adapter(SOFTWARE.get())))).clone()
}

/// A device on a software adapter only: lavapipe (Vulkan) first, then
/// llvmpipe (GL), whatever GPU the machine has; `None` without one. For
/// pictures that must come out the same on every machine. One for the
/// whole process, as [`headless`].
pub fn software() -> Option<(Device, Queue)> {
    static ONE: std::sync::OnceLock<Option<(Device, Queue)>> = std::sync::OnceLock::new();
    ONE.get_or_init(|| {
        let adapters = pollster::block_on(instance().enumerate_adapters(wgpu::Backends::all()));
        let adapter = best_software(adapters, Adapter::get_info)?;
        let (device, queue, name) = open(&adapter)?;
        let _ = SOFTWARE.set(name);
        Some((device, queue))
    })
    .clone()
}

/// [`headless`] for a test: `None` without an adapter, and the test
/// skips, saying so. Where a GPU test must run (`CI` set, as on every CI
/// runner, or `NOVA_REQUIRE_GPU=1`) a missing adapter panics instead: a
/// test that did not run must not pass as green.
pub fn for_test() -> Option<(Device, Queue)> {
    must(headless(), "no GPU adapter, not even a software one")
}

/// [`software`] for a test, as [`for_test`]: golden pictures, whose
/// tolerance holds for a software adapter only.
pub fn software_for_test() -> Option<(Device, Queue)> {
    must(software(), "no software GPU adapter (lavapipe or llvmpipe: Mesa's mesa-vulkan-drivers or libgl1-mesa-dri)")
}

fn must(gpu: Option<(Device, Queue)>, missing: &str) -> Option<(Device, Queue)> {
    if gpu.is_none() {
        let (ci, require) = (std::env::var("CI").ok(), std::env::var("NOVA_REQUIRE_GPU").ok());
        assert!(!required(ci.as_deref(), require.as_deref()), "{missing}, and CI or NOVA_REQUIRE_GPU=1 requires one");
        eprintln!("skipped: {missing}");
    }
    gpu
}

/// Whether a GPU test may not skip: `CI` set to anything but empty,
/// `false` or `0`, or `NOVA_REQUIRE_GPU` set to `1`.
fn required(ci: Option<&str>, require: Option<&str>) -> bool {
    ci.is_some_and(|v| !matches!(v.trim(), "" | "false" | "0")) || require.is_some_and(|v| v.trim() == "1")
}

/// The software adapter among `adapters` that golden pictures want; `None`
/// when all are real GPUs. Vulkan first: CI's runner draws with lavapipe,
/// and the tolerances were measured there.
fn best_software<T>(adapters: impl IntoIterator<Item = T>, info: impl Fn(&T) -> wgpu::AdapterInfo) -> Option<T> {
    let rank = |info: wgpu::AdapterInfo| {
        (info.device_type == DeviceType::Cpu).then_some(match info.backend {
            Backend::Vulkan => 0,
            Backend::Gl => 1,
            _ => 2,
        })
    };
    adapters.into_iter().filter_map(|a| rank(info(&a)).map(|r| (r, a))).min_by_key(|(r, _)| *r).map(|(_, a)| a)
}

/// The adapter [`headless`] took, as "name (backend)": checks print it, as
/// a picture drawn by wgpu's GL backend on llvmpipe differs from one drawn
/// by Vulkan on lavapipe. `None` before [`headless`] or without an adapter.
pub fn adapter() -> Option<&'static str> {
    ADAPTER.get().map(String::as_str)
}

/// The adapter [`software`] took, as [`adapter`] says it.
pub fn software_adapter() -> Option<&'static str> {
    SOFTWARE.get().map(String::as_str)
}

static ADAPTER: std::sync::OnceLock<String> = std::sync::OnceLock::new();
static SOFTWARE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn set_adapter(name: Option<&String>) {
    if let Some(name) = name {
        let _ = ADAPTER.set(name.clone());
    }
}

fn instance() -> wgpu::Instance {
    wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::all(), ..wgpu::InstanceDescriptor::new_without_display_handle() })
}

/// A device on the adapter wgpu would choose, when that is real hardware.
fn hardware() -> Option<(Device, Queue)> {
    let adapter = pollster::block_on(instance().request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    if adapter.get_info().device_type == DeviceType::Cpu {
        return None;
    }
    let (device, queue, name) = open(&adapter)?;
    let _ = ADAPTER.set(name);
    Some((device, queue))
}

fn open(adapter: &Adapter) -> Option<(Device, Queue, String)> {
    let info = adapter.get_info();
    tracing::info!(name = %info.name, backend = ?info.backend, "nova-render-wgpu: headless adapter");
    let descriptor = wgpu::DeviceDescriptor { label: Some("nova headless"), required_limits: adapter.limits(), ..Default::default() };
    let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).ok()?;
    Some((device, queue, format!("{} ({:?})", info.name, info.backend)))
}

/// The pixels of `texture` (4 bytes each, rows packed), waiting for the GPU
/// to finish what was submitted before.
pub fn read(device: &Device, queue: &Queue, texture: &Texture) -> Vec<u8> {
    let (w, h) = (texture.width(), texture.height());
    let row = w * 4;
    // Rows of a copy into a buffer start at multiples of 256 bytes.
    let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("nova readback"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([encoder.finish()]);
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    // Blocks until the copy is done: tests and snapshots only.
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    let Ok(data) = slice.get_mapped_range() else {
        tracing::warn!("nova-render-wgpu: the readback could not be mapped");
        return Vec::new();
    };
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h as usize {
        out.extend_from_slice(&data[y * padded as usize..y * padded as usize + row as usize]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{best_software, required};
    use wgpu::{AdapterInfo, Backend, DeviceType};

    fn info(name: &str, device_type: DeviceType, backend: Backend) -> AdapterInfo {
        let mut info = AdapterInfo::new(device_type, backend);
        info.name = name.into();
        info
    }

    fn best(adapters: &[AdapterInfo]) -> Option<&str> {
        best_software(adapters, |a| (*a).clone()).map(|a| a.name.as_str())
    }

    #[test]
    fn golden_pictures_take_a_software_adapter_lavapipe_first() {
        // The build server: RADV and lavapipe on Vulkan, both again on GL.
        let adapters = [
            info("AMD Radeon (RADV)", DeviceType::IntegratedGpu, Backend::Vulkan),
            info("llvmpipe (LLVM 21)", DeviceType::Cpu, Backend::Gl),
            info("AMD Radeon", DeviceType::IntegratedGpu, Backend::Gl),
            info("llvmpipe (LLVM 21, 256 bits)", DeviceType::Cpu, Backend::Vulkan),
        ];
        assert_eq!(best(&adapters), Some("llvmpipe (LLVM 21, 256 bits)"), "lavapipe");
        assert_eq!(best(&adapters[..3]), Some("llvmpipe (LLVM 21)"), "GL's llvmpipe only without lavapipe");
        assert_eq!(best(&[adapters[0].clone(), adapters[2].clone()]), None, "a real GPU is never taken");
    }

    #[test]
    fn ci_or_the_switch_requires_a_gpu() {
        assert!(!required(None, None));
        assert!(!required(Some(""), Some("0")));
        assert!(!required(Some("false"), None));
        assert!(required(Some("true"), None), "GitHub's CI=true");
        assert!(required(Some("1"), None));
        assert!(required(None, Some("1")));
    }
}
