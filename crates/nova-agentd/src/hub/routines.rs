// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The old scheduler's routines («Дела», `routines.json`, until
//! 2026-10-31) become repeating chats ([`super::repeat`]): one mechanism,
//! not two. Each routine turns into a chat named as it is, on its profile
//! (or subscription) and folder, without questions, that repeats its task;
//! the chat of its last run («Дело: имя») is taken for it when there is
//! one, so what the user read goes on in the same conversation. A routine
//! turned off repeats paused. The file is then moved aside
//! (`routines.json.moved`), so nothing is made twice; a routine already
//! repeating (a chat repeats its words) is not made again either.
//!
//! Done when the service starts and when an old `nova-ctl` says the file
//! changed ([`Request::Routines`]).
//!
//! [`Request::Routines`]: nova_agent::wire::Request::Routines

use super::Hub;
use nova_agent::{
    profiles::Profiles,
    repeat::{Every, Repeat},
    routines::{self, Routine, When},
    wire::Role,
    Autonomy, Provider,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

/// The CLI of profile `name` (its API decides); `None`: no such profile.
/// Tests give a stand-in.
pub type Kinds = Arc<dyn Fn(&str) -> Option<Provider> + Send + Sync>;

/// The user's profiles file: a small file, read like Settings' models.
pub fn kinds_from_profiles() -> Kinds {
    Arc::new(|name| Profiles::user().get(name).ok().flatten().map(|p| p.kind.provider()))
}

/// The title the old scheduler gave a routine's chat.
fn old_title(name: &str) -> String {
    format!("Дело: {name}")
}

/// Where the file goes once its routines repeat.
pub fn moved(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".moved");
    path.with_file_name(name)
}

/// A routine's «when» as a schedule: what ran every so many minutes runs
/// every so many hours (rounded, an hour at least), a day or more once a
/// day, a week or more once a week.
pub fn every(when: When) -> Every {
    const DAY: u32 = 24 * 60;
    const MORNING: u16 = 9 * 60;
    match when {
        When::Loop => Every::Loop,
        When::Every { minutes } if minutes < 90 => Every::Hour,
        When::Every { minutes } if minutes < DAY => Every::Hours { n: u8::try_from((minutes + 30) / 60).unwrap_or(23).min(23) },
        When::Every { minutes } if minutes < 7 * DAY => Every::Day { at: MORNING },
        When::Every { .. } => Every::Week { day: 0, at: MORNING },
    }
}

/// Where the old routines are, and how a profile's CLI is found.
pub(super) struct Routines {
    /// The routines file; `None`: none (tests that do not set one).
    path: Option<PathBuf>,
    kinds: Kinds,
}

impl Default for Routines {
    fn default() -> Self {
        Routines { path: None, kinds: kinds_from_profiles() }
    }
}

impl Routines {
    /// The CLI of profile `name` (also what «Кто делает» checks).
    pub(super) fn cli(&self, name: &str) -> Option<Provider> {
        (self.kinds)(name)
    }
}

impl Hub {
    /// The routines of `path` repeat as chats from now on.
    pub fn set_routines(&mut self, path: PathBuf, now: Instant) {
        self.routines.path = Some(path);
        self.move_routines(now);
    }

    /// The CLI of each profile is read with `kinds` (tests).
    #[cfg(test)]
    pub fn set_routine_kinds(&mut self, kinds: Kinds) {
        self.routines.kinds = kinds;
    }

    /// The routines in the file repeat as chats; the file is moved aside
    /// when each of them does.
    pub(super) fn move_routines(&mut self, now: Instant) {
        let Some(path) = self.routines.path.clone() else { return };
        let kinds = self.routines.kinds.clone();
        let path = path.as_path();
        let list = match routines::load(path) {
            Ok(list) => list,
            Err(err) => return tracing::warn!(%err, "the old routines are not read"),
        };
        if list.is_empty() {
            return;
        }
        let mut left = 0;
        for routine in list.into_iter().map(Routine::tidy) {
            if routine.check().is_err() {
                continue;
            }
            match self.routine_to_repeat(&routine, &kinds, now) {
                Ok(Some(id)) => tracing::info!(routine = routine.name, id, "a routine repeats as a chat now"),
                Ok(None) => {}
                Err(err) => {
                    // Kept in the file: tried again when the service starts.
                    tracing::warn!(routine = routine.name, %err, "a routine is not moved to a repeating chat");
                    left += 1;
                }
            }
        }
        if left == 0 {
            if let Err(err) = std::fs::rename(path, moved(path)) {
                tracing::warn!(%err, "the old routines file is not moved aside");
            }
        }
    }

