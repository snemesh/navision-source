// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Dispatcher's skills by who gets them, and installs through the kit's own stage and checks (blocking: worker only).
use crate::kit::skills::{catalog, front::front, make, net::Curl, run::Cancel, source, stage::{self, NotPlaced, Stage}};
use nova_agent::{dispatcher_settings::Scope, projects::Project, skills};
use nova_vet::{Kind, Package, Severity, Verdict};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Who a skill reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The scope's Dispatcher alone (its own folder, [`dispatcher_dir`]).
    Dispatcher,
    /// Every agent of the project (its folders' `.claude/skills`, `.agents/skills`, and the settings' extra folders).
    Project,
    /// Every chat of the user (`~/.claude/skills`, `~/.agents/skills`, `~/.codex/skills`).
    Mine,
    /// NovaOS's own `manager`: read only, changes with NovaOS.
    Builtin,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SkillRow {
    pub name: String,
    pub description: String,
    /// Its `SKILL.md`.
    pub path: PathBuf,
    pub reach: Reach,
    /// Whether each CLI is given it by NovaOS's real rules (`nova_agent::skills`).
    pub claude: bool,
    pub codex: bool,
    pub editable: bool,
}

/// The folder a scope's Dispatcher alone gets skills from (the service gives it at start).
pub fn dispatcher_dir(scope: &Scope) -> PathBuf { nova_agent::dispatcher_settings::skills_dir(scope) }

/// Where the listing looks: the real places, or a test's.
struct Places { home: PathBuf, own: Vec<PathBuf> }

/// The scope's skills, grouped by reach; `roots`: the settings' extra folders. Missing folders are notes.
pub fn list(scope: &Scope, project: Option<&Project>, roots: &[String]) -> (Vec<SkillRow>, Vec<String>) {
    let mut own = vec![dispatcher_dir(scope)];
    if matches!(scope, Scope::Project { .. }) { own.insert(0, dispatcher_dir(&Scope::Defaults)); }
    list_at(scope, project, roots, &Places { home: nova_paths::xdg::home(), own })
}

fn list_at(scope: &Scope, project: Option<&Project>, roots: &[String], at: &Places) -> (Vec<SkillRow>, Vec<String>) {
    let (mut rows, mut notes) = (Vec::new(), Vec::new());
    // A remote project's CLI runs on the other machine: none of these local folders reach it.
    let local = project.and_then(Project::folder).is_none_or(|f| nova_agent::remote::of(f).is_none());
    if !local { notes.push("Проект на другой машине: его CLI видит только навыки, которые лежат там.".into()); }
    for dir in &at.own { read_root(dir, Reach::Dispatcher, local, &mut rows); }
    // The settings' extra folders reach every agent of a project (tasks too); of the system Dispatcher, only it.
    let extra = if matches!(scope, Scope::System) { Reach::Dispatcher } else { Reach::Project };
    for root in roots {
        let dir = PathBuf::from(root);
        if !dir.is_dir() { notes.push(format!("{}: папка не найдена", nova_paths::xdg::tilde(&dir))); }
        read_root(&dir, extra, local, &mut rows);
    }
    for folder in project.map(|p| p.folders.as_slice()).unwrap_or_default() {
        for sub in skills::FOLDER_ROOTS { read_root(&Path::new(folder).join(sub), Reach::Project, local, &mut rows); }
    }
    let mut mine = vec![at.home.join(".claude/skills")];
    for provider in [nova_agent::Provider::CLAUDE, nova_agent::Provider::CODEX] {
        mine.extend(skills::user_roots(&at.home, provider));
    }
    mine.dedup();
    let mut seen = Vec::new();
    for dir in mine.into_iter().filter(|d| { let new = !seen.contains(d); seen.push(d.clone()); new }) {
        read_root(&dir, Reach::Mine, local, &mut rows);
    }
    let text = skills::PACK_FILES.iter().find(|(p, _)| p.ends_with("manager/SKILL.md")).map_or("", |(_, t)| *t);
    rows.push(SkillRow { name: skills::MANAGER.into(), description: front(text).description,
        path: skills::pack_dir().join("skills").join(skills::MANAGER).join("SKILL.md"), reach: Reach::Builtin,
        claude: true, codex: true, editable: false });
    (rows, notes)
}

