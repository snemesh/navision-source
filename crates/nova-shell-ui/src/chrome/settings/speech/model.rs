// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Голос drawn from its model: [`SpeechModel`] owns every word the
//! compositor made for the page, [`SpeechView`] borrows them in the shapes
//! the panels draw.

use super::*;
use nova_settings::speech as data;

impl Body for SpeechModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let cards: Vec<ProviderCard> = self
            .providers
            .iter()
            .map(|p| ProviderCard { name: &p.name, tagline: &p.tagline, glyph: &p.glyph, colors: [Color::hex(p.colors[0]), Color::hex(p.colors[1])], status: &p.status, tone: p.tone })
            .collect();
        let tabs: Vec<&str> = self.tabs.iter().map(String::as_str).collect();
        let (mut tiles, mut filters, mut rows, mut clones) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let items: Vec<Vec<&str>>;
        if let data::SpeechPanel::Voices(p) = &self.panel {
            tiles = p.tiles.iter().map(|t| VoiceTile { name: &t.name, line: &t.line, chosen: t.chosen, playing: t.playing }).collect();
            filters = p.filters.iter().map(String::as_str).collect();
        }
        if let data::SpeechPanel::Tune(p) = &self.panel {
            items = p.rows.iter().map(|r| match r {
                data::TuneRow::Choice { items, .. } => items.iter().map(String::as_str).collect(),
                _ => Vec::new(),
            }).collect();
            rows = p
                .rows
                .iter()
                .zip(&items)
                .map(|(r, items)| match r {
                    data::TuneRow::Choice { key, title, sub, chosen, .. } => TuneRow::Choice { key: *key, title, sub, items, chosen: *chosen },
                    data::TuneRow::Speed { title, sub, value, shown, sliding } => TuneRow::Speed { title, sub, value: *value, shown, sliding: *sliding },
                    data::TuneRow::Manner { title, sub, field } => TuneRow::Manner { title, sub, field: FieldView::of(field) },
                })
                .collect();
        }
        if let data::SpeechPanel::Mine(p) = &self.panel {
            clones = p.list.iter().map(|r| CloneRow { name: &r.name, line: &r.line, tone: r.tone, chosen: r.chosen, playing: r.playing, ready: r.ready }).collect();
        }
        let panel = match &self.panel {
            data::SpeechPanel::Voices(p) => SpeechPanel::Voices(VoicesPanel {
                tiles: &tiles,
                filters: &filters,
                filter: p.filter,
                page: p.page,
                summary: &p.summary,
                empty: &p.empty,
                fix: &p.fix,
                busy: p.busy,
                refresh: p.refresh,
            }),
            data::SpeechPanel::Tune(p) => SpeechPanel::Tune(TunePanel { rows: &rows, agents: p.agents, duck: p.duck, hint: &p.hint }),
            data::SpeechPanel::Key(p) => SpeechPanel::Key(KeyPanel {
                title: &p.title,
                field: FieldView::of(&p.field),
                stored: p.stored,
                busy: p.busy,
                status: &p.status,
                tone: p.tone,
                note: &p.note,
                site: &p.site,
            }),
            data::SpeechPanel::Mine(p) => SpeechPanel::Mine(MinePanel {
                list: &clones,
                busy: p.busy,
                error: &p.error,
                wizard: p.wizard.as_ref().map(|w| WizardView {
                    step: match &w.step {
                        data::CloneStep::Source { max_s } => CloneStep::Source { max_s: *max_s },
                        data::CloneStep::Recording { script, elapsed, max, levels } => CloneStep::Recording { script, elapsed: *elapsed, max: *max, levels },
                        data::CloneStep::Take { what, playing, name, consent, ready, warn } => CloneStep::Take { what, playing: *playing, name: FieldView::of(name), consent: *consent, ready: *ready, warn },
                        data::CloneStep::Working { title, line, tone, done } => CloneStep::Working { title, line, tone: *tone, done: *done },
                    },
                    error: &w.error,
                }),
            }),
        };
        let v = SpeechView { providers: &cards, provider: self.provider, tabs: &tabs, tab: self.tab, panel, phrase: FieldView::of(&self.phrase), playing: self.playing, note: &self.note, note_tone: self.note_tone };
        v.draw(c, area, m)
    }
}
