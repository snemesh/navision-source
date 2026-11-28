// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a plugin needs on the machine to work: the programs its language
//! servers run (`lspServers` of its `plugin.json`, its `.lsp.json`, or its
//! marketplace's entry — where most of claude-plugins-official keep them),
//! whether Claude Code finds each, and how to make it find one it does not:
//! install it by the user's own tool, with no root where there is one
//! (`rustup component add rust-analyzer`), else the system's package (root:
//! shown, not run); or link one that is installed off `PATH` (`~/go/bin`)
//! into `~/.local/bin`, which the agents' `PATH` has.
//! Blocking (the disk, `PATH`, a process): off a window's thread.

use crate::stop::{run, tail, Stop};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where a program is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// On `PATH`: Claude Code runs it.
    Here(PathBuf),
    /// Installed in a folder of the user's tools that `PATH` lacks
    /// (`~/.cargo/bin`, `~/go/bin`…): Claude Code does not find it.
    Aside(PathBuf),
    No,
}

/// A program a plugin's server runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    /// The server's name in the plugin (`rust-analyzer`).
    pub server: String,
    /// The program it runs (`rust-analyzer`).
    pub program: String,
    pub found: Found,
    /// How to make Claude Code find it; `None`: here already, or no way known.
    pub install: Option<Install>,
}

impl Need {
    /// Claude Code finds it.
    pub fn ok(&self) -> bool {
        matches!(self.found, Found::Here(_))
    }
}

/// Commands that put a program where Claude Code finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    /// Run one after another (a program and its arguments each).
    pub steps: Vec<Vec<String>>,
    /// It needs root: shown for the user to run, not run by the window.
    pub root: bool,
}

impl Install {
    /// The commands as a person types them.
    pub fn line(&self) -> String {
        let sudo = if self.root { "sudo " } else { "" };
        self.steps.iter().map(|s| format!("{sudo}{}", s.join(" "))).collect::<Vec<_>>().join(" && ")
    }
}

