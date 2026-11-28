// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How «Программы» shows a program, as data: rules that hide one, rename it
//! or give it another icon, each about one `.desktop` file and, if they
//! say so, only for an entry of that name or while a path exists. NovaOS's own rules come first
//! ([`builtin`]), the user's after them ([`super::store`]); a later rule
//! wins over an earlier one.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Rule {
    /// The `.desktop` file it is about: `steam.desktop`.
    pub app: String,
    /// Only for an entry that calls itself this (`Name=`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub named: Option<String>,
    /// Only while this path exists; `~/` is the home folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// Hidden from «Программы» (`true`), or shown though an earlier rule hides it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// An icon of the theme (`steam`) or a file (`~/` is the home folder);
    /// empty: none, a letter tile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

impl Rule {
    /// It changes nothing.
    pub fn is_empty(&self) -> bool {
        self.hide.is_none() && self.name.is_none() && self.icon.is_none()
    }
}

/// The icon Steam unpacks for itself on its first start.
const STEAM_ICON: &str = "~/.local/share/icons/hicolor/256x256/apps/steam.png";

/// NovaOS's rules: (file, for an entry so named, while a path exists, hide, name, icon).
#[allow(clippy::type_complexity)] // a table of rules as data: a row is read by position, a struct per row would only add names
const BUILTIN: &[(&str, Option<&str>, Option<&str>, Option<bool>, Option<&str>, Option<&str>)] = &[
    // foot is NovaOS's terminal; its client and server only make sense
    // next to a running server.
    ("foot.desktop", None, None, None, Some("Терминал"), None),
    ("footclient.desktop", None, None, Some(true), None, None),
    ("foot-server.desktop", None, None, Some(true), None, None),
    // NovaOS has its own terminal.
    ("debian-xterm.desktop", None, None, Some(true), None, None),
    ("debian-uxterm.desktop", None, None, Some(true), None, None),
    ("xterm.desktop", None, None, Some(true), None, None),
    ("uxterm.desktop", None, None, Some(true), None, None),
    // Ubuntu's `steam-installer` calls Steam «Install Steam» with a picture
    // of boxes (its command starts Steam once it is set up): «Steam» with a
    // letter tile, and Steam's real icon once it has unpacked itself.
    // Steam's own `steam.desktop` in the user's folder wins.
    ("steam.desktop", Some("Install Steam"), None, None, Some("Steam"), Some("")),
    ("steam.desktop", Some("Install Steam"), Some(STEAM_ICON), None, None, Some(STEAM_ICON)),
];

pub fn builtin() -> Vec<Rule> {
    BUILTIN
        .iter()
        .map(|(app, named, when, hide, name, icon)| Rule {
            app: (*app).into(),
            named: named.map(Into::into),
            when: when.map(Into::into),
            hide: *hide,
            name: name.map(Into::into),
            icon: icon.map(Into::into),
        })
        .collect()
}

/// What the rules make of one program.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    pub hidden: bool,
    pub name: Option<String>,
    pub icon: Option<String>,
}

/// The look of `.desktop` file `app`, whose entry calls itself `named`,
/// under `rules`; `exists` tells whether a rule's path is there.
pub fn look(rules: &[Rule], app: &str, named: &str, exists: impl Fn(&Path) -> bool) -> Look {
    let mut look = Look::default();
    for rule in rules.iter().filter(|r| r.app == app) {
        if rule.named.as_deref().is_some_and(|n| n != named) || rule.when.as_deref().is_some_and(|w| !exists(&nova_paths::xdg::expand_tilde(w))) {
            continue;
        }
        if let Some(hide) = rule.hide {
            look.hidden = hide;
        }
        if let Some(name) = &rule.name {
            look.name = Some(name.clone());
        }
        if let Some(icon) = &rule.icon {
            look.icon = Some(if icon.starts_with("~/") { nova_paths::xdg::expand_tilde(icon).to_string_lossy().into_owned() } else { icon.clone() });
        }
    }
    look
}