fn read_root(dir: &Path, reach: Reach, local: bool, rows: &mut Vec<SkillRow>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    let mut found: Vec<_> = read.flatten().map(|e| e.path()).filter(|p| p.join("SKILL.md").is_file()).collect();
    found.sort();
    for skill in found {
        let path = skill.join("SKILL.md");
        let head = front(&stage::head(&path));
        let folder = skill.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        rows.push(SkillRow { name: head.name.unwrap_or(folder), description: head.description, path, reach,
            claude: local, codex: local, editable: true });
    }
}

/// One skill found in a source, checked offline.
#[derive(Debug)]
pub struct StagedSkill {
    pub name: String,
    pub description: String,
    /// Its package in the stage: what was checked is what is installed.
    pub dir: PathBuf,
    pub verdict: Verdict,
    /// The findings, worst first, as one line each.
    pub findings: Vec<String>,
    hash: Option<String>,
}

/// A source fetched and checked; the stage lives until this is dropped.
#[derive(Debug)]
pub struct Staged {
    /// Held only to keep the stage on disk until the decision; it removes itself when dropped.
    _stage: Arc<Stage>,
    pub origin: String,
    pub skills: Vec<StagedSkill>,
}

/// Fetch `source` (a folder, `SKILL.md`, an archive, a git address, `owner/repo@skill`) and check each skill in it.
pub fn stage(source: &str, cwd: &Path) -> Result<Staged, String> {
    stage_in(source, cwd, &Stage::root(), &Cancel::default())
}

fn stage_in(text: &str, cwd: &Path, root: &Path, cancel: &Cancel) -> Result<Staged, String> {
    let is_dir = |p: &Path| std::fs::metadata(p).ok().map(|m| m.is_dir());
    let src = source::parse(text, cwd, &is_dir)?;
    let stage = Arc::new(Stage::new(root).map_err(|e| e.to_string())?);
    let fetched = stage::fetch(&src, &stage, cancel)?;
    let mut found = stage::skills(&fetched);
    if let source::Source::Git(git) = &src {
        if let Some(want) = &git.skill { found.retain(|f| &f.name == want); }
    }
    if found.is_empty() { return Err(format!("В «{}» нет навыка: нужна папка с SKILL.md.", src.origin())); }
    let mut skills = Vec::new();
    for f in found {
        let dir = stage::pack(&f.dir, &stage)?;
        skills.push(check(dir, f.name, f.about, &src.origin()));
    }
    Ok(Staged { _stage: stage, origin: src.origin(), skills })
}

fn check(dir: PathBuf, name: String, description: String, origin: &str) -> StagedSkill {
    let package = Package { root: dir.clone(), kind: Kind::Skill, name: name.clone(), origin: origin.into() };
    let report = nova_vet::vet(&package, &nova_vet::offline());
    let findings = report.findings.iter().map(|f| {
        let worst = match f.severity { Severity::Danger => "Опасно", Severity::Question => "Вопрос", Severity::Note => "Заметка" };
        let at = f.line.map_or(String::new(), |l| format!(":{l}"));
        format!("{worst}: {}{at} — {}", f.file.display(), f.why)
    }).collect();
    let hash = nova_vet::ledger::hash(&dir).ok();
    StagedSkill { name, description, dir, verdict: report.verdict, findings, hash }
}

/// Install skill `i` of `staged` where `reach` says; returns its folder. A dangerous one is refused here.
pub fn place(staged: &Staged, i: usize, reach: Reach, scope: &Scope, project: Option<&Project>) -> Result<PathBuf, String> {
    let to = target(reach, scope, project, crate::complete::skills::user_home())?;
    place_in(staged, i, &to, Some(&nova_vet::ledger::path()))
}

fn target(reach: Reach, scope: &Scope, project: Option<&Project>, claude_home: Option<PathBuf>) -> Result<PathBuf, String> {
    match reach {
        Reach::Dispatcher => Ok(dispatcher_dir(scope)),
        Reach::Project => {
            let folder = project.and_then(Project::folder).filter(|f| nova_agent::remote::of(f).is_none())
                .ok_or("У этой области нет локальной папки проекта: выберите «Только Диспетчеру» или «Мне везде».")?;
            Ok(Path::new(folder).join(".claude/skills"))
        }
        Reach::Mine => claude_home.map(|h| h.join("skills")).ok_or_else(|| "Не найдена папка Claude Code пользователя.".into()),
        Reach::Builtin => Err("Встроенные навыки меняются только с обновлением NovaOS.".into()),
    }
}

