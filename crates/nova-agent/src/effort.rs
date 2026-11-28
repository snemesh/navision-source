// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How hard a model thinks before it answers: the levels each CLI takes and
//! their names in NovaOS. A CLI names the levels it takes
//! ([`crate::providers::CliAdapter::efforts`]); a model may list its own
//! (Codex's `model/list`), so a level is offered only where the chosen
//! model takes it ([`for_model`]).

use crate::words::labels as w;
use crate::{detect::Model, Provider};

/// Claude Code 2.1's `--effort` levels, least first; Codex 0.164's models
/// all take these too (some `ultra` beyond them).
pub const COMMON: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// The levels a `provider`'s CLI takes when the model names none, least
/// first; none for a CLI with no effort to choose.
pub fn levels(provider: Provider) -> &'static [&'static str] {
    provider.adapter().map_or(&[], |a| a.efforts())
}

/// The levels `model` of `provider` takes (`None` or one not in `models`:
/// the CLI's default model, the common list).
pub fn for_model(provider: Provider, models: &[Model], model: Option<&str>) -> Vec<String> {
    let listed = model.and_then(|m| models.iter().find(|x| x.id == m)).or_else(|| models.first().filter(|_| model.is_none()));
    match listed.filter(|m| !m.efforts.is_empty()) {
        Some(m) => m.efforts.clone(),
        None => levels(provider).iter().map(|l| l.to_string()).collect(),
    }
}

/// A level's name as Settings shows it; one NovaOS does not know is shown as it is.
pub fn label(level: &str) -> String {
    match level {
        "none" => w::no_thinking(),
        "minimal" => w::minimal(),
        "low" => w::low(),
        "medium" => w::medium(),
        "high" => w::high(),
        "xhigh" => w::very_high(),
        "max" => w::max(),
        "ultra" => w::ultra(),
        other => other,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, efforts: &[&str]) -> Model {
        Model { id: id.into(), label: id.into(), efforts: efforts.iter().map(|e| e.to_string()).collect() }
    }

    #[test]
    fn a_codex_model_offers_its_own_levels() {
        let models = [model("gpt-6", &["low", "medium", "high", "xhigh"]), model("gpt-6-luna", &["minimal", "low"])];
        assert_eq!(for_model(Provider::CODEX, &models, Some("gpt-6-luna")), ["minimal", "low"]);
        assert_eq!(for_model(Provider::CODEX, &models, None), ["low", "medium", "high", "xhigh"], "the default model is listed first");
        assert_eq!(for_model(Provider::CODEX, &models, Some("other")), levels(Provider::CODEX), "unknown: the common list");
    }

    #[test]
    fn claude_takes_one_list_for_every_model() {
        let models = [model("opus", &[]), model("haiku", &[])];
        assert_eq!(for_model(Provider::CLAUDE, &models, Some("haiku")), COMMON);
        assert_eq!((label("ultra").as_str(), label("turbo").as_str()), (w::ultra(), "turbo"), "an unknown one as it is");
    }
}
