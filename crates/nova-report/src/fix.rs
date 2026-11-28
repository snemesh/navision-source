// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The check at login: of the graphics' facts, what is wrong with the
//! driver that `scripts/install-gpu` puts right, said as the offer the
//! compositor shows once («Починить» / «Не сейчас»), with a key that
//! changes only when the problem does, and the key the person turned down
//! last (`gpu-check.json` in NovaOS's state folder) so that one problem is
//! not asked about at every login.

use crate::facts::{Card, Facts};
use nova_settings::report::GpuOffer;
use std::path::Path;

/// The file of the offer turned down, in NovaOS's state folder.
pub const DISMISSED: &str = "gpu-check.json";

/// One thing `install-gpu` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fix {
    /// The NVIDIA card has no NVIDIA driver: `ubuntu-drivers install`.
    NvidiaDriver,
    /// The package is there, its module is not built for this kernel: DKMS.
    NvidiaModule,
    /// `nvidia-drm.modeset=1`.
    Modeset,
    /// `nomodeset` out of the boot's command line.
    Nomodeset,
    EglWayland,
    Sleep,
    /// A newer driver Ubuntu offers, by its package.
    Update(String),
    /// Mesa's packages for Intel and AMD.
    Mesa(Vec<String>),
}

impl Fix {
    /// Its part of the key.
    fn key(&self) -> String {
        match self {
            Fix::NvidiaDriver => "nvidia-driver".into(),
            Fix::NvidiaModule => "nvidia-module".into(),
            Fix::Modeset => "modeset".into(),
            Fix::Nomodeset => "nomodeset".into(),
            Fix::EglWayland => "egl-wayland".into(),
            Fix::Sleep => "sleep".into(),
            Fix::Update(p) => format!("update:{p}"),
            Fix::Mesa(p) => format!("mesa:{}", p.join(",")),
        }
    }

    /// What will be done, in a few words.
    fn words(&self) -> String {
        match self {
            Fix::NvidiaDriver => "поставлю драйвер NVIDIA".into(),
            Fix::NvidiaModule => "соберу модуль NVIDIA под это ядро".into(),
            Fix::Modeset => "включу nvidia-drm.modeset".into(),
            Fix::Nomodeset => "уберу nomodeset из загрузки".into(),
            Fix::EglWayland => "поставлю libnvidia-egl-wayland1".into(),
            Fix::Sleep => "настрою сон NVIDIA".into(),
            Fix::Update(p) => format!("обновлю драйвер до {p}"),
            Fix::Mesa(p) => format!("поставлю {}", p.join(", ")),
        }
    }
}

/// What to put right, and the problem's words for the offer's first line
/// (the worst one: what the person sees), short: the banner is 340 px wide.
pub fn fixes(f: &Facts) -> (Vec<Fix>, Option<&'static str>) {
    let mut fix = Vec::new();
    // A virtual machine's graphics are the host's: nothing to install here.
    if f.virtual_machine.is_some() {
        return (fix, None);
    }
    let software = f.drawing.as_ref().is_some_and(|d| d.software());
    let mut problem = software.then_some("рисует процессор");
    if let Some(card) = f.cards.iter().find(|c| c.nvidia()) {
        // A laptop whose built-in card draws while NVIDIA's has no driver
        // (switched off with prime-select): the screen works, the report tells.
        let hybrid_fine = f.cards.iter().any(Card::mesa) && f.drawing.is_some() && !software;
        let unbuilt = f.nvidia_module_built == Some(false) && f.nvidia_packages.as_ref().is_some_and(|p| !p.is_empty());
        match card.driver.as_deref() {
            Some("nvidia") => {
                if f.nvidia_modeset == Some(false) {
                    fix.push(Fix::Modeset);
                    problem = problem.or(Some("NVIDIA без modeset"));
                }
            }
            Some("nouveau") if !hybrid_fine => {
                fix.push(Fix::NvidiaDriver);
                problem = problem.or(Some("NVIDIA на nouveau"));
            }
            _ if !hybrid_fine => {
                fix.push(if unbuilt { Fix::NvidiaModule } else { Fix::NvidiaDriver });
                problem = problem.or(Some("нет драйвера NVIDIA"));
            }
            _ => {}
        }
    }
    if f.nomodeset {
        fix.push(Fix::Nomodeset);
        problem = problem.or(Some("загрузка с nomodeset"));
    }
    if let (Some(v), Some(offered)) = (f.nvidia_version.as_deref(), &f.nvidia_offered) {
        let major = offered.strip_prefix("nvidia-driver-").and_then(|r| r.split('-').next()?.parse::<u32>().ok());
        if crate::verdict::nvidia_old(v) && major.is_some_and(|m| m > v[0]) {
            fix.push(Fix::Update(offered.clone()));
            problem = problem.or(Some("старый драйвер NVIDIA"));
        }
    }
    if f.nvidia_egl_wayland == Some(false) {
        fix.push(Fix::EglWayland);
        problem = problem.or(Some("нет EGL для Wayland"));
    }
    if f.nvidia_sleep == Some(false) {
        fix.push(Fix::Sleep);
        problem = problem.or(Some("сон NVIDIA не настроен"));
    }
    if !f.mesa_missing.is_empty() {
        fix.push(Fix::Mesa(f.mesa_missing.clone()));
        problem = problem.or(Some("нет пакетов Mesa"));
    }
    (fix, problem)
}

