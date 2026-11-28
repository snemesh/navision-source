// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Answering the agent from the keyboard, and what the answer risks: the
//! approval that waits first, ⏎ and Esc for it, how dangerous what it asks
//! is ([`risk`]), and the user's last message to send again after a turn
//! failed ([`BrainApp::last_said`]).
//!
//! ⏎ allows only what can be undone or touches the user's own files: a
//! command that wipes data or runs as root needs a click on «Разрешить»,
//! never a reflex Enter.

use crate::words::chat as w;
use crate::{cmdline, Approval, BrainApp, Decision, Event, Item, Tool};

/// How much is at stake if the agent does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Risk {
    /// Reads, searches, edits of the user's files.
    Low,
    /// Runs as root (sudo): the whole system is in reach.
    Root,
    /// Wipes, formats, deletes recursively, powers off: hard to undo.
    Danger,
}

impl Risk {
    /// Whether ⏎ may allow it: a mistake here costs little.
    pub fn enter_allows(self) -> bool {
        self == Risk::Low
    }
}

/// Programs that wipe disks: run at all, they are [`Risk::Danger`].
const WIPE: [&str; 7] = ["mkfs", "wipefs", "parted", "fdisk", "sgdisk", "dd", "shred"];
/// Programs that power the computer off.
const POWER: [&str; 4] = ["shutdown", "reboot", "poweroff", "halt"];

/// How risky `tool` is and, when it is not [`Risk::Low`], the words that
/// say why, as the card shows them.
pub fn risk(tool: &Tool) -> (Risk, &'static str) {
    let Tool::Command { command, .. } = tool else { return (Risk::Low, "") };
    let lower = command.to_lowercase();
    let calls = cmdline::calls(&lower);
    let runs = |names: &[&str]| calls.iter().any(|(p, _)| names.iter().any(|n| p == n || p.strip_prefix(n).is_some_and(|rest| rest.starts_with('.'))));
    if runs(&WIPE) || lower.contains("> /dev/sd") || lower.contains("> /dev/nvme") {
        return (Risk::Danger, w::wipes_disk());
    }
    if runs(&POWER) {
        return (Risk::Danger, w::powers_off());
    }
    let rm_r = calls.iter().any(|(p, args)| rm_recursive(p, args));
    let removes = calls.iter().any(|(p, args)| matches!(*p, "apt" | "apt-get") && args.first().is_some_and(|a| matches!(*a, "remove" | "purge" | "autoremove")));
    if rm_r || removes {
        return (Risk::Danger, w::removes_for_good());
    }
    if cmdline::root(&lower) {
        return (Risk::Root, w::as_root());
    }
    (Risk::Low, "")
}

/// Whether program `p` with `args` deletes recursively: `rm -r` (`-rf`,
/// `-R`, `--recursive` and its short forms), run by itself or handed to
/// `xargs` or `find -exec` (`find … | xargs rm -rf`). Lower case, as
/// [`risk`] reads the line.
fn rm_recursive(p: &str, args: &[&str]) -> bool {
    let args = match p {
        "rm" => args,
        "xargs" | "find" => {
            let is_rm = |a: &str| a.rsplit('/').next() == Some("rm");
            // find runs only what follows its `-exec`: `-name rm -print` runs nothing.
            let run = |at: usize| p == "xargs" || at.checked_sub(1).is_some_and(|b| matches!(args[b], "-exec" | "-execdir" | "-ok" | "-okdir"));
            match (0..args.len()).find(|&at| is_rm(args[at]) && run(at)) {
                Some(at) => &args[at + 1..],
                None => return false,
            }
        }
        _ => return false,
    };
    args.iter().any(|a| match a.strip_prefix("--") {
        Some(long) => long.starts_with('r') && "recursive".starts_with(long),
        None => a.starts_with('-') && a.contains('r'),
    })
}

