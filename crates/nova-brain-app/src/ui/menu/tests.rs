// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The chip menus in a short window: what does not fit gives way, and the
//! menu's last row stays (#878, #2138).

use crate::draft::DraftView;
use crate::select::Selection;
use crate::ui::tests::{app, marks, theme, Mono};
use crate::ui::{brain_body, BrainAction, FieldSpots, TranscriptRows};
use nova_agent::detect::Status;
use nova_agent::profiles::Profile;
use nova_brain::models::Chip;
use nova_theme::Mode;
use std::path::PathBuf;
use std::sync::Arc;

/// Every CLI signed in, and `own` servers of the user's.
fn crowded(own: usize) -> nova_brain::BrainApp {
    let mut a = app();
    let told: Vec<Status> = nova_agent::providers::all()
        .iter()
        .map(|c| {
            let program = Some(PathBuf::from("/bin/true"));
            Status { provider: c.id(), program, signed_in: true, account: String::new(), error: None }
        })
        .collect();
    a.menu.agents.set_loader(Arc::new(move || told.clone()));
    a.recheck_sign_in();
    a.rest();
    a.profiles.list = (0..own)
        .map(|i| {
            let (name, base_url) = (format!("qwen {i}"), format!("http://host{i}:8080"));
            Profile { aliases: Vec::new(), window: None, name, kind: nova_agent::ApiKind::Anthropic, base_url, model: None, runner: Default::default() }
        })
        .collect();
    a
}

#[test]
fn the_who_menu_keeps_the_model_servers_row_in_a_short_window() {
    let t = theme();
    let mut a = crowded(6);
    assert!(nova_agent::providers::all().len() >= 2, "more than one CLI to choose");
    a.toggle_chip(Chip::Who);
    for (w, h) in [(897.0, 400.0), (897.0, 460.0), (600.0, 400.0), (1000.0, 760.0)] {
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        let b = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (w, h), &t, Mode::Light, true, &mut Mono);
        let card = b.hits.iter().find(|x| x.action == BrainAction::Menu).expect("the card").rect;
        let servers = b.hits.iter().find(|x| x.action == BrainAction::Profiles).unwrap_or_else(|| panic!("{w}×{h}: «Серверы моделей…» is in the menu"));
        assert!(servers.rect.y >= card.y && servers.rect.y + servers.rect.h <= card.y + card.h + 0.5, "{w}×{h}: inside the card");
        assert!(card.y >= 0.0 && card.y + card.h <= h, "{w}×{h}: the card inside the window: {card:?}");
        let who = b.hits.iter().filter(|x| matches!(x.action, BrainAction::Who(_))).count();
        assert!(who >= 2, "{w}×{h}: some agents to choose: {who}");
        // The one in force is never the one left out.
        let ticked = a.whos().iter().position(|x| x.on).expect("one in force");
        assert!(b.hits.iter().any(|x| x.action == BrainAction::Who(a.whos()[ticked].target())), "{w}×{h}: the one in force is shown");
    }
}

#[test]
fn seven_agents_close_up_and_all_stay_in_a_window_400_high() {
    let t = theme();
    let mut a = crowded(5);
    a.toggle_chip(Chip::Who);
    let n = a.whos().len();
    let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
    let b = brain_body(&mut a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (897.0, 400.0), &t, Mode::Light, true, &mut Mono);
    let card = b.hits.iter().find(|x| x.action == BrainAction::Menu).expect("the card").rect;
    for i in 0..n {
        let row = b.hits.iter().find(|x| x.action == BrainAction::Who(a.whos()[i].target())).unwrap_or_else(|| panic!("agent {i} of {n} is in the menu"));
        assert!(row.rect.y >= card.y && row.rect.y + row.rect.h <= card.y + card.h + 0.5, "agent {i} inside the card");
    }
    assert!(b.hits.iter().any(|x| x.action == BrainAction::Profiles), "«Серверы моделей…»");
}

/// #2138 as seen live: eight agents in a window 400 high — the caption, the
/// note and the rule go and the rows close up, not the user's own servers.
#[test]
fn the_caption_goes_before_an_agent_does() {
    let t = theme();
    let mut a = crowded(6);
    a.toggle_chip(Chip::Who);
    let n = a.whos().len();
    let at = |a: &mut nova_brain::BrainApp, h: f32| {
        let (mut sel, mut draft, mut spots, mut rows) = (Selection::default(), DraftView::default(), FieldSpots::default(), TranscriptRows::default());
        brain_body(a, marks(&mut sel, &mut draft, &mut spots, &mut rows), (897.0, h), &t, Mode::Light, true, &mut Mono)
    };
    // How far over the window's foot the menu's foot stands.
    let tall = at(&mut a, 2000.0);
    let foot = 2000.0 - tall.hits.iter().find(|x| x.action == BrainAction::Menu).map(|x| x.rect.y + x.rect.h).expect("the card");
    // Room for the agents and «Серверы моделей…» closed up tight, and a little.
    let needed = 2.0 * super::PAD + (n + 1) as f32 * super::TIGHT;
    let b = at(&mut a, needed + 4.0 + 8.0 + foot);
    for i in 0..n {
        assert!(b.hits.iter().any(|x| x.action == BrainAction::Who(a.whos()[i].target())), "agent {i} of {n} is in the menu");
    }
    assert!(b.hits.iter().any(|x| x.action == BrainAction::Profiles), "«Серверы моделей…»");
}
