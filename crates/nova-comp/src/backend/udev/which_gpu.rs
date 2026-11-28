// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which GPU of the seat draws, and which only show its frames. The one
//! that draws is the one the firmware showed its screen on (`boot_vga`: on
//! a laptop the thrifty built-in one), unless nothing is connected to it and
//! another has a monitor (#996) — that one draws itself, as before. Every
//! other GPU with connectors shows the frames of the one that draws on its
//! monitors (docs/adr/0005-second-gpu.md); before, they stayed dark (#1626).

//!
//! A test display of the kernel (`vkms`) is no GPU of the seat's: checks
//! open theirs by name (`--drm`), and the session on the monitor takes
//! none in, at start or plugged later — one left loaded by a check lit
//! as an unseen 1024×768 monitor beside the user's, and the pointer and
//! windows wandered off onto it (15.11).

use std::path::{Path, PathBuf};

/// DRM drivers of the kernel's test displays (`vkms`, `faux_driver` in
/// sysfs since 6.15 for the module's own device).
const TEST_DISPLAYS: [&str; 2] = ["vkms", "faux_driver"];

/// Whether the card at `node` (`/dev/dri/card0`) is a test display, by the
/// driver bound to it in sysfs.
pub(super) fn is_test_display(node: &Path) -> bool {
    test_display_in(Path::new("/sys/class/drm"), node)
}

fn test_display_in(sys: &Path, node: &Path) -> bool {
    let Some(card) = node.file_name() else { return false };
    let Ok(link) = std::fs::read_link(sys.join(card).join("device/driver")) else { return false };
    link.file_name().and_then(|d| d.to_str()).is_some_and(|d| TEST_DISPLAYS.contains(&d))
}

/// The seat's GPUs without the test displays among them ([`is_test_display`]).
pub(super) fn seat_gpus(all: Vec<PathBuf>, test_display: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    all.into_iter()
        .filter(|gpu| {
            let test = test_display(gpu);
            if test {
                tracing::info!(gpu = %gpu.display(), "a test display (vkms) is not taken in: checks open it by name");
            }
            !test
        })
        .collect()
}

/// The GPU that draws: `primary` (else the first of `all`) when it has a
/// monitor connected or no GPU has one; else the first that has.
pub(super) fn choose(primary: Option<PathBuf>, all: Vec<PathBuf>, monitors: impl Fn(&Path) -> usize) -> Option<PathBuf> {
    let first = primary.or_else(|| all.first().cloned())?;
    let chosen = match monitors(&first) {
        0 => all.iter().find(|gpu| **gpu != first && monitors(gpu) > 0).cloned(),
        _ => None,
    };
    if let Some(gpu) = &chosen {
        tracing::info!(gpu = %gpu.display(), instead_of = %first.display(), "the GPU with a monitor connected is opened, not the one without");
    }
    Some(chosen.unwrap_or(first))
}

/// The GPUs of `all` besides `drawing` that have connectors a monitor can be
/// plugged into: they show `drawing`'s frames. A render-only GPU (a laptop's
/// dGPU with no outputs wired) is left alone.
pub(super) fn showing(all: &[PathBuf], drawing: &Path, connectors: impl Fn(&Path) -> usize) -> Vec<PathBuf> {
    all.iter().filter(|gpu| gpu.as_path() != drawing && connectors(gpu) > 0).cloned().collect()
}

/// How many monitors are connected to the GPU at `node` (`/dev/dri/card1`),
/// by the kernel's connectors in sysfs; 0 when that cannot be read.
pub(super) fn monitors(node: &Path) -> usize {
    monitors_in(Path::new("/sys/class/drm"), node)
}

/// How many connectors a monitor can be plugged into the GPU at `node` has
/// (writeback ones are a way to read the screen back, not a monitor's).
pub(super) fn connectors(node: &Path) -> usize {
    connectors_in(Path::new("/sys/class/drm"), node)
}

fn connectors_in(sys: &Path, node: &Path) -> usize {
    entries_in(sys, node, |name, _| !name.contains("-Writeback-"))
}

fn monitors_in(sys: &Path, node: &Path) -> usize {
    entries_in(sys, node, |_, path| std::fs::read_to_string(path.join("status")).is_ok_and(|s| s.trim() == "connected"))
}

