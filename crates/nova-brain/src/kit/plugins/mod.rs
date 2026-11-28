// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Плагины» of «Настроить», as Claude Code's `/plugin`: what is installed
//! is what `claude plugin list --json` of the chat's profile says (the
//! files read first are replaced when it answers), and every change is the
//! CLI's own command — install (after the gate, [`crate::kit::gate`]),
//! uninstall, on and off, marketplaces added, updated and removed — so the
//! page and the CLI never disagree about where a thing is written. The
//! catalog of every marketplace (`--available`, thousands of plugins) is
//! read once the user looks at it, and dropped with the page.
//!
//! Each run of the CLI is a thread of its own; its result comes back on one
//! channel and wakes the window. Nothing runs while the page is closed.

pub mod parse;
pub(crate) mod stage;

pub use parse::{Market, Offer, Source};

use super::claude::{Cli, ClaudeKit, Profile};
use super::read::{plugin_at, Plugin, SYNCED};
use crate::BrainApp;
use parse::Outcome;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// What the tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Installed,
    Catalog,
    Markets,
}

/// A change the CLI is making.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    /// Being put on disk and checked, then installed.
    Install(String),
    Uninstall(String),
    AddMarket(String),
    RemoveMarket(String),
    UpdateMarket(String),
}

/// What the last change came to, in the CLI's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub ok: bool,
    pub text: String,
}

/// What each installed plugin (`plugin@market`) needs that is not found.
pub type Needed = Vec<(String, Vec<nova_vet::needs::Need>)>;

enum Msg {
    /// What the CLI lists for `folder`; `None`: it could not be asked.
    /// With what each plugin needs on the machine ([`nova_vet::needs`]).
    Listed { folder: String, plugins: Option<Vec<Plugin>>, scopes: Vec<(String, String)>, markets: Option<Vec<Market>>, needs: Needed },
    Catalog(Result<Vec<Offer>, String>),
    /// An offer on disk for the gate, with the command to accept (its
    /// sha256) and its marketplace entry (what it runs, when declared there).
    Staged { id: String, package: Result<nova_vet::Package, String>, accept: Option<String>, entry: Option<serde_json::Value> },
    Done(Doing, Outcome),
}

/// The tab's state.
pub struct Plugins {
    cli: Arc<dyn ClaudeKit>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    pub view: View,
    /// The plugins as the CLI listed them, for a folder.
    listed: Option<(String, Vec<Plugin>)>,
    /// Each plugin's scope (`user`, `project`, `synced`…).
    scopes: Vec<(String, String)>,
    /// What the installed plugins need on the machine.
    pub needs: Needed,
    markets: Option<Vec<Market>>,
    catalog: Option<Result<Vec<Offer>, String>>,
    listing: bool,
    cataloging: bool,
    doing: Option<Doing>,
    pub said: Option<Said>,
    /// What «Удалить» was pressed on once (`plugin@market`, `market:<name>`): a second press removes it.
    pub armed: Option<String>,
}

impl Default for Plugins {
    fn default() -> Self {
        Plugins::with(Arc::new(Cli))
    }
}

impl Plugins {
    /// The tab driving `cli`.
    pub fn with(cli: Arc<dyn ClaudeKit>) -> Self {
        let (tx, rx) = channel();
        let (listed, markets, catalog, doing, said, armed) = (None, None, None, None, None, None);
        let (scopes, needs, listing, cataloging) = (Vec::new(), Vec::new(), false, false);
        Plugins { cli, tx, rx, view: View::default(), listed, scopes, needs, markets, catalog, listing, cataloging, doing, said, armed }
    }

    /// The CLI the page drives (the plugins' switch uses it too).
    pub(crate) fn cli(&self) -> Arc<dyn ClaudeKit> {
        self.cli.clone()
    }

    /// The marketplaces added; `None` until listed.
    pub fn markets(&self) -> Option<&[Market]> {
        self.markets.as_deref()
    }

