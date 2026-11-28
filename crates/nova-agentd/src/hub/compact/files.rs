// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The digests' files (`agents/<id>/files/digests/`), read and written on
//! the journal's writer thread, never the actor's: what a digest is made
//! from ([`prepare`]), the digest and its stretch word for word once the
//! model answered ([`write()`]), and what a new session hears of them
//! ([`told`]). The list (`index.json`) is written last and whole: a digest
//! not in it was never made, and its files are written over next time.

use super::super::guard::masked;
use nova_agent::{
    compact::{
        digest::{self, Point},
        head::{self, Chapter},
        index::{Index, Record},
        prompt,
        shape::Shape,
    },
    handoff::parts,
    wire::Entry,
};
use std::path::{Path, PathBuf};

/// The digests' folder in a session's files.
pub const DIR: &str = "digests";
const INDEX: &str = "index.json";

/// The list of digests in `dir`: none yet is an empty one; `Err`: there is
/// one that does not read, which nothing may write over.
pub fn index(dir: &Path) -> Result<Index, String> {
    match std::fs::read(dir.join(INDEX)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", dir.join(INDEX).display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Index::default()),
        Err(e) => Err(format!("{}: {e}", dir.join(INDEX).display())),
    }
}

/// What to make.
pub enum Job {
    /// A digest of the journal after `after`: from its entries when the
    /// actor had them all, else read from `journal`.
    Digest { entries: Option<Vec<Entry>>, after: u64 },
    /// The digests of a level gathered one level up.
    Rollup,
}

/// What the model is asked, and what is kept to write its answer.
pub enum Prepared {
    /// Too little is new to digest, or nothing to gather.
    Nothing,
    /// The list does not read: nothing is made (it would be written over).
    Broken(String),
    /// The list has digest `n` of the journal up to `upto`, past what the
    /// session recorded (the service fell between the two writes): it is
    /// that digest, not a second one of the same seqs, that stands.
    Unrecorded { n: u32, upto: u64 },
    Digest(Piece),
    Rollup(Gather),
}

/// One digest of a stretch of the journal.
pub struct Piece {
    pub prompt: String,
    pub from: u64,
    pub to: u64,
    /// The open points of the state before it, which the check holds it to.
    pub before: Vec<Point>,
    /// The stretch word for word, for its file.
    pub transcript: String,
    /// The journal's last seq: references past it are doubtful.
    pub last_seq: u64,
    /// More of the journal waits for a digest after this one.
    pub more: bool,
}

/// Digests of one level gathered.
pub struct Gather {
    pub prompt: String,
    pub level: u8,
    pub children: Vec<(u32, u64, u64)>,
}

/// Make what the model is asked for `job` in `dir`, the journal at
/// `journal`, of a conversation of `shape`.
pub fn prepare(job: Job, dir: &Path, journal: &Path, shape: &Shape) -> Prepared {
    let index = match index(dir) {
        Ok(index) => index,
        Err(e) => return Prepared::Broken(e),
    };
    match job {
        Job::Digest { entries, after } => digest_of(entries, after, &index, dir, journal, shape),
        Job::Rollup => gather(&index, dir),
    }
}

fn digest_of(entries: Option<Vec<Entry>>, after: u64, index: &Index, dir: &Path, journal: &Path, shape: &Shape) -> Prepared {
    // The list is the one record of what was made, written last; the
    // session's `compaction` follows it, never the other way round.
    if let Some(r) = index.latest().filter(|r| r.to > after) {
        return Prepared::Unrecorded { n: r.n, upto: r.to };
    }
    let entries = entries.unwrap_or_else(|| crate::journal::read(journal).into_iter().filter(|e| e.seq > after).collect());
    let Some(last_seq) = entries.last().map(|e| e.seq) else { return Prepared::Nothing };
    // The tasks' news and the autopilot's record too: the state rests on them (#1589).
    let parts = parts::digested(&entries);
    if parts.len() < prompt::MIN_PARTS {
        return Prepared::Nothing;
    }
    let pieces = prompt::pieces(&parts);
    let first = pieces[0].clone();
    let more = pieces.len() > 1;
    // A piece ends where the next begins, so the digests leave no seq out.
    let to = pieces.get(1).map_or(last_seq, |next| parts[next.start].0 - 1);
    let latest = index.latest().and_then(|r| std::fs::read_to_string(dir.join(&r.file)).ok());
    let before = latest.and_then(|t| digest::parse(&t)).map(|d| d.open).unwrap_or_default();
    let piece = &parts[first];
    let from = after + 1;
    let asked = prompt::question(shape, Some(&before).filter(|b| !b.is_empty()).map(Vec::as_slice), &masked(&prompt::stretch(piece)), from, to);
    let transcript = masked(&prompt::transcript(piece, &journal.display().to_string()));
    Prepared::Digest(Piece { prompt: asked, from, to, before, transcript, last_seq, more })
}

