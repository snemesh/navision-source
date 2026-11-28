// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tests of the protocol's tolerance (#1132): a variant a newer build
//! invented reads in an older one as «unknown» or a safe default, and the
//! message carrying it reads whole. Every enum of this crate read with
//! serde either tolerates one or says why not (`// serde: closed — …`):
//! `scripts/hygiene.d/wire_enums.py` keeps it so; a new tolerant enum gets
//! its line in `tests::every_enum_reads_a_name_it_does_not_know`.

#[cfg(test)]
mod tests {
    use crate::repeat::{Every, Output, Repeat};
    use crate::wire::Message;
    use crate::repeat::zone;
    use jiff::{civil::DateTime as NaiveDateTime, tz::Offset};
    use serde::de::DeserializeOwned;
    use std::fmt::Debug;

    fn read<T: DeserializeOwned>(json: &str) -> T {
        serde_json::from_str(json).unwrap_or_else(|e| panic!("{json}: {e}"))
    }

    fn now() -> NaiveDateTime {
        NaiveDateTime::strptime("%Y-%m-%d %H:%M", "2026-11-11 12:00").unwrap()
    }

    #[test]
    fn a_schedule_a_newer_service_invented_keeps_the_list_of_chats() {
        // A unit name and one with data, as `loop` and `hours` are.
        for every in [r#""fortnight""#, r#"{"moon":{"phase":3}}"#] {
            let line = format!(
                r#"{{"kind":"sessions","sessions":[{{"id":1,"provider":"claude","cwd":"/h","state":"idle"}},
                {{"id":2,"provider":"claude","cwd":"/h","state":"idle","repeat":{{"every":{every},"output":{{"slack":{{"to":"x"}}}},"prompt":"p"}}}}]}}"#
            );
            let Message::Sessions { sessions, .. } = read::<Message>(&line) else { panic!("{line}") };
            assert_eq!(sessions.len(), 2, "both chats stay");
            let repeat = sessions[1].repeat.as_ref().expect("its repeat is read");
            assert_eq!((repeat.every, &repeat.output), (Every::Unknown, &Output::Dialog));
            // This build cannot tell when it is due: it never runs by itself.
            assert_eq!(repeat.next(None, zone::moment(&Offset::UTC, now()), &Offset::UTC), None);
            assert!(!repeat.said().is_empty());
        }
    }

    #[test]
    fn a_schedule_this_build_knows_still_reads_and_writes_as_before() {
        let mut r = Repeat::new(Every::Hours { n: 3 }, "p");
        r.output = Output::Append { path: "/a".into() };
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains(r#""every":{"hours":{"n":3}}"#) && json.contains(r#""output":{"append":{"path":"/a"}}"#), "{json}");
        assert_eq!(read::<Repeat>(&json), r);
        assert_eq!(read::<Repeat>(r#"{"every":"loop","prompt":"p"}"#).output, Output::Dialog);
    }

    fn reads_as<T: DeserializeOwned + PartialEq + Debug>(name: &str, want: T) {
        assert_eq!(read::<T>(name), want, "{name}");
    }

    #[test]
    fn every_enum_reads_a_name_it_does_not_know() {
        use crate::wire::{Base, Role, State};
        let u = r#""from_the_future""#;
        reads_as(u, Every::Unknown);
        reads_as(r#"{"from_the_future":{"n":1}}"#, Every::Unknown);
        reads_as(u, Output::Dialog);
        reads_as(r#"{"from_the_future":{"to":"x"}}"#, Output::Dialog);
        reads_as(u, crate::work::PullState::Open);
        reads_as(u, State::Unknown);
        reads_as(u, Role::Chat);
        reads_as(u, Base::Head);
        reads_as(u, crate::Autonomy::Ask);
        reads_as(u, crate::follow::Follow::default());
        reads_as(u, crate::notice::NoticeKind::Unknown);
        reads_as(u, crate::diff::ChangeKind::Update);
        reads_as(u, crate::reclaim::Kind::Other);
        reads_as(u, crate::guard::Severity::Medium);
        reads_as(u, crate::guard::By::Rules);
        reads_as(u, crate::history::Origin::Other);
        reads_as(u, crate::event::McpState::Other);
        reads_as(u, crate::event::JobKind::Other);
        reads_as(u, crate::event::JobState::Ended);
        reads_as(u, crate::event::PlanStatus::Pending);
        reads_as(r#"{"kind":"from_the_future"}"#, crate::worktree::Back::Unknown);
        reads_as(u, crate::trigger::Kind::Other);
        reads_as(r#"{"on":"from_the_future"}"#, crate::trigger::Trigger::Unknown);
        reads_as(r#"{"kind":"from_the_future"}"#, Message::Unknown);
        reads_as(r#"{"kind":"from_the_future","x":1}"#, crate::finished::Verdict::Unknown);
        reads_as(r#""from_the_future""#, crate::soul::Profile::Playful);
        reads_as(r#""from_the_future""#, crate::soul::Humor::Measured);
        reads_as(r#""from_the_future""#, crate::soul::Talk::Usual);
    }

    /// A soul of a newer build (a profile this one does not know) leaves the whole settings record readable: the
    /// person's instructions of that scope are still the Dispatcher's, and what this build knows of the soul stays.
    #[test]
    fn a_soul_of_a_newer_build_keeps_its_scopes_instructions() {
        use crate::dispatcher_settings::{Catalog, Scope, Settings};
        let mut catalog = Catalog::default();
        let settings = Settings { instructions: "свои правила".into(), soul: Some(Default::default()), ..Default::default() };
        catalog.save(Scope::System, 0, settings, "r".into(), 1).unwrap();
        let mut file = serde_json::to_value(&catalog).unwrap();
        let soul = &mut file["records"][0]["settings"]["soul"];
        (soul["profile"], soul["humor"], soul["talk"], soul["dark"]) = ("mentor".into(), "wild".into(), "chatty".into(), false.into());
        let read: Catalog = serde_json::from_value(file).unwrap();
        let settings = &read.record(&Scope::System).settings;
        assert_eq!((settings.instructions.as_str(), read.newer.len()), ("свои правила", 0));
        assert_eq!(settings.soul.as_ref().map(|s| (s.on, s.dark)), Some((true, false)));
    }
}
