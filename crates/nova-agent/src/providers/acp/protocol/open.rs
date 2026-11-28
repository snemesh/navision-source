// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a session opens and is set up: `session/resume`, `session/load` or
//! `session/new`, what happens when none opens, and the model, effort and
//! mode set before the first message.

use super::{AcpProtocol, Open, Req, Setting};
use crate::{
    event::Event,
    providers::{
        acp::{modes, wire::values},
        opening::{self, Again},
    },
    Autonomy, Step,
};
use serde_json::{json, Value};

impl AcpProtocol {
    pub(super) fn open(&mut self, how: Open) -> String {
        let session = self.resume.clone().unwrap_or_default();
        let (method, params) = match how {
            Open::New => ("session/new", json!({ "cwd": self.cwd, "mcpServers": self.mcp })),
            Open::Load => ("session/load", json!({ "sessionId": session, "cwd": self.cwd, "mcpServers": self.mcp })),
            Open::Resume => ("session/resume", json!({ "sessionId": session, "cwd": self.cwd, "mcpServers": self.mcp })),
        };
        self.replaying = how == Open::Load;
        // A new session has not heard NovaOS's instructions yet.
        self.brief = how == Open::New;
        if self.brief {
            // A new session hears the instructions whole: no change to tell.
            self.renew = None;
        }
        self.request(Req::Open(how), method, params)
    }

    /// How a session opens: going on with the earlier one where it can.
    pub(super) fn first_open(&mut self) -> String {
        match self.resume {
            Some(_) if self.can_resume => self.open(Open::Resume),
            Some(_) if self.can_load => self.open(Open::Load),
            _ => self.open(Open::New),
        }
    }

    /// No session: every message waiting ends as a turn that failed, so
    /// the chat does not stay «working» (none waiting: the reason is told),
    /// and the next message asks for the session again — after the user
    /// signs in, it opens.
    pub(super) fn unopened(&mut self, why: String, step: &mut Step) {
        self.again = Some(Again::Open);
        let waiting = self.queue.drain(..).count();
        step.events.extend(opening::refused(waiting, &why));
    }

    /// The session is open: say so, set it up, send what waits.
    pub(super) fn opened(&mut self, how: Open, r: &Value, step: &mut Step) {
        let session = match how {
            Open::New => r["sessionId"].as_str().unwrap_or("").to_string(),
            _ => self.resume.clone().unwrap_or_default(),
        };
        self.session = Some(session.clone());
        self.replaying = false;
        self.options = r["configOptions"].as_array().cloned().unwrap_or_default();
        self.models = r["models"].clone();
        self.mode_option = self.option("mode").and_then(|o| o["id"].as_str()).map(String::from);
        match self.option("mode").map(|o| (values(o), o["currentValue"].as_str().map(String::from))) {
            Some((modes, now)) => {
                self.modes = modes;
                self.mode_now = now;
            }
            None => {
                self.modes = r["modes"]["availableModes"].as_array().into_iter().flatten().filter_map(|m| m["id"].as_str().map(String::from)).collect();
                self.mode_now = r["modes"]["currentModeId"].as_str().map(String::from);
            }
        }
        let model = self.model_now();
        step.events.push(Event::Started { session, model, cwd: self.cwd.clone() });
        let mut lines = Vec::new();
        if let Some(model) = self.model.clone().filter(|m| *m != self.model_now()) {
            if let Some(line) = self.set_option("model", &model, Setting::Model) {
                lines.push(line);
            } else if self.models["availableModels"].is_array() {
                let session = self.session.clone().unwrap_or_default();
                lines.push(self.request(Req::Setting(Setting::Model), "session/set_model", json!({ "sessionId": session, "modelId": model })));
            }
        }
        if let Some(line) = self.effort.clone().and_then(|e| self.set_option("thought_level", &e, Setting::Effort)) {
            lines.push(line);
        }
        lines.extend(self.set_mode());
        self.setting += lines.len();
        step.replies.extend(lines);
        self.next_prompt(step);
    }

    /// The session's config option of `category`.
    pub(super) fn option(&self, category: &str) -> Option<&Value> {
        self.options.iter().find(|o| o["category"] == category)
    }

    /// The model working now.
    pub(super) fn model_now(&self) -> String {
        let listed = self.option("model").and_then(|o| o["currentValue"].as_str());
        listed.or(self.models["currentModelId"].as_str()).unwrap_or("").to_string()
    }

    /// A request setting the option of `category` to `value`, if the
    /// session has one that takes it and it is not that already.
    pub(super) fn set_option(&mut self, category: &str, value: &str, what: Setting) -> Option<String> {
        let o = self.option(category)?;
        if o["currentValue"] == value || !values(o).iter().any(|v| v == value) {
            return None;
        }
        let params = json!({ "sessionId": self.session, "configId": o["id"], "value": value });
        Some(self.request(Req::Setting(what), "session/set_config_option", params))
    }

    /// The request putting the agent in the mode for [`Self::autonomy`].
    pub(super) fn set_mode(&mut self) -> Option<String> {
        let mode = modes::pick(self.read_only_mode(), &self.modes, &self.rules.modes)?;
        if self.mode_now.as_deref() == Some(mode.as_str()) {
            return None;
        }
        self.mode_before = self.mode_now.replace(mode.clone());
        match self.mode_option.clone() {
            Some(_) => self.set_option("mode", &mode, Setting::Mode),
            None => {
                let session = self.session.clone().unwrap_or_default();
                Some(self.request(Req::Setting(Setting::Mode), "session/set_mode", json!({ "sessionId": session, "modeId": mode })))
            }
        }
    }

    /// An agent that only looks plans.
    pub(super) fn read_only_mode(&self) -> Autonomy {
        if self.read_only {
            Autonomy::Plan
        } else {
            self.autonomy
        }
    }
}
