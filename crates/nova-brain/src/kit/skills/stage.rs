// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A skill on its way in: fetched into a staging folder of its own (never
//! where Claude Code loads skills from), its skills found there, its files
//! listed for the person to see, and — once the gate let it through —
//! copied whole into `.claude/skills/<name>` under a hidden name and
//! renamed into place, so a half-copied skill is never loaded and a name
//! taken meanwhile is never overwritten.
//!
//! Everything here blocks (disk, `git`): run it on a job's thread.

use super::front::{front, slug, valid};
use super::run::{run, said, Cancel};
use super::source::{Git, Source};
use super::words;
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

/// How deep a fetched tree is searched for skills, as `npx skills`
/// (vercel-labs/skills `findSkillDirs`): a repository keeps them a few
/// folders down (`plugins/<p>/skills/<s>`), and a tree is not walked whole.
const DEPTH: usize = 5;
/// Folders that never hold a skill and may be huge.
const SKIP: [&str; 5] = ["node_modules", ".git", "dist", "build", "__pycache__"];
/// Files a skill's package is shown to run: by extension, else by a `#!`.
const SCRIPTS: [&str; 14] = ["sh", "bash", "zsh", "fish", "py", "js", "mjs", "cjs", "ts", "rb", "pl", "php", "ps1", "bat"];

/// A staging folder, removed (on a thread of its own) when dropped.
#[derive(Debug)]
pub struct Stage {
    pub dir: PathBuf,
}

impl Stage {
    /// A new empty one under `root` (the cache's `skills/stage`); the
    /// folders left there by windows that are gone are removed first.
    pub fn new(root: &Path) -> io::Result<Stage> {
        static N: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(root)?;
        sweep(root);
        let dir = root.join(format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir)?;
        Ok(Stage { dir })
    }

    /// Where the window keeps them.
    pub fn root() -> PathBuf {
        nova_paths::xdg::cache_home().join("nova/skills/stage")
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let dir = std::mem::take(&mut self.dir);
        // A clone may be large: never on the window's thread.
        let _ = std::thread::Builder::new().name("nova-brain-skill-rm".into()).spawn(move || {
            let _ = fs::remove_dir_all(&dir);
        });
    }
}

