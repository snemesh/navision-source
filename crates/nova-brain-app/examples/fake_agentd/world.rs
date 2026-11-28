// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The canned world: sessions, journals, clients and watchers, and the
//! pieces the conversations are built from.

use super::*;

/// `text` in pieces of about `n` bytes, cut at character boundaries.
pub(crate) fn pieces(text: &str, n: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let mut end = (at + n).min(text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        out.push(&text[at..end]);
        at = end;
    }
    out
}

pub(crate) struct World {
    pub(crate) sessions: Vec<SessionInfo>,
    pub(crate) journals: HashMap<u64, Vec<Entry>>,
    pub(crate) pending: HashMap<u64, Vec<String>>,
    /// Client id → sessions it is attached to, and where its lines go.
    pub(crate) clients: HashMap<u64, (HashSet<u64>, mpsc::Sender<String>)>,
    pub(crate) next_id: u64,
    pub(crate) piece: Duration,
    /// `--rhythm FILE`: the rich answer in a recorded stream's pieces, each
    /// after its recorded gap (bursts and pauses of a real model), not evenly.
    pub(crate) rhythm: Vec<(Duration, usize)>,
    /// The canned conversation is in: entries from now on are stamped with
    /// the clock (a voice conversation speaks only what came after it began).
    pub(crate) live: bool,
    /// Clients that asked to [`Request::Watch`]: they hear every new summary.
    pub(crate) watchers: HashSet<u64>,
    /// Windows following the session list (`listing.rs`).
    pub(crate) listing: super::listing::Followers,
    /// The CLIs' own sessions ([`super::history`]).
    pub(crate) pasts: Vec<nova_agent::history::Past>,
    /// The user's projects (`projects.rs`), and how many were ever made.
    pub(crate) projects: Vec<nova_agent::projects::Project>,
    pub(crate) made: usize,
    /// Closed sessions: the archive (`Request::Archive`), the latest last.
    pub(crate) archived: Vec<SessionInfo>,
    pub(crate) finished_archived: HashSet<(String, u64)>,
    /// When the limits were last read from «the provider» (`usage.rs`); 0: only heard.
    pub(crate) limits_read: i64,
}

impl World {
    pub(crate) fn summary(&self) -> Summary {
        let count = |state| self.sessions.iter().filter(|s| s.state == state).count();
        Summary {
            sessions: self.sessions.len(),
            working: count(State::Working),
            waiting: count(State::Waiting), user_desk: 0,
        }
    }
    /// The subscription's limits, as the service keeps them by account
    /// (`usage.rs`): the demo account's week is 37% used and starts over in
    /// three days, its Fable week 81%.
    pub(crate) fn limits(&self) -> Vec<nova_agent::wire::AccountLimits> {
        vec![super::usage::limits(self.limits_read)]
    }

    pub(crate) fn info(&mut self, id: u64) -> Option<&mut SessionInfo> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    /// Add `item` to the journal of `id` and send it to every attached client.
    /// `join`: a piece of the last entry (same seq).
    pub(crate) fn push(&mut self, id: u64, item: Item, join: bool) {
        let journal = self.journals.entry(id).or_default();
        let seq = match (join, journal.last()) {
            (true, Some(last)) => last.seq,
            (_, last) => last.map_or(1, |e| e.seq + 1),
        };
        let at = if self.live {
            now_ms()
        } else {
            1_790_000_000_000 + seq as i64 * 1000
        };
        let entry = Entry { seq, at, item };
        match journal.last_mut() {
            Some(last) if join && last.seq == seq => {
                if let Some((_, _, piece)) = entry.item.piece() {
                    last.item.extend(piece);
                }
            }
            _ => journal.push(entry.clone()),
        }
        let line = serde_json::to_string(&Message::Entry { id, entry }).unwrap();
        for (attached, tx) in self.clients.values() {
            if attached.contains(&id) {
                let _ = tx.send(line.clone());
            }
        }
    }

