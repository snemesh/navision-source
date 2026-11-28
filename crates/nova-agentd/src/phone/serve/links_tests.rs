// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_agent::wire::Entry;
use nova_phone::app::media::MediaKind;

/// A home with a project in it, the journals beside it, and the session 7 whose agent said `words` (seq, text).
struct Stand { root: PathBuf, home: PathBuf, project: PathBuf, journals: PathBuf, store: MediaStore }
impl Stand {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nova-phone-links-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, journals) = (root.join("home"), root.join("journals"));
        let project = home.join("projects/shop");
        for d in [project.join("docs"), project.join(".git"), home.join(".ssh"), journals.clone()] { std::fs::create_dir_all(d).unwrap(); }
        let store = MediaStore::open(root.join("media"), true).unwrap();
        Self { root, home, project, journals, store }
    }
    fn file(&self, at: &Path, bytes: &[u8]) -> PathBuf { std::fs::write(at, bytes).unwrap(); at.to_path_buf() }
    fn said(&self, words: &[(u64, &str)]) {
        let line = |(seq, text): &(u64, &str)| {
            let event = serde_json::json!({"type": "text", "data": {"id": "m", "delta": text}});
            let item: Item = serde_json::from_value(serde_json::json!({"type": "agent", "event": event})).unwrap();
            serde_json::to_string(&Entry { seq: *seq, at: 0, item }).unwrap()
        };
        let user = serde_json::json!({"seq": 1, "at": 0, "item": {"type": "user", "text": "`docs/SPEC-OLD.md`"}}).to_string();
        let journal: Vec<String> = std::iter::once(user).chain(words.iter().map(line)).chain(["{\"torn".into()]).collect();
        std::fs::write(self.journals.join("7.jsonl"), journal.join("\n")).unwrap();
    }
    fn reach(&self) -> Reach { Reach::new(&self.project.to_string_lossy(), &[], &self.home).unwrap() }
    fn links(&self) -> Vec<(u64, String)> {
        links(&self.journals, 7, Some(&self.reach())).unwrap().into_iter().map(|l| (l.entry, l.text)).collect()
    }
    fn open(&self, entry: u64, text: &str) -> Result<FileRef, MediaError> {
        open(&self.store, [7; 32], &self.journals, 7, Some(&self.reach()), (entry, text), [entry as u8; 32])
    }
}
impl Drop for Stand { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }

#[test]
fn a_relative_code_span_and_absolute_markdown_links_are_the_links_of_the_agents_words() {
    let s = Stand::new("found");
    s.file(&s.project.join("docs/SPEC-OLD.md"), b"# Spec");
    let shot = s.file(&s.home.join("shot one.png"), b"png");
    let plan = s.file(&s.home.join("plan.md"), b"plan");
    s.said(&[(3147, "Описание проекта готово: `docs/SPEC-OLD.md`, 1933 строки; `docs/SPEC-NEW.md` ещё пишется."),
        (3150, &format!("Снимок — [здесь](<{}>), план — [план]({}), сайт — [nova](https://nova.dev).", shot.display(), plan.display()))]);
    assert_eq!(s.links(), [(3150, "здесь".to_string()), (3150, "план".into()), (3147, "docs/SPEC-OLD.md".into())],
        "newest entry first; a name not on disk, an address and the user's own words are no links");
}

/// A journal holding one entry twice (session 618 on the live computer: the same `seq` written again) tells the phone
/// of each span once: a span twice is an answer the contract refuses, and then none of the session's links open.
#[test]
fn an_entry_the_journal_holds_twice_gives_its_links_once() {
    let s = Stand::new("entry-twice");
    let video = s.file(&s.home.join("ru-web.mp4"), b"mp4");
    let words = format!("Файлы:\n- {} — облегчённая версия.", video.display());
    s.said(&[(360, &words), (360, &words)]);
    assert_eq!(s.links(), [(360, video.display().to_string())]);
    assert!(s.open(360, &video.display().to_string()).is_ok());
}

#[test]
fn what_the_policy_keeps_from_a_phone_is_never_listed_and_never_opened() {
    let s = Stand::new("policy");
    let key = s.file(&s.home.join(".ssh/config"), b"Host *");
    let env = s.file(&s.project.join(".env"), b"TOKEN=1");
    let git = s.file(&s.project.join(".git/config"), b"[core]");
    let pem = s.file(&s.project.join("server.pem"), b"-----BEGIN");
    let big = s.project.join("big.log");
    File::create(&big).unwrap().set_len(FILE_MAX + 1).unwrap();
    s.file(&s.project.join("empty.txt"), b"");
    let outside = s.file(&s.root.join("outside.txt"), b"not home");
    s.file(&s.project.join("docs/ok.md"), b"ok");
    let text = format!("[ssh]({}) [env]({}) [git]({}) [pem]({}) `big.log` `empty.txt` [папка]({}) [вне]({}) `docs/ok.md`",
        key.display(), env.display(), git.display(), pem.display(), s.project.join("docs").display(), outside.display());
    s.said(&[(9, &text)]);
    assert_eq!(s.links(), [(9, "docs/ok.md".to_string())], "only a regular, visible, non-secret file of the session or the home");
    for refused in ["ssh", "env", "git", "pem", "empty.txt", "папка", "вне"] {
        assert_eq!(s.open(9, refused), Err(MediaError::NotFound), "{refused}");
    }
    assert_eq!(s.open(9, "big.log"), Err(MediaError::TooLarge));
    assert!(s.open(9, "docs/ok.md").is_ok());
}