    /// The programs installed plugin `id` needs (a language server's), each
    /// found or not; empty: it runs none.
    pub fn needs(&self, id: &str) -> &[nova_vet::needs::Need] {
        self.needs.iter().find(|(i, _)| i == id).map_or(&[], |(_, n)| n.as_slice())
    }

    /// The catalog: `None` until read, an error when it could not be.
    pub fn catalog(&self) -> Option<&Result<Vec<Offer>, String>> {
        self.catalog.as_ref()
    }

    /// The offers that say `query` in their name, marketplace or
    /// description, the most installed first.
    pub fn offers(&self, query: &str) -> Vec<&Offer> {
        let Some(Ok(all)) = &self.catalog else { return Vec::new() };
        let q = query.trim().to_lowercase();
        let mut found: Vec<&Offer> = all
            .iter()
            .filter(|o| q.is_empty() || [&o.name, &o.market, &o.about].iter().any(|t| t.to_lowercase().contains(&q)))
            .collect();
        found.sort_by(|a, b| b.installs.unwrap_or(0).cmp(&a.installs.unwrap_or(0)).then_with(|| a.name.cmp(&b.name)));
        found
    }

    /// Plugin `id`'s scope as the CLI listed it.
    pub fn scope(&self, id: &str) -> Option<&str> {
        self.scopes.iter().find(|(i, _)| i == id).map(|(_, s)| s.as_str())
    }

    /// Synced from the claude.ai account: managed there, not removed here.
    pub fn synced(&self, p: &Plugin) -> bool {
        p.market == SYNCED || self.scope(&p.id) == Some(SYNCED)
    }

    /// The change running now.
    pub fn doing(&self) -> Option<&Doing> {
        self.doing.as_ref()
    }

    /// The catalog is being read.
    pub fn cataloging(&self) -> bool {
        self.cataloging
    }

    /// The page closed: what is big goes.
    pub(crate) fn close(&mut self) {
        self.catalog = None;
        self.listed = None;
        self.said = None;
        self.view = View::default();
    }
}

/// Turn plugin `id` on or off the CLI's way (`claude plugin enable|disable`,
/// which finds the scope it is installed in). Blocks.
pub(crate) fn turn(cli: &dyn ClaudeKit, profile: &Profile, folder: &std::path::Path, id: &str, on: bool) -> Result<(), String> {
    let ran = cli.run(profile, folder, &["plugin", if on { "enable" } else { "disable" }, id, "--json"]);
    let o = parse::outcome(&ran.out, &ran.why());
    if o.ok { Ok(()) } else { Err(o.message) }
}

impl BrainApp {
    /// Ask the CLI what is installed and which marketplaces are added.
    pub(crate) fn list_plugins(&mut self) {
        let (profile, folder) = (self.kit_profile(), self.session_folder());
        let p = &mut self.projects.kit.plugins;
        if p.listing {
            return;
        }
        let (cli, tx, wake, profile, folder) = (p.cli.clone(), p.tx.clone(), self.wake.clone(), profile, folder);
        let spawned = nova_jobs::spawn("nova-brain-plugins", wake, move || {
            let at = PathBuf::from(&folder);
            let list = cli.run(&profile, &at, &["plugin", "list", "--json"]);
            let installed = parse::installed(&list.out).filter(|_| list.ok);
            let scopes = installed.iter().flatten().map(|i| (i.id.clone(), i.scope.clone())).collect();
            let plugins = installed.map(|all| {
                let mut out: Vec<Plugin> = all.into_iter().map(|i| plugin_at(&i.id, i.path, &i.version, i.on)).collect();
                out.sort_by(|a, b| a.name.cmp(&b.name));
                out
            });
            let markets = cli.run(&profile, &at, &["plugin", "marketplace", "list", "--json"]);
            let markets = parse::markets(&markets.out).filter(|_| markets.ok);
            let known = markets.clone().unwrap_or_default();
            let needs = plugins.iter().flatten().map(|p| {
                let entry = stage::entry(&known, &p.market, &p.name);
                (p.id.clone(), nova_vet::needs::of_plugin(&p.root, entry.as_ref()))
            });
            let needs = needs.filter(|(_, n)| !n.is_empty()).collect();
            let _ = tx.send(Msg::Listed { folder, plugins, scopes, markets, needs });
        });
        match spawned {
            Ok(_) => self.projects.kit.plugins.listing = true,
            Err(err) => tracing::warn!(%err, "cannot ask Claude Code for its plugins"),
        }
    }

