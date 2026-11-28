// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pure startup hook: startup carries effective settings/revision, never audit or built-in text.
use super::{Revision, Scope, Settings, Snapshot};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct Startup {
    pub effective: Settings,
    pub saved: Revision,
    /// Skill folders of the Dispatcher alone ([`skills_dir`]): never given to the scope's tasks.
    pub dispatcher_roots: Vec<PathBuf>,
}

/// The folder of skills a scope's Dispatcher alone gets: `$XDG_DATA_HOME/nova/dispatcher/<scope>/skills`.
/// `skill_roots` of the settings go to every agent of the scope; this folder only to its Dispatcher.
pub fn skills_dir(scope: &Scope) -> PathBuf {
    let key = match scope {
        Scope::Defaults => "defaults".to_string(),
        Scope::System => "system".to_string(),
        // An id is one folder's name: anything that could step out of it is replaced.
        Scope::Project { id } => {
            let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') { c } else { '_' }).collect();
            format!("project-{safe}")
        }
    };
    nova_paths::xdg::data_home().join("nova").join("dispatcher").join(key).join("skills")
}

impl Snapshot {
    pub fn startup(&self) -> Startup {
        let scope = &self.record.scope;
        // A project that inherits the defaults inherits their Dispatcher's own skills too.
        let mut dispatcher_roots = Vec::new();
        if matches!(scope, Scope::Project { .. }) && self.record.settings.inherit_defaults {
            dispatcher_roots.push(skills_dir(&Scope::Defaults));
        }
        dispatcher_roots.push(skills_dir(scope));
        Startup { effective: self.effective.clone(), saved: self.saved.clone(), dispatcher_roots }
    }

    pub fn configure(&self, config: &mut crate::Config, dispatcher: bool) -> Revision {
        self.startup().configure(config, dispatcher)
    }
}

impl Startup {
    /// Call after ordinary/project configuration; acknowledge only after launch succeeds.
    pub fn configure(&self, config: &mut crate::Config, dispatcher: bool) -> Revision {
        for root in &self.effective.skill_roots {
            let path = PathBuf::from(root);
            if !config.skills.roots.contains(&path) { config.skills.roots.push(path); }
        }
        // A Dispatcher's secretary is the voice the person hears for it («Разговор»): it speaks with the Dispatcher's soul
        // (#1821), and gets nothing else of the Dispatcher's own (skills, additions, built-in text).
        if !dispatcher && config.env.iter().any(|(k, v)| k == crate::wire::SECRETARY_VAR && v == "1") {
            config.manner = crate::soul::words(&self.effective.soul_in_force(), seed(config));
        }
        if dispatcher {
            for root in &self.dispatcher_roots {
                if !config.skills.roots.contains(root) { config.skills.roots.push(root.clone()); }
            }
            let additions = [&self.effective.instructions, &self.effective.manager_additions];
            let mut text = config.instructions.take().unwrap_or_default();
            for addition in additions.into_iter().filter(|s| !s.trim().is_empty()) {
                if !text.is_empty() { text.push_str("\n\n"); }
                text.push_str(addition);
            }
            // The soul apart from the rest: the one who writes the Dispatcher's rules (nova-agentd's `Dispatch::give`)
            // puts it right after them and leaves their own style out — the chosen character is the one source of style.
            config.manner = crate::soul::words(&self.effective.soul_in_force(), seed(config));
            // Laid over the built-in text by whoever writes it (nova-agentd's `Dispatch::give`), never over the additions.
            config.built_in = (*self.effective.built_in).clone();
            config.instructions = Some(text);
        }
        self.saved.clone()
    }

    /// The quick voice's block of this Dispatcher's soul; `None` when the soul is off.
    pub fn quick_manner(&self) -> Option<String> { crate::soul::quick_words(&self.effective.soul_in_force()) }
}

/// Another launch, other examples: the clock turns where the lists start. A CLI that keeps its thread's first
/// instructions hears this text once per thread and only what changed later ([`crate::renew`]): its examples stay put,
/// by its folder, so that a launch that goes on finds nothing changed where the person changed nothing.
fn seed(config: &crate::Config) -> u64 {
    if crate::providers::get(config.provider).is_some_and(|a| !a.renews_instructions()) {
        // FNV-1a: the same number from build to build (std's hasher promises none).
        use std::os::unix::ffi::OsStrExt;
        return config.cwd.as_os_str().as_bytes().iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    }
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 60)
}