/// The offer for `f`, asked unless `dismissed` is its key.
pub fn offer(f: &Facts, dismissed: Option<&str>) -> GpuOffer {
    let (fix, problem) = fixes(f);
    if fix.is_empty() {
        return GpuOffer::default();
    }
    let key = fix.iter().map(Fix::key).collect::<Vec<_>>().join("+");
    let reboot = fix.iter().any(|x| !matches!(x, Fix::EglWayland | Fix::Mesa(_)));
    GpuOffer {
        ask: dismissed != Some(key.as_str()),
        problem: problem.unwrap_or("драйвер видеокарты").to_string(),
        does: fix.iter().map(Fix::words).collect(),
        reboot,
        key,
    }
}

/// The key turned down last, from NovaOS's state folder `state`.
pub fn dismissed(state: &Path) -> Option<String> {
    let text = std::fs::read_to_string(state.join(DISMISSED)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("dismissed")?.as_str().map(str::to_string)
}

/// Remember that the offer of `key` was turned down.
pub fn dismiss(state: &Path, key: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(state)?;
    let text = serde_json::json!({ "dismissed": key }).to_string();
    nova_paths::file::write_atomic(&state.join(DISMISSED), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Drawing;

    fn card(vendor: &str, driver: Option<&str>) -> Card {
        Card { name: "01:00.0".into(), vendor: vendor.into(), model: "card".into(), driver: driver.map(Into::into), ..Default::default() }
    }

    fn llvmpipe() -> Option<Drawing> {
        Some(Drawing { driver: "simpledrm".into(), renderer: "llvmpipe (LLVM 20)".into(), ..Default::default() })
    }

    fn radeon() -> Option<Drawing> {
        Some(Drawing { driver: "amdgpu".into(), renderer: "AMD Radeon 780M (radeonsi, gfx1103, LLVM 20)".into(), ..Default::default() })
    }

    /// A working NVIDIA card as Ubuntu 26.04's packages leave it.
    fn nvidia_fine() -> Facts {
        Facts {
            cards: vec![card("0x10de", Some("nvidia"))],
            nvidia_modeset: Some(true),
            nvidia_version: Some(vec![580, 95, 5]),
            nvidia_egl_wayland: Some(true),
            nvidia_sleep: Some(true),
            drawing: Some(Drawing { driver: "nvidia-drm".into(), renderer: "NVIDIA GeForce RTX 4070/PCIe/SSE2".into(), ..Default::default() }),
            ..Default::default()
        }
    }

    fn keys(f: &Facts) -> String {
        offer(f, None).key
    }

    #[test]
    fn each_problem_is_offered_its_fix() {
        let nouveau = Facts { cards: vec![card("0x10de", Some("nouveau"))], ..Default::default() };
        assert_eq!(keys(&nouveau), "nvidia-driver");
        let o = offer(&nouveau, None);
        assert!(o.ask && o.reboot && o.problem.contains("nouveau"), "{o:?}");
        let none = Facts { cards: vec![card("0x10de", None)], drawing: llvmpipe(), ..Default::default() };
        assert_eq!(keys(&none), "nvidia-driver");
        assert_eq!(offer(&none, None).problem, "рисует процессор", "what the person sees comes first");
        let unbuilt = Facts { cards: vec![card("0x10de", None)], nvidia_packages: Some(vec!["nvidia-driver-580 580".into()]),
            nvidia_module_built: Some(false), ..Default::default() };
        assert_eq!(keys(&unbuilt), "nvidia-module", "a kernel update left the module behind");
        assert_eq!(keys(&Facts { nvidia_modeset: Some(false), ..nvidia_fine() }), "modeset");
        assert_eq!(keys(&Facts { nomodeset: true, cards: vec![card("0x1002", Some("simpledrm"))], drawing: llvmpipe(), ..Default::default() }), "nomodeset");
        let egl = offer(&Facts { nvidia_egl_wayland: Some(false), ..nvidia_fine() }, None);
        assert_eq!((egl.key.as_str(), egl.reboot), ("egl-wayland", false), "a library needs no reboot");
        assert_eq!(keys(&Facts { nvidia_sleep: Some(false), ..nvidia_fine() }), "sleep");
        let mesa = Facts { cards: vec![card("0x8086", Some("i915"))], mesa_missing: vec!["libgbm1".into()], ..Default::default() };
        assert_eq!(keys(&mesa), "mesa:libgbm1");
    }

    #[test]
    fn an_old_driver_only_when_ubuntu_offers_a_newer_one() {
        let old = Facts { nvidia_version: Some(vec![535, 183, 1]), ..nvidia_fine() };
        assert_eq!(keys(&old), "", "nothing newer known: the report says it, no offer");
        let newer = Facts { nvidia_offered: Some("nvidia-driver-580".into()), ..old.clone() };
        assert_eq!(keys(&newer), "update:nvidia-driver-580");
        let same = Facts { nvidia_offered: Some("nvidia-driver-535".into()), ..old };
        assert_eq!(keys(&same), "");
        let new_enough = Facts { nvidia_version: Some(vec![560, 35, 3]), nvidia_offered: Some("nvidia-driver-580".into()), ..nvidia_fine() };
        assert_eq!(keys(&new_enough), "", "560.35.03 has all NovaOS needs");
    }

    #[test]
    fn a_machine_in_order_is_quiet() {
        assert_eq!(offer(&nvidia_fine(), None), GpuOffer::default());
        let amd = Facts { cards: vec![card("0x1002", Some("amdgpu"))], drawing: radeon(), ..Default::default() };
        assert_eq!(offer(&amd, None), GpuOffer::default(), "this build server");
        let vm = Facts { virtual_machine: Some("kvm".into()), cards: vec![card("0x1af4", Some("virtio-pci"))], drawing: llvmpipe(), ..Default::default() };
        assert_eq!(offer(&vm, None), GpuOffer::default(), "a virtual machine's graphics are the host's");
        let laptop = Facts { cards: vec![card("0x8086", Some("i915")), card("0x10de", None)],
            drawing: Some(Drawing { driver: "i915".into(), renderer: "Mesa Intel(R) Graphics (ADL GT2)".into(), ..Default::default() }), ..Default::default() };
        assert_eq!(offer(&laptop, None), GpuOffer::default(), "prime-select intel: the built-in card draws, the report tells");
        let cpu_laptop = Facts { drawing: llvmpipe(), ..laptop };
        assert_eq!(keys(&cpu_laptop), "nvidia-driver", "the same laptop drawing on the CPU");
    }

    #[test]
    fn a_problem_turned_down_is_not_asked_again_until_it_changes() {
        let f = Facts { cards: vec![card("0x10de", Some("nouveau"))], ..Default::default() };
        let dir = std::env::temp_dir().join(format!("nova-report-dismiss-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(dismissed(&dir), None);
        dismiss(&dir, &offer(&f, None).key).expect("written");
        let asked = |f: &Facts| offer(f, dismissed(&dir).as_deref()).ask;
        assert!(!asked(&f), "turned down: not asked again");
        let more = Facts { nomodeset: true, ..f };
        assert!(asked(&more), "another problem came: asked");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
