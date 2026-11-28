// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who asks: the program behind a request (polkitd passes its pid as the
//! `polkit.subject-pid` detail), named the way the dock names NovaOS's
//! own apps, with the verb's number («Диски» хотят, «Помощник» хочет).

/// The program a request comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asker {
    pub name: String,
    /// The name is plural in Russian: «Диски» хотят.
    pub plural: bool,
}

impl Asker {
    /// «хочет» or «хотят».
    pub fn wants(&self) -> &'static str {
        if self.plural {
            "хотят"
        } else {
            "хочет"
        }
    }
}

/// NovaOS's programs and well-known tools by executable name.
const KNOWN: [(&str, &str, bool); 11] = [
    ("nova-disks", "Диски", true),
    ("nova-files", "Файлы", true),
    ("nova-brain", "Помощник", false),
    ("nova-comp", "NovaOS", false),
    ("nova-shot", "Разметка", false),
    ("nova-sysd", "Пункт управления", false),
    ("nova-mcp", "Помощник", false),
    ("gnome-disks", "Диски GNOME", true),
    ("nautilus", "Файлы GNOME", true),
    ("claude", "Claude Code", false),
    ("codex", "Codex", false),
];

/// The asker for an executable's file name.
pub(crate) fn by_exe(exe: &str) -> Option<Asker> {
    let exe = exe.trim();
    if exe.is_empty() {
        return None;
    }
    let (name, plural) = KNOWN.iter().find(|(e, ..)| *e == exe).map_or((exe, false), |(_, n, p)| (*n, *p));
    Some(Asker { name: name.to_owned(), plural })
}

/// The asker behind process `pid`: its executable's name, else the
/// kernel's short name for it.
pub fn by_pid(pid: u32) -> Option<Asker> {
    let proc = std::path::PathBuf::from(format!("/proc/{pid}"));
    let exe = std::fs::read_link(proc.join("exe")).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    let exe = exe.or_else(|| std::fs::read_to_string(proc.join("comm")).ok().map(|c| c.trim().to_owned()));
    // A rebuilt binary still running shows as "nova-disks (deleted)".
    exe.and_then(|e| by_exe(e.trim_end_matches(" (deleted)")))
}

/// Agents' programs, by executable name: what an agent's request names
/// when it comes through a helper of the agent's (`nova-mcp`).
const AGENTS: [&str; 3] = ["claude", "codex", "nova-brain"];

/// The agent behind process `pid`: the nearest of it and its parents (a
/// few, up to the session) that is an agent's program ([`AGENTS`]).
pub fn agent_of(pid: u32) -> Option<Asker> {
    let mut pid = pid;
    for _ in 0..8 {
        let exe = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        let name = exe.file_name()?.to_string_lossy().trim_end_matches(" (deleted)").to_owned();
        if AGENTS.contains(&name.as_str()) {
            return by_exe(&name);
        }
        pid = parent(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?;
        if pid <= 1 {
            return None;
        }
    }
    None
}

/// The parent's pid in a `/proc/PID/stat` line; the name in parentheses
/// may hold spaces and parentheses of its own.
fn parent(stat: &str) -> Option<u32> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()
}

/// The asker of a request's details (`polkit.subject-pid`).
pub(crate) fn of_details(details: &std::collections::BTreeMap<String, String>) -> Option<Asker> {
    details.get("polkit.subject-pid").and_then(|p| p.trim().parse().ok()).and_then(by_pid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn novaos_apps_have_their_dock_names() {
        let disks = by_exe("nova-disks").unwrap();
        assert_eq!((disks.name.as_str(), disks.wants()), ("Диски", "хотят"));
        let brain = by_exe("nova-brain").unwrap();
        assert_eq!((brain.name.as_str(), brain.wants()), ("Помощник", "хочет"));
    }

    #[test]
    fn a_parent_is_read_past_a_name_with_spaces_and_parentheses() {
        assert_eq!(parent("4242 (my (odd) prog) S 1717 4242 4242 0 -1"), Some(1717));
        assert_eq!(parent("garbage"), None);
    }

    #[test]
    fn this_test_has_no_agent_above_it_unless_one_runs_it() {
        // Under an agent (Claude Code running cargo) it names that agent.
        if let Some(a) = agent_of(std::process::id()) {
            assert!(["Claude Code", "Codex", "Помощник"].contains(&a.name.as_str()), "{a:?}");
        }
    }

    #[test]
    fn other_programs_go_by_their_file_name() {
        assert_eq!(by_exe("udisksctl"), Some(Asker { name: "udisksctl".into(), plural: false }));
        assert_eq!(by_exe("  "), None);
    }

    #[test]
    fn this_process_can_be_named() {
        let me = by_pid(std::process::id()).expect("our own /proc entry");
        assert!(!me.name.is_empty());
        let mut details = std::collections::BTreeMap::new();
        details.insert("polkit.subject-pid".to_string(), std::process::id().to_string());
        assert_eq!(of_details(&details), Some(me));
        details.insert("polkit.subject-pid".to_string(), "not a pid".into());
        assert_eq!(of_details(&details), None);
    }
}