    /// `routine` as a repeating chat; `None`: one repeats it already.
    fn routine_to_repeat(&mut self, routine: &Routine, kinds: &Kinds, now: Instant) -> Result<Option<u64>, String> {
        let text = routine.text().to_string();
        if self.sessions.values().any(|s| s.info.repeat.as_ref().is_some_and(|r| r.prompt == text)) {
            return Ok(None);
        }
        let old = old_title(&routine.name);
        let last = self.sessions.values().filter(|s| s.info.parent.is_none() && s.info.title == old).max_by_key(|s| s.info.created).map(|s| s.info.id);
        let id = match last {
            Some(id) => id,
            None => {
                let provider = match &routine.profile {
                    Some(profile) => kinds(profile).ok_or_else(|| crate::words::chat::no_profile(profile))?,
                    None => routine.provider.unwrap_or_default(),
                };
                let cwd = routine.dir().to_string_lossy().into_owned();
                // Nobody is there to answer between runs: no questions, in the cage.
                self.create(provider, &cwd, None, Autonomy::Auto, routine.profile.clone(), Role::Chat, None)?
            }
        };
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.info.title = routine.name.clone();
            self.store.save(&slot.info, false);
        }
        let mut repeat = Repeat::new(every(routine.when), text);
        repeat.paused = !routine.enabled;
        self.set_repeat(id, Some(repeat), now)?;
        Ok(Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::{every, moved};
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        repeat::Every,
        routines::{self, Routine, When},
        Provider,
    };
    use std::{sync::Arc, time::Duration};

    const LOCAL: &str = "Шлюз";

    fn routine(name: &str, when: When) -> Routine {
        Routine { name: name.into(), enabled: true, when, profile: Some(LOCAL.into()), provider: None, cwd: std::env::temp_dir().to_string_lossy().into_owned(), task: "bugs".into() }
    }

    fn migrate(w: &mut World, list: &[Routine]) -> std::path::PathBuf {
        let path = w.dir.join("routines.json");
        routines::save(&path, list).unwrap();
        w.hub.set_routine_kinds(Arc::new(|p| (p == LOCAL).then_some(Provider::CLAUDE)));
        w.hub.set_routines(path.clone(), w.now);
        path
    }

    #[test]
    fn routines_become_repeating_chats_and_the_file_moves_aside() {
        let mut w = World::new(scratch());
        w.hub.set_slots(Arc::new(|p| (p == LOCAL).then_some(1)));
        let off = Routine { enabled: false, task: "проверь почту".into(), profile: None, ..routine("Почта", When::Every { minutes: 60 }) };
        let path = migrate(&mut w, &[routine("Искать баги", When::Loop), off]);
        assert!(!path.exists() && moved(&path).exists(), "the file is kept aside");
        let list = w.hub.list();
        let bugs = list.iter().find(|i| i.title == "Искать баги").expect("the hunt repeats as a chat");
        let r = bugs.repeat.as_ref().unwrap();
        assert_eq!((r.every, r.paused, bugs.profile.as_deref()), (Every::Loop, false, Some(LOCAL)));
        assert!(r.prompt.contains("охотник за багами"));
        let mail = list.iter().find(|i| i.title == "Почта").unwrap().repeat.clone().unwrap();
        assert_eq!((mail.every, mail.paused, mail.prompt.as_str()), (Every::Hour, true, "проверь почту"));
        // The loop runs at once, told as a repeat is.
        w.later(Duration::ZERO);
        // A bug hunt: the known issues come first, then its profile.
        w.next();
        w.resolved();
        let said = w.fakes.lock().unwrap().said.clone();
        assert_eq!(said.len(), 1, "the paused one does not run: {said:?}");
        assert!(said[0].starts_with("[повтор") && said[0].contains("охотник за багами"), "{}", said[0]);
        // Made once: the same file again makes nothing new.
        let n = w.hub.list().len();
        migrate(&mut w, &[routine("Искать баги", When::Loop)]);
        assert_eq!(w.hub.list().len(), n);
    }

    #[test]
    fn the_chat_of_the_last_run_is_the_one_that_repeats() {
        let mut w = World::new(scratch());
        let chat = w.create_on(Provider::CLAUDE, Some(LOCAL));
        w.hub.sessions.get_mut(&chat).unwrap().info.title = "Дело: Искать баги".into();
        migrate(&mut w, &[routine("Искать баги", When::Loop)]);
        let list = w.hub.list();
        assert_eq!(list.len(), 1, "no new chat: {list:?}");
        assert_eq!((list[0].id, list[0].title.as_str()), (chat, "Искать баги"));
        assert_eq!(list[0].repeat.as_ref().map(|r| r.every), Some(Every::Loop));
    }

    #[test]
    fn a_profile_gone_keeps_the_file_for_the_next_start() {
        let mut w = World::new(scratch());
        let path = migrate(&mut w, &[Routine { profile: Some("нет такого".into()), ..routine("Искать баги", When::Loop) }]);
        assert!(path.exists() && w.hub.list().is_empty());
    }

    #[test]
    fn minutes_go_to_the_nearest_schedule() {
        assert_eq!(every(When::Every { minutes: 30 }), Every::Hour);
        assert_eq!(every(When::Every { minutes: 120 }), Every::Hours { n: 2 }, "two hours stay two hours");
        assert_eq!(every(When::Every { minutes: 23 * 60 + 50 }), Every::Hours { n: 23 });
        assert_eq!(every(When::Every { minutes: 24 * 60 }), Every::Day { at: 540 });
        assert_eq!(every(When::Every { minutes: 7 * 24 * 60 }), Every::Week { day: 0, at: 540 });
    }
}