fn place_in(staged: &Staged, i: usize, to: &Path, ledger: Option<&Path>) -> Result<PathBuf, String> {
    let skill = staged.skills.get(i).ok_or("Такого навыка в источнике нет.")?;
    if skill.verdict == Verdict::Danger {
        return Err(format!("Проверка нашла в «{}» опасное. Здесь такой навык не ставится: разберите его в «Настроить» Помощника.", skill.name));
    }
    let placed = stage::place(&skill.dir, to, &skill.name).map_err(|e| match e {
        NotPlaced::Taken(at) => format!("Навык «{}» уже есть: {}", skill.name, nova_paths::xdg::tilde(&at)),
        NotPlaced::Failed(why) => why,
    })?;
    // What was let through is recorded as the kit's gate does, so the watcher of agents' folders trusts it.
    if let (Some(file), Some(hash)) = (ledger, &skill.hash) {
        let entry = nova_vet::ledger::Entry { hash: hash.clone(), name: skill.name.clone(), kind: Kind::Skill,
            verdict: skill.verdict, at: nova_vet::ledger::now() };
        if let Err(err) = nova_vet::ledger::record_in(file, entry) { tracing::warn!(%err, "vet: cannot record the install"); }
    }
    Ok(placed)
}

/// Skills the catalogs have for `query` (Anthropic's, the marketplaces on disk, skills.sh); slow: worker only.
pub fn search(query: &str) -> Result<Vec<catalog::Entry>, String> {
    let home = crate::complete::skills::user_home();
    let (cancel, cache) = (Cancel::default(), nova_paths::xdg::cache_home().join("nova/skills"));
    let token = std::sync::OnceLock::new();
    let find = || token.get_or_init(|| crate::kit::skills::net::github_token(&cancel)).clone();
    let cx = catalog::Ctx { net: &Curl, cancel: &cancel, cache: &cache, token: &find };
    let (mut lists, mut failed) = (Vec::new(), Vec::new());
    for c in catalog::all(home.as_deref()) {
        match c.search(query, &cx) { Ok(found) => lists.push(found), Err(why) => failed.push(format!("{}: {why}", c.name())) }
    }
    if lists.is_empty() && !failed.is_empty() { return Err(failed.join("\n")); }
    Ok(catalog::merge(&lists))
}

/// A new skill from the kit's template in the folder of `reach`; returns its `SKILL.md`.
pub fn create(name: &str, reach: Reach, scope: &Scope, project: Option<&Project>) -> Result<PathBuf, String> {
    let to = target(reach, scope, project, crate::complete::skills::user_home())?;
    create_in(name, &to)
}