/// The user's rules with `app` hidden or shown: a rule of their own says so
/// unless NovaOS's rules (`by_default`, what they make of it) already do.
/// Rules left empty go.
pub fn set_hidden(user: &mut Vec<Rule>, app: &str, hidden: bool, by_default: bool) {
    let hide = (hidden != by_default).then_some(hidden);
    match user.iter_mut().find(|r| r.app == app && r.when.is_none()) {
        Some(rule) => rule.hide = hide,
        None if hide.is_some() => user.push(Rule { app: app.into(), hide, ..Default::default() }),
        None => {}
    }
    // An older rule of the user's for a condition must not undo the choice.
    for rule in user.iter_mut().filter(|r| r.app == app && r.when.is_some()) {
        rule.hide = None;
    }
    user.retain(|r| !r.is_empty());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_paths(_: &Path) -> bool {
        false
    }

    #[test]
    fn novaos_renames_its_terminal_and_hides_the_others() {
        let rules = builtin();
        assert_eq!(look(&rules, "foot.desktop", "Foot", no_paths).name.as_deref(), Some("Терминал"));
        for app in ["footclient.desktop", "foot-server.desktop", "debian-xterm.desktop", "debian-uxterm.desktop"] {
            assert!(look(&rules, app, "XTerm", no_paths).hidden, "{app}");
        }
        assert_eq!(look(&rules, "org.gimp.GIMP.desktop", "GIMP", no_paths), Look::default());
    }

    #[test]
    fn steams_installer_entry_is_called_steam() {
        let rules = builtin();
        let installer = look(&rules, "steam.desktop", "Install Steam", no_paths);
        assert_eq!((installer.name.as_deref(), installer.icon.as_deref()), (Some("Steam"), Some("")), "the boxes give way to a letter tile");
        assert_eq!(look(&rules, "steam.desktop", "Steam", no_paths), Look::default(), "Steam's own entry keeps its icon");
        let unpacked = look(&rules, "steam.desktop", "Install Steam", |p| p.ends_with(".local/share/icons/hicolor/256x256/apps/steam.png"));
        let icon = unpacked.icon.expect("an icon");
        assert!(icon.ends_with("/.local/share/icons/hicolor/256x256/apps/steam.png") && !icon.starts_with('~'), "Steam's own icon once it is there: {icon}");
        assert_eq!(unpacked.name.as_deref(), Some("Steam"));
    }

    #[test]
    fn a_rule_may_wait_for_a_path() {
        let rules = [Rule { app: "a.desktop".into(), when: Some("~/.a/ready".into()), hide: Some(true), ..Default::default() }];
        assert!(!look(&rules, "a.desktop", "A", no_paths).hidden);
        assert!(look(&rules, "a.desktop", "A", |p| p.ends_with(".a/ready")).hidden);
    }

    #[test]
    fn a_later_rule_wins() {
        let mut rules = builtin();
        rules.push(Rule { app: "debian-xterm.desktop".into(), hide: Some(false), ..Default::default() });
        rules.push(Rule { app: "foot.desktop".into(), name: Some("Foot".into()), icon: Some("utilities-terminal".into()), ..Default::default() });
        assert!(!look(&rules, "debian-xterm.desktop", "XTerm", no_paths).hidden);
        let foot = look(&rules, "foot.desktop", "Foot", no_paths);
        assert_eq!((foot.name.as_deref(), foot.icon.as_deref()), (Some("Foot"), Some("utilities-terminal")));
    }

    #[test]
    fn the_user_keeps_only_what_differs_from_novaos() {
        let mut user = Vec::new();
        set_hidden(&mut user, "gimp.desktop", true, false);
        assert_eq!(user, vec![Rule { app: "gimp.desktop".into(), hide: Some(true), ..Default::default() }]);
        set_hidden(&mut user, "gimp.desktop", false, false);
        assert!(user.is_empty(), "shown as by default: no rule left");
        set_hidden(&mut user, "debian-xterm.desktop", false, true);
        assert_eq!(user[0].hide, Some(false), "shown though NovaOS hides it");
        user.push(Rule { app: "x.desktop".into(), when: Some("/x".into()), hide: Some(true), name: Some("X".into()), ..Default::default() });
        set_hidden(&mut user, "x.desktop", false, false);
        assert_eq!(user.iter().filter(|r| r.app == "x.desktop").map(|r| r.hide).collect::<Vec<_>>(), [None], "the name stays, the hiding goes");
    }

    #[test]
    fn rules_have_a_stable_shape() {
        let rule = Rule { app: "steam.desktop".into(), named: Some("Install Steam".into()), name: Some("Steam".into()), ..Default::default() };
        let text = serde_json::to_string(&rule).unwrap();
        assert_eq!(text, r#"{"app":"steam.desktop","named":"Install Steam","name":"Steam"}"#);
        assert_eq!(serde_json::from_str::<Rule>(r#"{"app":"a.desktop","hide":true,"colour":"red"}"#).unwrap().hide, Some(true));
    }
}