#[test]
fn open_finds_only_a_span_of_that_very_entry() {
    let s = Stand::new("key");
    s.file(&s.project.join("docs/a.md"), b"a");
    s.said(&[(5, "см. `docs/a.md`"), (6, "и ещё текст")]);
    assert!(s.open(5, "docs/a.md").is_ok());
    assert_eq!(s.open(6, "docs/a.md"), Err(MediaError::NotFound), "another entry does not name it");
    assert_eq!(s.open(5, "docs/b.md"), Err(MediaError::NotFound), "not a span of the entry");
    assert_eq!(s.open(5, "см."), Err(MediaError::NotFound), "words of the entry that are no link");
    assert_eq!(s.open(1, "docs/SPEC-OLD.md"), Err(MediaError::NotFound), "the user's own message is no agent's words");
    assert_eq!(s.open(99, "docs/a.md"), Err(MediaError::NotFound));
}

#[test]
fn a_text_naming_two_files_in_one_entry_is_no_link() {
    let s = Stand::new("twice");
    let (a, b) = (s.file(&s.home.join("a.md"), b"a"), s.file(&s.home.join("b.md"), b"b"));
    s.said(&[(4, &format!("[тут]({}) и [тут]({}), а [это]({})", a.display(), b.display(), a.display()))]);
    assert_eq!(s.links(), [(4, "это".to_string())]);
    assert_eq!(s.open(4, "тут"), Err(MediaError::NotFound));
}

#[test]
fn an_opened_file_downloads_as_it_was_at_open() {
    let s = Stand::new("snapshot");
    let doc = s.file(&s.project.join("docs/SPEC-OLD.md"), "# Описание проекта\n".as_bytes());
    s.said(&[(3147, "Готово: `docs/SPEC-OLD.md`")]);
    let file = s.open(3147, "docs/SPEC-OLD.md").unwrap();
    assert_eq!((file.manifest.name.as_str(), file.manifest.kind), ("SPEC-OLD.md", MediaKind::File));
    std::fs::write(&doc, b"changed afterwards").unwrap();
    let (manifest, bytes) = s.store.read([7; 32], file.blob, 0, 4096).unwrap();
    assert_eq!(bytes, "# Описание проекта\n".as_bytes(), "the copy taken at Open");
    assert_eq!(manifest.sha256, nova_phone::app::digest(&bytes), "its manifest's hash is of those bytes");
    assert_eq!(s.store.read([8; 32], file.blob, 0, 4096).map(|_| ()), Err(MediaError::NotFound), "another scope's");
    assert!(s.store.files([7; 32]).unwrap().contains(&file));
    let again = s.open(3147, "docs/SPEC-OLD.md").unwrap();
    assert_ne!(again.manifest.sha256, file.manifest.sha256, "opened again: the file as it is now");
}

#[test]
fn a_link_to_a_secret_is_refused_and_one_through_a_symlink_is_judged_by_where_it_leads() {
    let s = Stand::new("link");
    let key = s.file(&s.home.join(".ssh/id_ed25519"), b"KEY");
    std::os::unix::fs::symlink(&key, s.project.join("docs/notes.md")).unwrap();
    std::os::unix::fs::symlink(s.home.join(".ssh"), s.project.join("docs/ssh")).unwrap();
    s.said(&[(2, "`docs/notes.md` и `docs/ssh/id_ed25519`")]);
    assert!(s.links().is_empty());
    assert_eq!(s.open(2, "docs/notes.md"), Err(MediaError::NotFound));
    assert_eq!(s.open(2, "docs/ssh/id_ed25519"), Err(MediaError::NotFound));
}

#[test]
fn a_session_folder_in_the_homes_hidden_ones_or_as_wide_as_the_home_is_none() {
    let s = Stand::new("roots");
    let worktree = s.project.join(".nova/worktrees/s1");
    std::fs::create_dir_all(&worktree).unwrap();
    let config = s.home.join(".config/app");
    std::fs::create_dir_all(&config).unwrap();
    let in_tree = s.file(&worktree.join("a.md"), b"a");
    let in_config = s.file(&config.join("settings.json"), b"{}");
    let at = |cwd: &Path| Reach::new(&cwd.to_string_lossy(), &[], &s.home).unwrap();
    assert!(at(&worktree).file(&in_tree).is_ok(), "a task's worktree is its session's folder");
    assert!(at(&s.project).file(&in_tree).is_err(), "hidden below the project's folder");
    assert!(at(&config).file(&in_config).is_err(), "a session in ~/.config does not open it");
    assert!(at(Path::new("/")).file(&in_config).is_err(), "`/` is no session folder");
    assert!(Reach::new("ssh://build-node/~/projects/x", &[], &s.home).is_none(), "another host's files are not here");
}

#[test]
fn secret_names_are_recognised() {
    for n in [".env", ".env.local", "id_rsa", "id_ed25519.pub", "server.pem", "cert.p12", "api_key.txt", "Secrets.yaml", "github-token",
        "passwords.kdbx", "credentials.json", "login.keychain-db", "release.jks"] {
        assert!(secret(n), "{n}");
    }
    for n in ["SPEC-OLD.md", "plan.pdf", "main.rs", "Cargo.toml", "shot.png"] { assert!(!secret(n), "{n}"); }
}