    /// Set the state of `id`, and tell the watchers (the top bar) the new counts.
    pub(crate) fn set_state(&mut self, id: u64, state: State) {
        let before = self.summary();
        if let Some(s) = self.info(id) {
            s.state = state;
        }
        self.tell_listed();
        let summary = self.summary();
        if summary != before {
            let line = serde_json::to_string(&Message::Summary { summary }).unwrap();
            for (client, (_, tx)) in &self.clients {
                if self.watchers.contains(client) {
                    let _ = tx.send(line.clone());
                }
            }
        }
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub(crate) fn agent(event: Event) -> Item {
    Item::Agent { event }
}

pub(crate) fn session(
    id: u64,
    provider: Provider,
    cwd: &str,
    model: Option<&str>,
    title: &str,
    state: State,
) -> SessionInfo {
    SessionInfo { goal: None, talk: false,
        remote: None,
        account: None,
        id,
        provider,
        cwd: cwd.into(),
        model: model.map(Into::into),
        autonomy: Autonomy::Ask,
        effort: None,
        profile: None,
        title: title.into(),
        state,
        agent_session: None,
        created: busy(id) - 60_000,
        updated: busy(id),
        plan: None,
        role: Default::default(),
        parent: None, voice_of: None,
        project: None,
        rest: false,
        repeat: None,
        resume_at: None,
        queued: Vec::new(),
        queue_held: false, judging: 0,
        snoozed: None, person_at: None,
        legs: Vec::new(),
        handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
    }
}

/// When session `id` was last busy: minutes, hours, a day, days ago — so the
/// sidebar has its groups by day.
pub(crate) fn busy(id: u64) -> i64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let ago = match id {
        1 | 4 => 5,
        2 => 3 * 60,
        3 => 26 * 60,
        5 => 3 * 24 * 60,
        // The dispatcher, its tasks and chats made now.
        _ => 0,
    };
    now - ago * 60_000
}

/// A plan of `steps`, the first `done` of them done and the next in progress.
pub(crate) fn plan(steps: &[&str], done: usize) -> Item {
    let items = steps
        .iter()
        .enumerate()
        .map(|(i, s)| PlanItem {
            text: s.to_string(),
            status: if i < done {
                PlanStatus::Done
            } else if i == done {
                PlanStatus::InProgress
            } else {
                PlanStatus::Pending
            },
        })
        .collect();
    agent(Event::Plan { items })
}

pub(crate) const OLD_RS: &str = "    #[test]
    pub(crate) fn copies_keep_the_name() {
        let dir = scratch();
        let from = dir.join(\"a.txt\");
        std::fs::write(&from, \"hi\").unwrap();
        let to = copy_into(&from, &dir.join(\"out\")).unwrap();
        assert_eq!(to.file_name(), from.file_name());
        assert!(to.exists());
    }";

pub(crate) const NEW_RS: &str = "    #[test]
    pub(crate) fn copies_keep_the_name_and_take_the_next_free_one() {
        let dir = scratch();
        let from = dir.join(\"a.txt\");
        std::fs::write(&from, \"hi\").unwrap();
        let out = dir.join(\"out\");
        let to = copy_into(&from, &out).unwrap();
        assert_eq!(to.file_name(), from.file_name());
        let again = copy_into(&from, &out).unwrap();
        assert_eq!(again, out.join(\"a-2.txt\"), \"the name is taken: the next free one\");
        assert!(to.exists() && again.exists());
    }";

/// An edit of `path` from `old` to `new`, as Claude's Edit tool gives it.
pub(crate) fn edit(path: &str, old: &str, new: &str) -> Tool {
    Tool::Edit {
        path: path.into(),
        diff: None,
        files: vec![FileDiff::edits(path, &[(old, new)], DIFF_LIMIT)],
    }
}

/// A screenshot-like picture for the user's message in session 4.
pub(crate) fn picture() -> String {
    let dir = std::env::temp_dir().join("nova-fake-agentd");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("ошибка-теста.png");
    let (w, h) = (640u32, 400u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let bar = y < 36;
            let line = !bar && (y - 36) % 28 < 14 && x > 24 && x < 24 + ((y * 7 + 200) % 520);
            let red = !bar && (180..196).contains(&y) && x > 24 && x < 420;
            let c = if bar {
                [44, 48, 66]
            } else if red {
                [220, 70, 70]
            } else if line {
                [120, 128, 150]
            } else {
                [24, 26, 36]
            };
            px.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    let file = std::fs::File::create(&path).expect("the picture");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(&px))
        .expect("write the picture");
    path.to_string_lossy().into_owned()
}
