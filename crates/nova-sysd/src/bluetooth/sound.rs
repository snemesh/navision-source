// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether PipeWire can carry sound to Bluetooth: its BlueZ plugin
//! (`spa-0.2/bluez5`) is installed. Without it BlueZ connects headphones,
//! but no audio profile comes up and nothing plays (`nova_system::bluetooth::SOUND_PACKAGE`).

use std::path::{Path, PathBuf};

/// PipeWire's plugin folders: `SPA_PLUGIN_DIR` (a list, as PipeWire reads
/// it), else where distributions put them.
fn plugin_dirs() -> Vec<PathBuf> {
    if let Some(dirs) = std::env::var_os("SPA_PLUGIN_DIR") {
        return std::env::split_paths(&dirs).collect();
    }
    let mut dirs = Vec::new();
    for lib in ["/usr/lib", "/usr/lib64", "/usr/local/lib"] {
        dirs.push(Path::new(lib).join("spa-0.2"));
        // Debian and Ubuntu: /usr/lib/<multiarch>/spa-0.2.
        if let Ok(arches) = std::fs::read_dir(lib) {
            dirs.extend(arches.flatten().map(|e| e.path().join("spa-0.2")));
        }
    }
    dirs
}

/// PipeWire is installed but cannot reach Bluetooth. No PipeWire at all is
/// not this: then no sound works, which «Звук» tells.
pub fn plugin_missing() -> bool {
    missing(&plugin_dirs())
}

fn missing(dirs: &[PathBuf]) -> bool {
    let pipewire: Vec<&PathBuf> = dirs.iter().filter(|d| d.is_dir()).collect();
    !pipewire.is_empty() && !pipewire.iter().any(|d| d.join("bluez5/libspa-bluez5.so").is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_only_where_pipewire_is_but_its_bluetooth_plugin_is_not() {
        let root = std::env::temp_dir().join(format!("nova-spa-{}", std::process::id()));
        let spa = root.join("x86_64-linux-gnu/spa-0.2");
        std::fs::create_dir_all(spa.join("audioconvert")).unwrap();
        let none = root.join("nowhere/spa-0.2");
        assert!(!missing(std::slice::from_ref(&none)), "no PipeWire: not this warning");
        assert!(missing(&[none.clone(), spa.clone()]), "PipeWire without bluez5");
        std::fs::create_dir_all(spa.join("bluez5")).unwrap();
        std::fs::write(spa.join("bluez5/libspa-bluez5.so"), b"").unwrap();
        assert!(!missing(&[none, spa]), "the plugin is there");
        std::fs::remove_dir_all(root).unwrap();
    }
}