impl BrainApp {
    /// The approval waiting for an answer, the earliest asked: the one ⏎
    /// and Esc answer.
    pub fn waiting(&self) -> Option<&Approval> {
        self.transcript.iter().find_map(|e| match &e.item {
            Item::Agent { event: Event::Approval(a) } if self.waits(&a.id, e.seq) => Some(a),
            _ => None,
        })
    }

    /// ⏎ over a blank draft or Esc while the agent waits: allow (only what
    /// [`Risk::enter_allows`]) or deny. True when the key was taken.
    pub(crate) fn answer_key(&mut self, allow: bool) -> bool {
        let Some(a) = self.waiting() else { return false };
        // A question is answered by its options or the draft, not allowed.
        let question = !nova_agent::question::questions(&a.tool).is_empty();
        // A dispatcher's ask to archive goes by a click on «В архив» only (#1102).
        let archive = nova_agent::archive_ask::is(&a.id);
        // An MCP server's question acts in the user's name (a message sent): a click only.
        let asked = nova_agent::elicit::read(&a.tool).is_some();
        if allow && (!self.composer.draft.is_blank() || question || archive || asked || !risk(&a.tool).0.enter_allows()) {
            return false;
        }
        let id = a.id.clone();
        self.answer(&id, if allow { Decision::Allow } else { Decision::Deny });
        true
    }

    /// Send the user's last message again; what is being typed and its
    /// files stay for later.
    pub fn retry(&mut self) {
        let Some(text) = self.last_said().map(str::to_string) else { return };
        let (draft, files) = (std::mem::take(&mut self.composer.draft), std::mem::take(&mut self.composer.attachments));
        self.say(&text);
        (self.composer.draft, self.composer.attachments) = (draft, files);
    }