/// How each known server program is installed: the tools that do it with
/// no root, in order, and their arguments; the system package as the last
/// way (root). From the plugins' own READMEs (claude-plugins-official, 2026-11).
type Recipe = (&'static str, &'static [(&'static str, &'static [&'static str])], Option<&'static str>);
const RECIPES: [Recipe; 12] = [
    ("rust-analyzer", &[("rustup", &["component", "add", "rust-analyzer"])], Some("rust-analyzer")),
    ("pyright-langserver", &[("pipx", &["install", "pyright"])], None),
    ("typescript-language-server", &[], None),
    ("gopls", &[("go", &["install", "golang.org/x/tools/gopls@latest"])], Some("gopls")),
    ("clangd", &[], Some("clangd")),
    ("intelephense", &[], None),
    ("ruby-lsp", &[("gem", &["install", "--user-install", "ruby-lsp"])], None),
    ("csharp-ls", &[("dotnet", &["tool", "install", "--global", "csharp-ls"])], None),
    ("lua-language-server", &[], Some("lua-language-server")),
    ("jdtls", &[], None),
    ("kotlin-lsp", &[], None),
    ("sourcekit-lsp", &[], None),
];

/// Folders of the user's tools, under the home: where rustup, `go
/// install` and `dotnet tool` put programs, which a `PATH` may lack.
const ASIDE: [&str; 3] = [".cargo/bin", "go/bin", ".dotnet/tools"];

/// The programs the plugin at `root` needs, with `entry` — its
/// marketplace's entry, when it was installed from one — read too.
pub fn of_plugin(root: &Path, entry: Option<&Value>) -> Vec<Need> {
    of_plugin_with(root, entry, &locate)
}

fn of_plugin_with(root: &Path, entry: Option<&Value>, locate: &dyn Fn(&str) -> Found) -> Vec<Need> {
    let read = |p: &Path| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let manifest = read(&root.join(".claude-plugin/plugin.json")).map(|m| m["lspServers"].clone());
    let own = read(&root.join(".lsp.json"));
    let from_entry = entry.map(|e| e["lspServers"].clone());
    let mut out: Vec<Need> = Vec::new();
    for servers in [manifest, own, from_entry].into_iter().flatten() {
        for need in of_servers(&servers, locate) {
            if !out.iter().any(|n| n.program == need.program) {
                out.push(need);
            }
        }
    }
    out
}

/// The programs of an `lspServers` object; `locate` says where a program
/// (a recipe's tool too) is.
pub(crate) fn of_servers(servers: &Value, locate: &dyn Fn(&str) -> Found) -> Vec<Need> {
    let Some(servers) = servers.as_object() else { return Vec::new() };
    servers
        .iter()
        .filter_map(|(name, s)| {
            let command = s["command"].as_str()?.trim();
            // The program's own name: a path names it by its file.
            let program = Path::new(command).file_name()?.to_str()?.to_string();
            let found = if command.contains('/') {
                if Path::new(command).is_file() { Found::Here(command.into()) } else { Found::No }
            } else {
                locate(&program)
            };
            let install = match &found {
                Found::Here(_) => None,
                Found::Aside(at) => Some(link(at, &program)),
                Found::No => recipe(&program, locate),
            };
            Some(Need { server: name.clone(), program, found, install })
        })
        .collect()
}

/// How to install `program` here: the first recipe whose tool is found,
/// else its system package (root).
fn recipe(program: &str, locate: &dyn Fn(&str) -> Found) -> Option<Install> {
    let (_, tools, system) = RECIPES.iter().find(|(p, _, _)| *p == program)?;
    for (tool, args) in tools.iter() {
        if let Found::Here(at) | Found::Aside(at) = locate(tool) {
            let step = std::iter::once(at.to_string_lossy().into_owned()).chain(args.iter().map(|a| a.to_string())).collect();
            return Some(Install { steps: vec![step], root: false });
        }
    }
    system.map(|pkg| Install { steps: vec![["apt", "install", pkg].map(String::from).to_vec()], root: true })
}

/// A link to `at` in `~/.local/bin`, which the agents' `PATH` has.
fn link(at: &Path, program: &str) -> Install {
    let to = home().join(".local/bin").join(program);
    Install { steps: vec![vec!["ln".into(), "-s".into(), at.to_string_lossy().into_owned(), to.to_string_lossy().into_owned()]], root: false }
}

fn home() -> PathBuf {
    nova_paths::xdg::home()
}

/// Where `name` is on this machine. A rustup proxy (`~/.cargo/bin/rust-analyzer`
/// is one before its component is added, and fails when run) counts as no program.
pub fn locate(name: &str) -> Found {
    let found = match crate::outside::find(name) {
        Some(at) => Found::Here(at),
        None => match ASIDE.iter().map(|d| home().join(d).join(name)).find(|p| p.is_file()) {
            Some(at) => Found::Aside(at),
            None => Found::No,
        },
    };
    match &found {
        Found::Here(at) | Found::Aside(at) if name != "rustup" && proxy_without_component(at, name) => Found::No,
        _ => found,
    }
}

/// `at` is rustup itself under another name (a hard link beside `rustup`),
/// and rustup has no `name` in its toolchain.
fn proxy_without_component(at: &Path, name: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    let rustup = at.with_file_name("rustup");
    let same = match (std::fs::metadata(at), std::fs::metadata(&rustup)) {
        (Ok(a), Ok(r)) => a.ino() == r.ino() && a.dev() == r.dev(),
        _ => false,
    };
    // `rustup which` reads its own files and answers at once.
    same && !Command::new(&rustup).args(["which", name]).output().is_ok_and(|o| o.status.success())
}

/// Run `install` (with no root) and say what came of it: the program
/// found then, linked into `~/.local/bin` when it went aside. Long work
/// (rustup or go fetch over the network): waits as long as it runs, `stop` calls it off.
pub fn install(need: &Need, stop: &Stop) -> Result<Found, String> {
    let Some(install) = need.install.as_ref() else { return Err(crate::words::nothing_to_install(&need.program)) };
    if install.root {
        return Err(crate::words::needs_root(&install.line()));
    }
    for step in &install.steps {
        let (program, args) = step.split_first().ok_or_else(|| crate::words::nothing_to_install(&need.program))?;
        let mut c = Command::new(program);
        c.args(args);
        let out = run(c, Vec::new(), stop)?;
        if !out.status.success() {
            let said = if out.stderr.is_empty() { &out.stdout } else { &out.stderr };
            return Err(format!("{}: {}", step.join(" "), tail(said, 400)));
        }
    }
    match locate(&need.program) {
        Found::Aside(at) => {
            let to = home().join(".local/bin").join(&need.program);
            std::fs::create_dir_all(home().join(".local/bin")).map_err(|e| e.to_string())?;
            std::os::unix::fs::symlink(&at, &to).map_err(|e| format!("{}: {e}", to.display()))?;
            Ok(Found::Here(to))
        }
        Found::No => Err(crate::words::still_not_found(&need.program)),
        here => Ok(here),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(dir: &str) -> impl Fn(&str) -> Found + '_ {
        move |p| Found::Here(PathBuf::from(format!("{dir}/{p}")))
    }

    /// rust-analyzer-lsp of claude-plugins-official with no rust-analyzer
    /// but rustup here (seen live 2026-11-13): it needs the program, and it
    /// comes with no root.
    #[test]
    fn a_language_server_s_program_is_found_or_offered() {
        let servers = json!({ "rust-analyzer": { "command": "rust-analyzer", "extensionToLanguage": { ".rs": "rust" } } });
        let rustup_only = |p: &str| if p == "rustup" { at("/h/.cargo/bin")(p) } else { Found::No };
        let needs = of_servers(&servers, &rustup_only);
        assert_eq!(needs.len(), 1);
        assert!(!needs[0].ok());
        let install = needs[0].install.as_ref().expect("a way to install it");
        assert_eq!((install.line().as_str(), install.root), ("/h/.cargo/bin/rustup component add rust-analyzer", false));
        // No rustup: the system's package, with root, shown.
        let none = of_servers(&servers, &|_| Found::No);
        assert_eq!(none[0].install.as_ref().map(Install::line).as_deref(), Some("sudo apt install rust-analyzer"));
        // Here already: nothing to do.
        let here = of_servers(&servers, &at("/usr/bin"));
        assert!(here[0].ok() && here[0].install.is_none());
        // An unknown program: needed, no recipe.
        let odd = of_servers(&json!({ "x": { "command": "/opt/x/bin/x-ls" } }), &|_| Found::No);
        assert_eq!((odd[0].program.as_str(), odd[0].install.is_none(), odd[0].ok()), ("x-ls", true, false));
    }

    /// Installed where `PATH` does not look (`~/go/bin`): Claude Code does
    /// not find it, and a link into `~/.local/bin` makes it.
    #[test]
    fn a_program_installed_off_the_path_is_linked() {
        let servers = json!({ "gopls": { "command": "gopls" } });
        let aside = |p: &str| if p == "gopls" { Found::Aside("/h/go/bin/gopls".into()) } else { Found::No };
        let need = &of_servers(&servers, &aside)[0];
        assert!(!need.ok());
        let line = need.install.as_ref().map(Install::line).unwrap();
        assert!(line.starts_with("ln -s /h/go/bin/gopls ") && line.ends_with("/.local/bin/gopls"), "{line}");
    }

    #[test]
    fn the_entry_s_servers_count_as_the_plugin_s_own() {
        let root = crate::files::tests::folder("needs");
        crate::files::tests::put(&root, &[(".claude-plugin/plugin.json", br#"{"name":"clangd-lsp"}"#)]);
        let entry = json!({ "name": "clangd-lsp", "lspServers": { "clangd": { "command": "clangd" } } });
        let needs = of_plugin_with(&root, Some(&entry), &|_| Found::No);
        assert_eq!(needs.len(), 1);
        assert_eq!((needs[0].program.as_str(), needs[0].ok()), ("clangd", false));
        assert!(of_plugin_with(&root, None, &|_| Found::No).is_empty(), "a plugin with no servers needs nothing");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The real look-up: a rustup proxy whose component is missing is no
    /// program; a program that is not anywhere is not found.
    #[test]
    fn a_rustup_proxy_without_its_component_is_no_program() {
        assert_eq!(locate("nova-vet-no-such-program"), Found::No);
        let root = crate::files::tests::folder("proxy");
        crate::files::tests::put(&root, &[("rustup", b"#!/bin/sh\nexit 1\n")]);
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join("rustup"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::hard_link(root.join("rustup"), root.join("rust-analyzer")).unwrap();
        assert!(proxy_without_component(&root.join("rust-analyzer"), "rust-analyzer"), "`rustup which` fails: no component");
        std::fs::write(root.join("other"), "x").unwrap();
        assert!(!proxy_without_component(&root.join("other"), "other"), "a program of its own");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_root_install_is_not_run() {
        let need = Need {
            server: "clangd".into(),
            program: "clangd".into(),
            found: Found::No,
            install: Some(Install { steps: vec![vec!["apt".into(), "install".into(), "clangd".into()]], root: true }),
        };
        let err = install(&need, &Stop::new()).unwrap_err();
        assert!(err.contains("sudo apt install clangd"), "{err}");
    }
}