fn gather(index: &Index, dir: &Path) -> Prepared {
    let Some((level, children)) = index.rollup_due() else { return Prepared::Nothing };
    let mut told = Vec::new();
    for n in &children {
        let Some(r) = index.get(*n) else { return Prepared::Nothing };
        let chronicle = std::fs::read_to_string(dir.join(&r.file)).ok().and_then(|t| digest::parse(&t)).map(|d| d.chronicle).unwrap_or_default();
        told.push((r.n, r.from, r.to, chronicle));
    }
    let prompt = prompt::rollup(&told);
    Prepared::Rollup(Gather { prompt, level, children: told.into_iter().map(|(n, from, to, _)| (n, from, to)).collect() })
}

/// Who made a digest and when, for its record and its file's head.
pub struct Made {
    pub by: String,
    pub at: i64,
    /// The CLI session that had the conversation.
    pub session: Option<String>,
}

/// What [`write()`] did: the digest's record, and whether a level now has
/// enough digests to gather ([`Index::rollup_due`]).
pub type Written = Result<(Record, bool), String>;

/// Write the model's `answer` to what was `prepared` into `dir`.
pub fn write(dir: &Path, journal: &Path, prepared: Prepared, answer: &str, made: Made) -> Written {
    let mut index = index(dir)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let n = index.next();
    let record = match prepared {
        Prepared::Digest(piece) => write_digest(dir, journal, n, &index, piece, answer, &made)?,
        Prepared::Rollup(gather) => write_rollup(dir, n, gather, answer, &made)?,
        Prepared::Nothing | Prepared::Broken(_) | Prepared::Unrecorded { .. } => return Err("nothing was asked".into()),
    };
    index.add(record.clone());
    let json = serde_json::to_vec_pretty(&index).map_err(|e| e.to_string())?;
    nova_paths::file::write_atomic(&dir.join(INDEX), &json).map_err(|e| format!("{}: {e}", dir.join(INDEX).display()))?;
    Ok((record, index.rollup_due().is_some()))
}

fn write_digest(dir: &Path, journal: &Path, n: u32, index: &Index, piece: Piece, answer: &str, made: &Made) -> Result<Record, String> {
    let mut read = digest::parse(answer).ok_or("the model's answer has no section of a digest")?;
    let check = digest::check(&piece.before, &mut read, piece.last_seq);
    if !check.restored.is_empty() {
        tracing::warn!(n, restored = ?check.restored, "compact: the digest left points out; the check put them back");
    }
    // Headings with nothing under them tell a new session nothing: the
    // session it would replace is worth more (#1588).
    if read.open.is_empty() && read.closed.is_empty() && read.chronicle.is_empty() {
        return Err("the model's answer is a digest of nothing: no point and no chronicle".into());
    }
    let body = digest::body(&read);
    // What a new session will hear is what is read back from the file: the
    // digest stands only if it reads back as written.
    if digest::parse(&body).map(|d| d.open.len()) != Some(read.open.len()) {
        return Err("the digest does not read back as written".into());
    }
    let file = Index::file_name(0, n);
    let stretch = Index::stretch_name(piece.from, piece.to);
    let before = index.latest().map_or("none: the first digest".to_string(), |r| format!("`{}`", r.file));
    let restored = match check.restored.is_empty() {
        true => "nothing put back".to_string(),
        false => format!("put back {} ({})", check.restored.len(), check.restored.join(", ")),
    };
    let head = format!(
        "# Digest {n} · level 0\n\n- Journal `{}`, seqs #{}–#{}; word for word: `{stretch}`\n- Made {} by {}; the state before: {before}\n\
         - NovaOS's check: {restored}; doubtful references: {}\n- The CLI session it was made in: {}\n\n",
        journal.display(),
        piece.from,
        piece.to,
        when(made.at),
        made.by,
        check.doubtful,
        made.session.as_deref().unwrap_or("none"),
    );
    save(&dir.join(&stretch), &piece.transcript)?;
    save(&dir.join(&file), &masked(&format!("{head}{body}")))?;
    Ok(Record {
        n,
        level: 0,
        from: piece.from,
        to: piece.to,
        children: Vec::new(),
        parent: None,
        file,
        stretch: Some(stretch),
        by: made.by.clone(),
        made: made.at,
        restored: u32::try_from(check.restored.len()).unwrap_or(u32::MAX),
        doubtful: check.doubtful,
        session: made.session.clone(),
    })
}