fn entries_in(sys: &Path, node: &Path, keep: impl Fn(&str, &Path) -> bool) -> usize {
    let Some(card) = node.file_name().and_then(|n| n.to_str()) else { return 0 };
    let prefix = format!("{card}-");
    let Ok(entries) = std::fs::read_dir(sys) else { return 0 };
    entries
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(&prefix) && keep(n, &e.path())))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_display_is_no_gpu_of_the_seat() {
        let dir = std::env::temp_dir().join(format!("nova-test-display-{}", std::process::id()));
        let bind = |card: &str, driver: &str| {
            std::fs::create_dir_all(dir.join(card).join("device")).unwrap();
            std::os::unix::fs::symlink(format!("/sys/bus/x/drivers/{driver}"), dir.join(card).join("device/driver")).unwrap();
        };
        bind("card0", "faux_driver");
        bind("card1", "amdgpu");
        bind("card2", "vkms");
        let at = |card: &str| PathBuf::from(format!("/dev/dri/{card}"));
        assert!(test_display_in(&dir, &at("card0")));
        assert!(!test_display_in(&dir, &at("card1")));
        assert!(test_display_in(&dir, &at("card2")));
        assert!(!test_display_in(&dir, &at("card9")), "unreadable: taken as a GPU");
        let all = vec![at("card0"), at("card1"), at("card2")];
        assert_eq!(seat_gpus(all, |g| test_display_in(&dir, g)), vec![at("card1")]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn gpus() -> (PathBuf, PathBuf) {
        (PathBuf::from("/dev/dri/card0"), PathBuf::from("/dev/dri/card1"))
    }

    /// #996: a monitor on the other GPU only is lit; in every other case
    /// the choice is what it was.
    #[test]
    fn the_gpu_with_a_monitor_is_opened_when_the_primary_has_none() {
        let (boot, other) = gpus();
        let all = vec![boot.clone(), other.clone()];
        let on = |with: &'static [&'static str]| move |gpu: &Path| with.iter().filter(|w| Path::new(w) == gpu).count();
        assert_eq!(choose(Some(boot.clone()), all.clone(), on(&["/dev/dri/card1"])), Some(other.clone()));
        assert_eq!(choose(Some(boot.clone()), all.clone(), on(&["/dev/dri/card0", "/dev/dri/card1"])), Some(boot.clone()), "both: the primary");
        assert_eq!(choose(Some(boot.clone()), all.clone(), on(&[])), Some(boot.clone()), "none yet: the primary waits for one");
        assert_eq!(choose(Some(other.clone()), all.clone(), on(&["/dev/dri/card1"])), Some(other.clone()));
        assert_eq!(choose(None, all.clone(), on(&[])), Some(boot), "no boot GPU: the first");
        assert_eq!(choose(None, Vec::new(), on(&[])), None);
    }

    #[test]
    fn every_other_gpu_with_connectors_shows_the_frames() {
        let (boot, other) = gpus();
        let third = PathBuf::from("/dev/dri/card2");
        let all = vec![boot.clone(), other.clone(), third.clone()];
        let wired = |gpu: &Path| usize::from(gpu != third.as_path());
        assert_eq!(showing(&all, &boot, wired), vec![other.clone()], "card2 has no outputs: left alone");
        assert_eq!(showing(&all, &other, wired), vec![boot.clone()]);
        assert_eq!(showing(std::slice::from_ref(&boot), &boot, wired), Vec::<PathBuf>::new());
    }

    #[test]
    fn connected_connectors_of_the_card_are_counted() {
        let dir = std::env::temp_dir().join(format!("nova-which-gpu-{}", std::process::id()));
        let put = |name: &str, status: &str| {
            std::fs::create_dir_all(dir.join(name)).unwrap();
            std::fs::write(dir.join(name).join("status"), status).unwrap();
        };
        put("card1-DP-1", "connected\n");
        put("card1-DP-2", "disconnected\n");
        put("card1-HDMI-A-1", "connected\n");
        put("card10-DP-1", "connected\n");
        std::fs::create_dir_all(dir.join("card1")).unwrap();
        let (boot, other) = gpus();
        assert_eq!((monitors_in(&dir, &other), monitors_in(&dir, &boot)), (2, 0));
        put("card1-Writeback-1", "unknown\n");
        assert_eq!(connectors_in(&dir, &other), 3, "a writeback connector is no monitor's");
        assert_eq!(monitors_in(&dir.join("absent"), &other), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