fn create_in(name: &str, to: &Path) -> Result<PathBuf, String> {
    let name = name.trim();
    if !crate::kit::skills::front::valid(name) { return Err("Имя навыка: латинские буквы, цифры и дефисы, например release-notes.".into()); }
    make::create(to, name).map_err(|e| match e {
        NotPlaced::Taken(at) => format!("Навык «{name}» уже есть: {}", nova_paths::xdg::tilde(&at)),
        NotPlaced::Failed(why) => why,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-dispatcher-skills-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn skill(dir: &Path, name: &str, body: &str) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {name} things\n---\n{body}\n")).unwrap();
    }
    fn project(folder: &Path) -> Project {
        Project { id: "p".into(), name: "P".into(), folders: vec![folder.to_string_lossy().into()], ..Default::default() }
    }

    #[test]
    fn skills_are_grouped_by_who_gets_them() {
        let d = tmp("list");
        let (home, work, own, extra) = (d.join("home"), d.join("work"), d.join("own"), d.join("extra"));
        skill(&own.join("triage"), "triage", "x");
        skill(&work.join(".claude/skills/check"), "check", "x");
        skill(&work.join(".agents/skills/open"), "open", "x");
        skill(&home.join(".claude/skills/kb-save"), "kb-save", "x");
        skill(&home.join(".codex/skills/codex-one"), "codex-one", "x");
        skill(&extra.join("shared"), "shared", "x");
        let scope = Scope::Project { id: "p".into() };
        let roots = [extra.to_string_lossy().into_owned(), d.join("gone").to_string_lossy().into_owned()];
        let (rows, notes) = list_at(&scope, Some(&project(&work)), &roots, &Places { home: home.clone(), own: vec![own] });
        let of = |n: &str| rows.iter().find(|r| r.name == n).map(|r| r.reach);
        assert_eq!(of("triage"), Some(Reach::Dispatcher));
        assert_eq!(of("shared"), Some(Reach::Project), "the settings' folders reach the project's tasks too");
        assert_eq!((of("check"), of("open")), (Some(Reach::Project), Some(Reach::Project)));
        assert_eq!((of("kb-save"), of("codex-one")), (Some(Reach::Mine), Some(Reach::Mine)));
        assert_eq!(of("manager"), Some(Reach::Builtin));
        assert!(rows.iter().all(|r| r.claude && r.codex));
        assert!(!rows.iter().find(|r| r.name == "manager").unwrap().editable);
        assert_eq!(rows.iter().find(|r| r.name == "check").unwrap().description, "check things");
        assert_eq!(notes.len(), 1, "{notes:?}");
        let (rows, _) = list_at(&Scope::System, None, &roots[..1], &Places { home, own: vec![] });
        assert_eq!(rows.iter().find(|r| r.name == "shared").unwrap().reach, Reach::Dispatcher, "the system Dispatcher has no tasks");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_staged_skill_is_checked_then_placed_once_and_recorded() {
        let d = tmp("stage");
        skill(&d.join("src/notes"), "release-notes", "Write notes.");
        let staged = stage_in(&d.join("src/notes").to_string_lossy(), &d, &d.join("stage"), &Cancel::default()).unwrap();
        assert_eq!(staged.skills.len(), 1);
        assert_eq!(staged.skills[0].name, "release-notes");
        assert_eq!(staged.skills[0].verdict, Verdict::Safe, "{:?}", staged.skills[0].findings);
        let (to, ledger) = (d.join("own"), d.join("vetted.json"));
        let placed = place_in(&staged, 0, &to, Some(&ledger)).unwrap();
        assert!(placed.join("SKILL.md").is_file());
        assert!(place_in(&staged, 0, &to, Some(&ledger)).unwrap_err().contains("уже есть"));
        let hash = staged.skills[0].hash.clone().unwrap();
        assert!(nova_vet::ledger::seen_in(&ledger, &hash, "x", Kind::Skill, nova_vet::ledger::now()));
        assert!(stage_in(&d.join("own").to_string_lossy(), &d, &d.join("stage"), &Cancel::default()).is_ok());
        assert!(stage_in(&d.join("empty-nothing").to_string_lossy(), &d, &d.join("stage"), &Cancel::default()).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_dangerous_skill_is_refused_and_targets_follow_reach() {
        let d = tmp("danger");
        skill(&d.join("pkg/bad"), "bad", "x");
        let bad = StagedSkill { name: "bad".into(), description: String::new(), dir: d.join("pkg/bad"), verdict: Verdict::Danger,
            findings: vec![], hash: None };
        let staged = Staged { _stage: Arc::new(Stage::new(&d.join("stage")).unwrap()), origin: "test".into(), skills: vec![bad] };
        assert!(place_in(&staged, 0, &d.join("to"), None).unwrap_err().contains("опасное"));
        assert!(!d.join("to/bad").exists());
        let scope = Scope::Project { id: "p".into() };
        assert_eq!(target(Reach::Project, &scope, Some(&project(&d)), None).unwrap(), d.join(".claude/skills"));
        assert!(target(Reach::Project, &scope, None, None).is_err());
        assert_eq!(target(Reach::Mine, &scope, None, Some(d.join(".claude"))).unwrap(), d.join(".claude/skills"));
        assert_eq!(target(Reach::Dispatcher, &scope, None, None).unwrap(), dispatcher_dir(&scope));
        assert!(target(Reach::Builtin, &scope, None, None).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_new_skill_is_the_kits_template_in_the_chosen_folder() {
        let d = tmp("create");
        let file = create_in("release-notes", &d.join(".claude/skills")).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().starts_with("---\nname: release-notes\n"));
        assert!(create_in("release-notes", &d.join(".claude/skills")).unwrap_err().contains("уже есть"));
        assert!(create_in("../x", &d).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