    /// What the user said last in the shown chat (a service's note is not
    /// theirs): «Повторить» sends it again.
    pub fn last_said(&self) -> Option<&str> {
        self.transcript.iter().rev().find_map(|e| match &e.item {
            Item::User { text, source: None, .. } if !text.trim().is_empty() => Some(text.as_str()),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(c: &str) -> Tool {
        Tool::Command { command: c.into(), cwd: None }
    }

    #[test]
    fn wiping_a_disk_is_danger_sudo_is_root_reading_is_low() {
        assert_eq!(risk(&cmd("sudo -A bash -c 'wipefs -a /dev/sdb && mkfs.ext4 /dev/sdb1'")), (Risk::Danger, w::wipes_disk()));
        assert_eq!(risk(&cmd("rm -rf ~/old")).0, Risk::Danger);
        assert_eq!(risk(&cmd("sudo reboot")), (Risk::Danger, w::powers_off()));
        assert_eq!(risk(&cmd("sudo apt install docker.io")), (Risk::Root, w::as_root()));
        assert_eq!(risk(&cmd("lsblk -o NAME,SIZE")).0, Risk::Low);
        assert_eq!(risk(&cmd("echo pseudosudo")).0, Risk::Low, "a word must be sudo itself");
        assert_eq!(risk(&cmd("git add . && git commit -m 'add dd notes'")).0, Risk::Low, "dd inside words is no dd");
        assert_eq!(risk(&cmd("rm -Rf build")).0, Risk::Danger);
        assert_eq!(risk(&cmd("rm build.log")).0, Risk::Low);
        assert_eq!(risk(&Tool::Read { path: "/etc/fstab".into() }).0, Risk::Low);
        assert!(Risk::Low.enter_allows() && !Risk::Root.enter_allows() && !Risk::Danger.enter_allows());
    }

    /// #2507: the card's promise holds however the command is spelled.
    #[test]
    fn root_and_recursive_removal_are_seen_in_their_other_spellings() {
        assert_eq!(risk(&cmd("DEBIAN_FRONTEND=noninteractive sudo apt-get install -y docker.io")), (Risk::Root, w::as_root()));
        for removes in [
            "rm --recursive --force ~/projects",
            "rm --rec old",
            "find ~ -name '*.log' | xargs rm -rf",
            "find . -type d -name target -exec /bin/rm -r {} +",
        ] {
            assert_eq!(risk(&cmd(removes)), (Risk::Danger, w::removes_for_good()), "{removes}");
        }
        for harmless in ["rm --force build.log", "find . -name rm -print", "ls | xargs -r rm", "find . -name '*.rs' | xargs grep -r rm", "rm --preserve-root x"] {
            assert_eq!(risk(&cmd(harmless)).0, Risk::Low, "{harmless}");
        }
    }

    #[test]
    fn enter_allows_only_the_safe_and_esc_denies_and_retry_finds_the_users_words() {
        use crate::{Autonomy, Entry, Key, Mods, NewChat, Provider};
        let chat = NewChat { provider: Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut app = BrainApp::new("/nonexistent/nova-brain-approve-test.sock".into(), chat, std::sync::Arc::new(|| {}));
        app.current = Some(1);
        let ask = |id: &str, tool| Entry { seq: 0, at: 0, item: Item::Agent { event: Event::Approval(Approval { id: id.into(), tool, reason: None }) } };
        app.transcript.push(Entry { seq: 0, at: 0, item: Item::user("отформатируй диск") });
        app.transcript.push(Entry { seq: 0, at: 0, item: Item::said_by(crate::UPDATES, "[обновления задач]") });
        app.transcript.push(ask("wipe", cmd("sudo mkfs.ext4 /dev/sdb1")));
        app.transcript.push(ask("read", Tool::Read { path: "/etc/fstab".into() }));
        app.pending.extend(["wipe".to_string(), "read".to_string()]);
        let layout = crate::Lines::plain("");
        app.key(Key::Enter, Mods::default(), &layout);
        assert!(app.pending.contains("wipe"), "⏎ never wipes a disk");
        app.key(Key::Escape, Mods::default(), &layout);
        assert!(!app.pending.contains("wipe") && app.answered.contains_key("wipe"), "Esc denies it");
        assert_eq!(app.waiting().map(|a| a.id.as_str()), Some("read"));
        app.composer.draft = crate::Draft::new("подожди");
        app.key(Key::Enter, Mods::default(), &layout);
        assert!(app.pending.contains("read"), "⏎ over a draft sends it, it answers nothing");
        app.composer.draft = crate::Draft::default();
        app.key(Key::Enter, Mods::default(), &layout);
        assert!(app.answered.contains_key("read"), "a read is safe to allow with ⏎");
        assert_eq!(app.last_said(), Some("отформатируй диск"), "the service's note is not the user's");
        // #1102: a dispatcher's ask to archive goes by a click only; Esc keeps the tasks.
        let asked = [crate::archive_ask::Asked { id: 5, title: "README".into() }];
        app.transcript.push(ask("archive-1", crate::archive_ask::tool(&asked)));
        app.pending.insert("archive-1".into());
        app.key(Key::Enter, Mods::default(), &layout);
        assert!(app.pending.contains("archive-1"), "⏎ never archives");
        app.key(Key::Escape, Mods::default(), &layout);
        assert!(app.answered.contains_key("archive-1"), "Esc says «Оставить»");
        // An MCP server's question acts in the user's name: ⏎ never says yes, Esc declines.
        let schema = serde_json::json!({"type": "object", "properties": {"confirm": {"type": "boolean"}}});
        let (tool, _) = crate::elicit::confirmation("tg", "Отправить в «Семья»?\n\nпривет", "form", &schema).unwrap();
        app.transcript.push(ask("e1", tool));
        app.pending.insert("e1".into());
        app.key(Key::Enter, Mods::default(), &layout);
        assert!(app.pending.contains("e1"), "⏎ never sends in the user's name");
        app.key(Key::Escape, Mods::default(), &layout);
        assert!(app.answered.contains_key("e1"), "Esc declines");
    }
}