    /// The catalog is wanted (the tab's «Каталог»): read it once.
    pub fn want_catalog(&mut self) {
        let (profile, folder) = (self.kit_profile(), self.session_folder());
        let p = &mut self.projects.kit.plugins;
        if p.catalog.is_some() || p.cataloging {
            return;
        }
        let (cli, tx, wake, profile, folder) = (p.cli.clone(), p.tx.clone(), self.wake.clone(), profile, folder);
        let spawned = nova_jobs::spawn("nova-brain-catalog", wake, move || {
            let ran = cli.run(&profile, &PathBuf::from(folder), &["plugin", "list", "--available", "--json"]);
            let _ = tx.send(Msg::Catalog(parse::catalog(&ran.out).filter(|_| ran.ok).ok_or_else(|| ran.why())));
        });
        match spawned {
            Ok(_) => self.projects.kit.plugins.cataloging = true,
            Err(err) => self.projects.kit.plugins.catalog = Some(Err(err.to_string())),
        }
    }

    /// «Установить» on an offer: it is put on disk and checked, and the
    /// CLI installs it (for the user) once the gate lets it through.
    pub fn install_plugin(&mut self, id: &str) {
        let (profile, folder) = (self.kit_profile(), self.session_folder());
        let p = &mut self.projects.kit.plugins;
        if p.doing.is_some() {
            return;
        }
        let Some(offer) = p.offers("").into_iter().find(|o| o.id == id).cloned() else { return };
        let markets = p.markets.clone().unwrap_or_default();
        let (cli, tx, wake, profile, folder) = (p.cli.clone(), p.tx.clone(), self.wake.clone(), profile, folder);
        let id = id.to_string();
        p.doing = Some(Doing::Install(id.clone()));
        p.said = None;
        let spawned = nova_jobs::spawn("nova-brain-stage", wake, move || {
            // A plugin a command makes: the CLI shows the command (and refuses, unasked).
            let shown = matches!(offer.source, Source::Command(_))
                .then(|| parse::outcome(&cli.run(&profile, &PathBuf::from(&folder), &["plugin", "install", &id, "--json"]).out, "").command)
                .flatten();
            let package = stage::stage(&offer, &markets, shown.as_ref().map(|(c, _)| c.as_str()), &stage::stage_root());
            let entry = stage::entry(&markets, &offer.market, &offer.name);
            let _ = tx.send(Msg::Staged { id, package, accept: shown.map(|(_, sha)| sha), entry });
        });
        if let Err(err) = spawned {
            self.projects.kit.plugins.doing = None;
            self.projects.kit.plugins.said = Some(Said { ok: false, text: err.to_string() });
        }
    }

    /// «Удалить» on an installed plugin, from the scope it is installed in.
    pub fn uninstall_plugin(&mut self, id: &str) {
        let scope = self.projects.kit.plugins.scope(id).unwrap_or("user").to_string();
        self.plugin_change(Doing::Uninstall(id.into()), vec!["plugin".into(), "uninstall".into(), id.into(), "-s".into(), scope, "--json".into()]);
    }

    /// «Добавить» a marketplace by its address (owner/repo, git or https URL, folder).
    pub fn add_market(&mut self, source: &str) {
        let source = source.trim();
        if source.is_empty() {
            return;
        }
        self.plugin_change(Doing::AddMarket(source.into()), ["plugin", "marketplace", "add", source, "--json"].map(String::from).to_vec());
    }