/// Remove stage folders whose window (`<pid>-<n>`) is no longer running.
fn sweep(root: &Path) {
    let Ok(read) = fs::read_dir(root) else { return };
    for e in read.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let pid = name.split('-').next().and_then(|p| p.parse::<u32>().ok());
        if pid.is_some_and(|p| p != std::process::id() && !Path::new(&format!("/proc/{p}")).exists()) {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// Bring `source` into `stage`; returns the folder to look for skills in.
/// A folder on this computer is looked at where it is: only the skill
/// chosen in it is copied in ([`pack`]).
pub fn fetch(source: &Source, stage: &Stage, cancel: &Cancel) -> Result<PathBuf, String> {
    let into = stage.dir.join("in");
    fs::create_dir(&into).map_err(|e| e.to_string())?;
    let p = nova_files::ops::Progress::default();
    let report = match source {
        Source::Folder(dir) => return Ok(dir.clone()),
        Source::Archive(file) => {
            let name = file.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            // A `.skill` is a zip by another name (claude.ai's export).
            let file = if name.ends_with(".skill") {
                let zip = stage.dir.join("skill.zip");
                std::os::unix::fs::symlink(file, &zip).map_err(|e| e.to_string())?;
                zip
            } else {
                file.clone()
            };
            nova_files::ops::extract(&file, &into, &p)
        }
        Source::Git(git) => {
            clone(git, &into.join("repo"), cancel)?;
            return within(&into.join("repo"), git.sub.as_deref());
        }
    };
    if let Some((path, err)) = report.failed.first() {
        return Err(format!("{}: {err}", nova_paths::xdg::tilde(path)));
    }
    Ok(into)
}

/// The skill in `dir` as the package the gate checks: in the stage
/// already (an archive's, a clone's), else copied into it — what is
/// checked is what is installed, whatever happens to `dir` meanwhile.
pub fn pack(dir: &Path, stage: &Stage) -> Result<PathBuf, String> {
    if dir.starts_with(&stage.dir) {
        return Ok(dir.to_path_buf());
    }
    let into = stage.dir.join("pkg");
    let _ = fs::remove_dir_all(&into);
    fs::create_dir(&into).map_err(|e| e.to_string())?;
    let report = nova_files::ops::copy_into(&[dir.to_path_buf()], &into, &nova_files::ops::Progress::default());
    match (report.failed.first(), report.done.first()) {
        (Some((path, err)), _) => Err(format!("{}: {err}", nova_paths::xdg::tilde(path))),
        (None, Some(made)) => Ok(made.clone()),
        (None, None) => Err(words::failed().into()),
    }
}

/// `root` joined with `sub` (a path inside a repository): never outside it.
pub fn within(root: &Path, sub: Option<&str>) -> Result<PathBuf, String> {
    let Some(sub) = sub.filter(|s| !s.is_empty()) else { return Ok(root.to_path_buf()) };
    let rel = Path::new(sub);
    if !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(words::not_a_source(sub));
    }
    let dir = root.join(rel);
    // A link of the repository's on the way would lead out of it: the
    // folder must be inside it as the disk resolves it, not only by name.
    let inside = match (fs::canonicalize(root), fs::canonicalize(&dir)) {
        (Ok(r), Ok(d)) => d.starts_with(r),
        _ => false,
    };
    match fs::symlink_metadata(&dir) {
        Ok(m) if m.is_dir() && inside => Ok(dir),
        _ => Err(words::not_in_repo(sub)),
    }
}

/// A shallow clone of `git` into `into`; only `sparse` (a folder of it)
/// is checked out when given, so one skill of a big repository costs its
/// own files. Waits as long as `git` runs (a big repository takes
/// minutes); a cancel kills it.
pub fn clone(git: &Git, into: &Path, cancel: &Cancel) -> Result<(), String> {
    let sparse = git.sub.as_deref().filter(|s| !s.is_empty());
    let mut cmd = git_cmd();
    cmd.args(["clone", "--quiet", "--depth", "1", "--no-recurse-submodules"]);
    if sparse.is_some() {
        cmd.args(["--filter=blob:none", "--sparse"]);
    }
    if let Some(b) = &git.branch {
        cmd.arg("--branch").arg(b);
    }
    cmd.arg("--").arg(&git.url).arg(into);
    check(run(cmd, b"", cancel)?)?;
    if let Some(sub) = sparse {
        let mut cmd = git_cmd();
        cmd.arg("-C").arg(into).args(["sparse-checkout", "set", "--no-cone", "--"]).arg(format!("/{}/", sub.trim_matches('/')));
        check(run(cmd, b"", cancel)?)?;
    }
    Ok(())
}

/// `git` that never asks a person (no terminal here), runs no hook and
/// takes only the usual transports.
fn git_cmd() -> Command {
    let mut cmd = Command::new("git");
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "true")
        .env("SSH_ASKPASS", "true")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .env("GIT_ALLOW_PROTOCOL", "https:http:ssh:git:file")
        .args(["-c", "core.hooksPath=/dev/null", "-c", "advice.detachedHead=false"]);
    cmd
}

fn check(ran: super::run::Ran) -> Result<(), String> {
    if ran.ok { Ok(()) } else { Err(said("git", &ran)) }
}

/// A skill found in a fetched tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub dir: PathBuf,
    /// Its name as it will be installed: the frontmatter's when it is a
    /// valid one, else its folder's made one.
    pub name: String,
    pub about: String,
}

/// The skills under `root`: itself when it has a `SKILL.md`, else its
/// folders down to [`DEPTH`] (not below a skill found, not through links).
pub fn skills(root: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    if let Some(f) = skill_at(root) {
        return vec![f];
    }
    walk(root, 1, &mut out);
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<Found>) {
    let Ok(read) = fs::read_dir(dir) else { return };
    let mut dirs: Vec<PathBuf> = read
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !SKIP.contains(&e.file_name().to_string_lossy().as_ref()))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for d in dirs {
        match skill_at(&d) {
            Some(f) => out.push(f),
            None if depth < DEPTH => walk(&d, depth + 1, out),
            None => {}
        }
    }
}

