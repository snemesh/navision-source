// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The person's edits of the Dispatcher's built-in text reach it as the service starts it, and nothing else sees them:
//! `nova-agentd texts`, the word tests and the eval keep the build's own text.
use crate::dispatcher::{built_in, built_in_at, instructions_in, Dispatch};
use nova_agent::dispatcher_settings::built_in::{lines, Variant, Wording};

const SAID: &str = "Begin with the news that matters most; a question for the user's decision still comes last.";
const MINE: &str = "Begin with the news that matters most, then stop; a question for the user's decision still comes last.";

fn edited(base: &str) -> Wording {
    let shown = lines(base).replace(SAID, MINE);
    Wording { base: base.into(), seen: Variant::default(), edits: Wording::between(base, &shown, Variant::default(), &[]) }
}

#[test]
fn an_edit_reaches_the_dispatcher_it_is_given_to_and_the_evals_text_stays_the_builds() {
    let base = instructions_in("This machine: box.", true, false, false, false, false);
    assert!(base.contains(SAID), "the sentence the test edits is in the rules");
    let wording = edited(&base);
    assert_eq!(wording.edits.len(), 1);
    let dir = std::env::temp_dir().join(format!("nova-agentd-builtin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("nova-dispatch"), "").unwrap();
    let d = Dispatch::find(&dir, "/run/x/agent.sock".into());
    // Eyes only, as `instructions_in` above was made.
    let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
    config.read_only = true;
    config.built_in = wording.clone();
    d.give(&mut config, "This machine: box.");
    let told = config.instructions.unwrap();
    assert!(told.contains(MINE) && !told.contains(&format!("{SAID} ")), "{told}");
    // Without edits it is the build's own, word for word.
    let mut plain = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
    plain.read_only = true;
    d.give(&mut plain, "This machine: box.");
    assert_eq!(plain.instructions.unwrap(), base);
    // On autopilot the sentence is there too, and so is the edit.
    let mut on = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
    on.read_only = true;
    on.env.push((nova_agent::autopilot::VAR.into(), "1".into()));
    on.built_in = wording;
    d.give(&mut on, "This machine: box.");
    let on = on.instructions.unwrap();
    assert!(on.contains("Autopilot is on") && on.contains(MINE), "{on}");
    let _ = std::fs::remove_dir_all(dir);
    // The eval's text is made without them.
    let texts = crate::texts::told(r#"{"dispatcher": {"machine": "This machine: box."}}"#).unwrap();
    assert!(texts.contains(SAID) && !texts.contains(MINE));
}

#[test]
fn settings_are_shown_the_text_the_service_starts_from() {
    let dir = std::env::temp_dir().join(format!("nova-agentd-builtin-shown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for tool in ["nova-dispatch", "nova-system"] { std::fs::write(dir.join(tool), "").unwrap(); }
    let d = Dispatch::find(&dir, "/run/x/agent.sock".into());
    for project in [false, true] {
        for variant in [Variant::default(), Variant { autopilot: true, hands: false }] {
            let shown = built_in_at(&dir, "This machine: box.", project, variant, false);
            let mut config = nova_agent::Config::new(nova_agent::Provider::CLAUDE, "/");
            if project { config.env.push((nova_agent::wire::PROJECT_VAR.into(), "p".into())); }
            if variant.autopilot { config.env.push((nova_agent::autopilot::VAR.into(), "1".into())); }
            config.read_only = true;
            d.give(&mut config, "This machine: box.");
            assert_eq!(config.instructions.as_deref(), Some(shown.as_str()), "project {project}, {variant:?}");
            assert_eq!(shown.contains("Autopilot is on"), variant.autopilot);
            assert_eq!(shown.contains("orchestrator"), project, "a project's Dispatcher is its orchestrator");
            assert!(shown.contains("You also see and work the user's own desktop"), "the desktop's words are its too");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
    assert!(built_in(false, Variant::default(), false).contains(&crate::machine()), "this machine's line, as the service puts it");
}