    pub fn remove_market(&mut self, name: &str) {
        self.plugin_change(Doing::RemoveMarket(name.into()), ["plugin", "marketplace", "remove", name, "--json"].map(String::from).to_vec());
    }

    pub fn update_market(&mut self, name: &str) {
        self.plugin_change(Doing::UpdateMarket(name.into()), ["plugin", "marketplace", "update", name, "--json"].map(String::from).to_vec());
    }

    /// Run the CLI's change `args` on a thread; one at a time.
    fn plugin_change(&mut self, doing: Doing, args: Vec<String>) {
        let (profile, folder) = (self.kit_profile(), self.session_folder());
        let p = &mut self.projects.kit.plugins;
        // The same change pressed again while it runs is no second run either.
        if p.doing.is_some() {
            return;
        }
        let (cli, tx, wake, profile, folder) = (p.cli.clone(), p.tx.clone(), self.wake.clone(), profile, folder);
        p.doing = Some(doing.clone());
        p.said = None;
        let spawned = nova_jobs::spawn("nova-brain-plugin-change", wake, move || {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let ran = cli.run(&profile, &PathBuf::from(folder), &args);
            let _ = tx.send(Msg::Done(doing, parse::outcome(&ran.out, &ran.why())));
        });
        if let Err(err) = spawned {
            self.projects.kit.plugins.doing = None;
            self.projects.kit.plugins.said = Some(Said { ok: false, text: err.to_string() });
        }
    }

    /// Take in what the CLI answered; true when something did.
    pub(crate) fn take_plugins(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.projects.kit.plugins.rx.try_recv() {
            changed = true;
            self.took_plugins(msg);
        }
        // What the CLI listed stands over a reading of the files that came after it.
        let folder = self.session_folder();
        let kit = &mut self.projects.kit;
        if let (Some((f, listed)), Some((g, found))) = (&kit.plugins.listed, &mut kit.found) {
            if *f == folder && *g == folder && found.plugins != *listed {
                found.plugins = listed.clone();
                changed = true;
            }
        }
        changed
    }

    fn took_plugins(&mut self, msg: Msg) {
        let p = &mut self.projects.kit.plugins;
        match msg {
            Msg::Listed { folder, plugins, scopes, markets, needs } => {
                p.listing = false;
                if let Some(plugins) = plugins {
                    p.listed = Some((folder, plugins));
                    p.scopes = scopes;
                    p.needs = needs;
                }
                if markets.is_some() {
                    p.markets = markets;
                }
            }
            Msg::Catalog(c) => {
                p.cataloging = false;
                p.catalog = Some(c);
            }
            Msg::Staged { id, package, accept, entry } => {
                p.doing = None;
                match package {
                    Err(why) => p.said = Some(Said { ok: false, text: why }),
                    Ok(package) => {
                        let mut args: Vec<String> = ["plugin", "install", &id, "-s", "user", "--json"].map(String::from).to_vec();
                        if let Some(sha) = accept {
                            args.extend(["--accept-command".to_string(), sha]);
                        }
                        let then = Box::new(move |app: &mut BrainApp| app.plugin_change(Doing::Install(id), args));
                        self.guard_needing(package, entry, then);
                    }
                }
            }
            Msg::Done(doing, outcome) => {
                p.doing = None;
                p.said = Some(Said { ok: outcome.ok, text: outcome.message });
                if matches!(doing, Doing::AddMarket(_) | Doing::RemoveMarket(_) | Doing::UpdateMarket(_)) {
                    p.catalog = None;
                }
                if outcome.ok {
                    if let Doing::AddMarket(_) = doing {
                        self.projects.kit.form.clear(super::form::Field::Market);
                    }
                    if self.projects.kit.open {
                        self.read_kit();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
