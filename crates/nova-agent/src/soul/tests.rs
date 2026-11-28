// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;

#[test]
fn a_new_soul_is_the_playful_one_filled_in_with_dark_humour() {
    let soul = Soul::default();
    assert!(soul.on && soul.profile == Profile::Playful && soul.dark && soul.feminine && soul.inspire);
    assert!(soul.description().contains("игривая"));
    let old: Soul = serde_json::from_str("{}").unwrap();
    assert_eq!(old, soul, "a record from before the soul reads as the starting soul");
}

#[test]
fn the_rules_always_win_and_say_so() {
    for profile in Profile::ALL {
        let mut soul = Soul::default();
        soul.choose(profile);
        let block = words(&soul, 3).unwrap();
        assert!(block.contains("all your other instructions hold word for word and win") && block.contains("Never mock the person"));
        assert!(block.contains("drop the jokes"), "{profile:?}");
        assert!(quick_words(&soul).unwrap().contains("не даёт права ни на что из запрещённого"));
    }
}

#[test]
fn off_tells_nothing_and_the_note_says_so() {
    let soul = Soul { on: false, ..Soul::default() };
    assert!(words(&soul, 0).is_none() && quick_words(&soul).is_none());
    assert!(changed_note(&soul).contains("turned «Настройка души» off") && changed_note(&soul).ends_with(PLAIN), "the plain manner comes back in words");
    // On, the rules' own style gives way to it; no profile is told to joke or to talk at least so much.
    let on = changed_note(&Soul::default());
    assert!(on.contains("takes the place of what you were told before about your tone and how much you say"));
    assert!(words(&Soul::default(), 0).unwrap().contains("comes first and plainly, so the user cannot miss it"));
}

#[test]
fn gender_is_the_setting_not_the_voice() {
    let soul = Soul { feminine: false, ..Soul::default() };
    assert!(words(&soul, 0).unwrap().contains("masculine"));
    assert!(quick_words(&soul).unwrap().contains("masculine"));
}

#[test]
fn examples_are_few_whole_and_turn_with_the_seed() {
    let own = (0..5).map(|i| Example { text: format!("Своя шутка номер {i}."), source: "добавлено вами".into() }).collect();
    let mut soul = Soul { own, ..Soul::default() };
    let a = examples(&soul, 0);
    let b = examples(&soul, 1);
    assert!(a.len() <= 6 && a != b);
    assert!(a.iter().map(|l| l.chars().count()).sum::<usize>() <= EXAMPLES_BUDGET);
    for line in &a {
        assert!(line.starts_with('«'), "whole, quoted: {line}");
        let inner = line.trim_start_matches('«');
        assert!(pack::SAMPLES.iter().any(|s| inner.starts_with(s.text)) || soul.own.iter().any(|e| inner.starts_with(&e.text)));
    }
    soul.hidden = pack::of(Profile::Playful).map(|s| s.id.to_string()).collect();
    assert!(examples(&soul, 0).iter().all(|l| l.contains("Своя шутка")), "hidden ones never go");
    soul.inspire = false;
    assert!(examples(&soul, 0).is_empty() && !words(&soul, 0).unwrap().contains("Examples"));
}

#[test]
fn an_example_too_long_for_the_budget_gives_way_and_is_never_cut() {
    let mut soul = Soul { profile: Profile::Own, ..Soul::default() };
    soul.own = vec![Example { text: "я".repeat(EXAMPLES_BUDGET), source: String::new() }, Example { text: "Коротко.".into(), source: String::new() }];
    assert_eq!(examples(&soul, 0), vec!["«Коротко.»".to_string()]);
}

#[test]
fn the_quick_voice_gets_whole_sentences_and_no_examples() {
    let long = "Первая мысль целиком. ".repeat(40);
    let soul = Soul { text: Some(long), ..Soul::default() };
    let quick = quick_words(&soul).unwrap();
    assert!(quick.contains("целиком.»\n") && !quick.contains("Examples"));
    assert_eq!(words::cut("Раз. Два. Три.", 9), "Раз. Два.");
}

#[test]
fn every_profile_has_examples_beyond_code_and_none_is_a_bare_quote_of_unclear_rights() {
    for profile in [Profile::Playful, Profile::Slacker, Profile::Academic] {
        let all: Vec<_> = pack::of(profile).collect();
        assert!(all.len() >= 6, "{profile:?}");
        assert!(all.iter().any(|s| !s.shows.contains("код") && !s.text.contains("баг") && !s.text.contains("CI")));
    }
    for s in pack::SAMPLES {
        assert!(s.kind == pack::Kind::Own || s.url.starts_with("http"), "{} has its page", s.id);
        assert!(s.text.chars().count() <= EXAMPLE_MAX, "{}", s.id);
    }
    let mut ids: Vec<_> = pack::SAMPLES.iter().map(|s| s.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), pack::SAMPLES.len());
}

#[test]
fn limits_are_said_in_words() {
    let mut soul = Soul { text: Some("я".repeat(TEXT_MAX + 1)), ..Soul::default() };
    assert!(soul.check().unwrap_err().contains("Описание"));
    soul.text = None;
    soul.own = vec![Example::default()];
    assert!(soul.check().is_err());
    soul.own = vec![Example { text: "Шутка".into(), source: String::new() }];
    assert!(soul.check().is_ok());
}

#[test]
fn choosing_a_profile_resets_its_text_and_switches_but_keeps_the_examples() {
    let mut soul = Soul { text: Some("моё".into()), own: vec![Example { text: "Ха".into(), source: String::new() }], ..Soul::default() };
    soul.choose(Profile::Academic);
    assert!(soul.text.is_none() && soul.humor == Humor::Little && !soul.dark && soul.own.len() == 1);
    assert!(soul.summary().contains("Серьёзный академик"));
}

#[test]
fn only_a_cli_that_takes_instructions_on_every_launch_renews_them_on_resume() {
    use crate::providers::get;
    assert!(get(crate::Provider::CLAUDE).is_some_and(|a| a.renews_instructions()), "--append-system-prompt each launch");
    assert!(get(crate::Provider::CODEX).is_some_and(|a| !a.renews_instructions()), "thread/resume keeps its first developer instructions");
}