fn write_rollup(dir: &Path, n: u32, gather: Gather, answer: &str, made: &Made) -> Result<Record, String> {
    let chronicle = answer.trim();
    if chronicle.is_empty() {
        return Err("the model's chronicle is empty".into());
    }
    let level = gather.level + 1;
    let from = gather.children.iter().map(|c| c.1).min().unwrap_or(0);
    let to = gather.children.iter().map(|c| c.2).max().unwrap_or(0);
    let children: Vec<u32> = gather.children.iter().map(|c| c.0).collect();
    let file = Index::file_name(level, n);
    let named: Vec<String> = gather.children.iter().map(|c| format!("digest {} (#{}–#{})", c.0, c.1, c.2)).collect();
    let text = format!(
        "# Digest {n} · level {level}\n\n- Gathers {}: their files are in this folder\n- Made {} by {}\n\n## {}\n{chronicle}\n",
        named.join(", "),
        when(made.at),
        made.by,
        digest::CHRONICLE,
    );
    save(&dir.join(&file), &masked(&text))?;
    let record = Record {
        n,
        level,
        from,
        to,
        children,
        parent: None,
        file,
        stretch: None,
        by: made.by.clone(),
        made: made.at,
        restored: 0,
        doubtful: 0,
        session: None,
    };
    Ok(record)
}

fn save(path: &Path, text: &str) -> Result<(), String> {
    nova_paths::file::write_atomic(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// `at` (ms) as people read it, in UTC.
fn when(at: i64) -> String {
    jiff::Timestamp::from_millisecond(at).map_or_else(|_| at.to_string(), |t| t.strftime("%Y-%m-%d %H:%M UTC").to_string())
}

/// What a new session hears of the digests in `dir` — the state of digest
/// `n` and the chronicle up to its end — with the dispatcher's `tasks`, and
/// the seq it tells the conversation up to. A digest whose file does not
/// read gives way to the newest one before it that does, so the new session
/// hears the journal after that one word for word; `None`: none reads, or
/// the list does not (#1588).
pub fn told(dir: &Path, n: u32, tasks: &[String]) -> Option<(String, u64)> {
    let index = index(dir).ok()?;
    let wanted = index.get(n)?;
    let read = |r: &Record| std::fs::read_to_string(dir.join(&r.file)).ok().and_then(|t| digest::parse(&t));
    let mut earlier: Vec<&Record> = index.records.iter().filter(|r| r.level == 0 && r.to <= wanted.to).collect();
    earlier.sort_by_key(|r| std::cmp::Reverse(r.to));
    let (record, state) = earlier.into_iter().find_map(|r| Some((r, read(r)?.open)))?;
    if record.n != n {
        tracing::warn!(n, instead = record.n, "compact: the digest does not read; an earlier one is told");
    }
    let upto = record.to;
    let chapters: Vec<Chapter> = index
        .cover()
        .iter()
        .filter(|r| r.to <= upto)
        .map(|r| Chapter { n: r.n, level: r.level, from: r.from, to: r.to, chronicle: read(r).map(|d| d.chronicle).unwrap_or_default() })
        .collect();
    let state = digest::state(&state);
    let dir = dir.display().to_string();
    let block = head::block(&head::Digests { n: record.n, upto, state: &state, chapters: &chapters, tasks, dir: &dir });
    Some((block, upto))
}

/// The digests' folder of the session whose files are in `files`.
pub fn dir(files: &Path) -> PathBuf {
    files.join(DIR)
}

#[cfg(test)]
mod time_tests {
    #[test]
    fn a_digests_time_is_utc() {
        assert_eq!(super::when(1_792_888_200_000), "2026-10-25 00:30 UTC");
        assert_eq!(super::when(1_792_888_259_999), "2026-10-25 00:30 UTC", "seconds are left out");
        assert_eq!(super::when(-1), "1969-12-31 23:59 UTC");
        assert_eq!(super::when(i64::MAX), i64::MAX.to_string(), "out of range: the number");
    }
}