fn skill_at(dir: &Path) -> Option<Found> {
    let file = dir.join("SKILL.md");
    if !fs::symlink_metadata(&file).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let text = head(&file);
    let f = front(&text);
    let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = f.name.filter(|n| valid(n)).unwrap_or_else(|| slug(&folder));
    Some(Found { dir: dir.to_path_buf(), name, about: f.description })
}

/// The first bytes of a file, enough for a frontmatter.
pub fn head(file: &Path) -> String {
    use std::io::Read;
    /// A frontmatter is a few lines; a description at most 1024 characters (the spec).
    const HEAD: u64 = 16 << 10;
    let mut bytes = Vec::new();
    if let Ok(f) = fs::File::open(file) {
        let _ = f.take(HEAD).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// One file of a package, as the preview lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    /// Its path in the package.
    pub path: String,
    pub size: u64,
    /// It runs: a script by its extension or its `#!`, or it may be executed.
    pub script: bool,
}

/// Is a file named `name`, starting with `head`, with mode `mode`, a program?
pub fn is_script(name: &str, head: &[u8], mode: u32) -> bool {
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    ext.is_some_and(|e| SCRIPTS.contains(&e.as_str())) || head.starts_with(b"#!") || mode & 0o111 != 0
}

/// The files of the package in `dir`, scripts first.
pub fn files(dir: &Path) -> Vec<File> {
    fn go(root: &Path, dir: &Path, out: &mut Vec<File>) {
        let Ok(read) = fs::read_dir(dir) else { return };
        for e in read.flatten() {
            let Ok(meta) = fs::symlink_metadata(e.path()) else { continue };
            if meta.is_dir() {
                go(root, &e.path(), out);
                continue;
            }
            use std::io::Read;
            use std::os::unix::fs::PermissionsExt;
            let mut start = [0u8; 2];
            let n = fs::File::open(e.path()).and_then(|mut f| f.read(&mut start)).unwrap_or(0);
            let path = e.path().strip_prefix(root).unwrap_or(&e.path()).to_string_lossy().into_owned();
            let script = meta.is_file() && is_script(&path, &start[..n], meta.permissions().mode());
            out.push(File { path, size: meta.len(), script });
        }
    }
    let mut out = Vec::new();
    go(dir, dir, &mut out);
    sort_files(&mut out);
    out
}

/// Scripts first, then by path.
pub fn sort_files(files: &mut [File]) {
    files.sort_by(|a, b| b.script.cmp(&a.script).then_with(|| a.path.cmp(&b.path)));
}

/// Why a skill was not placed.
#[derive(Debug, PartialEq)]
pub enum NotPlaced {
    /// A skill of that name is there already.
    Taken(PathBuf),
    Failed(String),
}

/// Copy the skill in `from` to `<skills>/<name>`: under a hidden name
/// first, then renamed into place with no overwrite (a name taken
/// meanwhile is refused, not replaced).
pub fn place(from: &Path, skills: &Path, name: &str) -> Result<PathBuf, NotPlaced> {
    let fail = |e: io::Error| NotPlaced::Failed(e.to_string());
    // A name is one folder's: never a path out of `skills`.
    if !valid(name) {
        return Err(NotPlaced::Failed(words::bad_name().into()));
    }
    let to = skills.join(name);
    if fs::symlink_metadata(&to).is_ok() {
        return Err(NotPlaced::Taken(to));
    }
    fs::create_dir_all(skills).map_err(fail)?;
    let tmp = skills.join(format!(".{name}.nova-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir(&tmp).map_err(fail)?;
    let copied = nova_files::ops::copy_into(&[from.to_path_buf()], &tmp, &nova_files::ops::Progress::default());
    let result = match (copied.failed.first(), copied.done.first()) {
        (Some((path, err)), _) => Err(NotPlaced::Failed(format!("{}: {err}", nova_paths::xdg::tilde(path)))),
        (None, Some(made)) => rename_new(made, &to).map_err(|e| if e.kind() == io::ErrorKind::AlreadyExists { NotPlaced::Taken(to.clone()) } else { fail(e) }),
        (None, None) => Err(NotPlaced::Failed(words::failed().into())),
    };
    let _ = fs::remove_dir_all(&tmp);
    result.map(|()| to)
}

/// Rename `from` to `to`, failing when `to` exists (`RENAME_NOREPLACE`).
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput));
    let (a, b) = (c(from)?, c(to)?);
    // SAFETY: two NUL-terminated paths that live through the call.
    let r = unsafe { libc::renameat2(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), libc::RENAME_NOREPLACE) };
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nova-brain-skill-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    pub(crate) fn skill(dir: &Path, name: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("SKILL.md"), format!("---\nname: {name}\ndescription: {name} things\n---\n# {name}\n")).unwrap();
    }

    #[test]
    fn skills_are_found_down_a_tree_but_not_below_one() {
        let d = tmp("find");
        skill(&d.join("skills/pdf"), "pdf");
        skill(&d.join("skills/pdf/inner"), "inner");
        skill(&d.join("plugins/x/skills/Docs Kit"), "Not A Valid Name");
        skill(&d.join("node_modules/y"), "y");
        let found = skills(&d);
        let names: Vec<_> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["docs-kit", "pdf"], "the folder's name when the frontmatter's is not one");
        assert_eq!(skills(&d.join("skills/pdf"))[0].about, "pdf things", "a skill's own folder: itself");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_skill_is_placed_whole_and_never_over_another() {
        let d = tmp("place");
        skill(&d.join("from"), "pdf");
        fs::create_dir_all(d.join("from/scripts")).unwrap();
        fs::write(d.join("from/scripts/fill.py"), "print(1)").unwrap();
        let to = place(&d.join("from"), &d.join("skills"), "pdf").unwrap();
        assert!(to.join("scripts/fill.py").is_file() && to.join("SKILL.md").is_file());
        assert_eq!(place(&d.join("from"), &d.join("skills"), "pdf"), Err(NotPlaced::Taken(to.clone())));
        let left: Vec<_> = fs::read_dir(d.join("skills")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, [std::ffi::OsString::from("pdf")], "no hidden copy left");
        assert_eq!(rename_new(&d.join("from"), &to).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert!(matches!(place(&d.join("from"), &d.join("skills"), "../out"), Err(NotPlaced::Failed(_))), "a name is no path");
        assert!(!d.join("out").exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_package_lists_its_scripts_first() {
        let d = tmp("files");
        skill(&d, "x");
        fs::create_dir_all(d.join("bin")).unwrap();
        fs::write(d.join("bin/run"), "#!/bin/sh\necho").unwrap();
        fs::write(d.join("ref.md"), "text").unwrap();
        fs::write(d.join("a.py"), "x").unwrap();
        let list: Vec<_> = files(&d).into_iter().map(|f| (f.path, f.script)).collect();
        assert_eq!(list, [("a.py".into(), true), ("bin/run".into(), true), ("SKILL.md".into(), false), ("ref.md".into(), false)]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn an_archive_cannot_write_outside_its_folder() {
        // A zip whose entry climbs out (zip slip): nothing lands outside the stage.
        let d = tmp("slip");
        let zip = d.join("evil.zip");
        let mut w = Vec::new();
        zip_one(&mut w, "../../escaped.txt", b"pwned");
        fs::write(&zip, w).unwrap();
        let stage = Stage { dir: d.join("stage") };
        fs::create_dir_all(&stage.dir).unwrap();
        assert!(fetch(&Source::Archive(zip.clone()), &stage, &Cancel::default()).is_err(), "refused");
        assert!(!d.join("escaped.txt").exists() && !d.parent().unwrap().join("escaped.txt").exists());
        // A good one, as `.skill`: its skill is found in the stage.
        let good = d.join("pdf.skill");
        let mut w = Vec::new();
        zip_one(&mut w, "pdf/SKILL.md", b"---\nname: pdf\ndescription: d\n---\n");
        fs::write(&good, w).unwrap();
        let stage = Stage { dir: d.join("stage2") };
        fs::create_dir_all(&stage.dir).unwrap();
        let root = fetch(&Source::Archive(good), &stage, &Cancel::default()).unwrap();
        assert_eq!(skills(&root).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["pdf"]);
        drop(stage);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_path_in_a_repository_stays_in_it() {
        let d = tmp("within");
        fs::create_dir_all(d.join("skills/pdf")).unwrap();
        assert_eq!(within(&d, Some("skills/pdf")), Ok(d.join("skills/pdf")));
        assert!(within(&d, Some("../x")).is_err() && within(&d, Some("/etc")).is_err() && within(&d, Some("nope")).is_err());
        std::os::unix::fs::symlink("/etc", d.join("out")).unwrap();
        assert!(within(&d, Some("out/ssh")).is_err(), "not out through a link");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_git_repository_is_cloned_with_one_folder_of_it() {
        let d = tmp("git");
        let repo = d.join("repo");
        skill(&repo.join("skills/pdf"), "pdf");
        skill(&repo.join("skills/docx"), "docx");
        let g = |args: &[&str]| {
            let ok = Command::new("git").arg("-C").arg(&repo).args(args).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap().status.success();
            assert!(ok, "{args:?}");
        };
        g(&["init", "-q", "-b", "main"]);
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "skills"]);
        let url = format!("file://{}", repo.display());
        let stage = Stage { dir: d.join("stage") };
        fs::create_dir_all(&stage.dir).unwrap();
        let git = Git { url, branch: Some("main".into()), sub: Some("skills/pdf".into()), skill: None };
        let root = fetch(&Source::Git(git), &stage, &Cancel::default()).unwrap();
        assert_eq!(skills(&root).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["pdf"]);
        assert!(!stage.dir.join("in/repo/skills/docx").exists(), "only the folder asked for");
        let bad = Git { url: d.join("none").display().to_string(), ..Git::default() };
        let stage2 = Stage { dir: d.join("stage2") };
        fs::create_dir_all(&stage2.dir).unwrap();
        assert!(fetch(&Source::Git(bad), &stage2, &Cancel::default()).unwrap_err().starts_with("git: "));
        drop((stage, stage2));
        let _ = fs::remove_dir_all(&d);
    }

    /// A zip of one stored file named `name`.
    fn zip_one(out: &mut Vec<u8>, name: &str, data: &[u8]) {
        let mut crc = flate2::Crc::new();
        crc.update(data);
        let crc = crc.sum();
        let le16 = |v: u16| v.to_le_bytes();
        let le32 = |v: u32| v.to_le_bytes();
        let n = name.len() as u16;
        let len = data.len() as u32;
        let mut local = Vec::new();
        for part in [&le32(0x0403_4b50)[..], &le16(20), &le16(0), &le16(0), &le16(0), &le16(0), &le32(crc), &le32(len), &le32(len), &le16(n), &le16(0)] {
            local.extend_from_slice(part);
        }
        local.extend_from_slice(name.as_bytes());
        local.extend_from_slice(data);
        let at = local.len() as u32;
        let mut central = Vec::new();
        for part in [&le32(0x0201_4b50)[..], &le16(20), &le16(20), &le16(0), &le16(0), &le16(0), &le16(0), &le32(crc), &le32(len), &le32(len), &le16(n)] {
            central.extend_from_slice(part);
        }
        for part in [&le16(0)[..], &le16(0), &le16(0), &le16(0), &le32(0), &le32(0)] {
            central.extend_from_slice(part);
        }
        central.extend_from_slice(name.as_bytes());
        let size = central.len() as u32;
        out.extend_from_slice(&local);
        out.extend_from_slice(&central);
        for part in [&le32(0x0605_4b50)[..], &le16(0), &le16(0), &le16(1), &le16(1), &le32(size), &le32(at), &le16(0)] {
            out.extend_from_slice(part);
        }
    }
}
