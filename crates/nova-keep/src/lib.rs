// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Protocol of the NovaOS terminal keeper (`nova-keeper`): where its
//! sessions live and what can be asked of them.
//!
//! Every terminal session is a process of its own holding a PTY and the
//! programs in it, so a terminal outlives NovaOS and one session crashes
//! alone. It listens on `<dir>/<id>.sock`; a request is one JSON line, the
//! reply another. The shell inside knows its session from
//! [`SESSION_ENV`]. New fields are `#[serde(default)]`, unknown ones are
//! ignored, so older clients keep working.

pub mod embed;
pub mod fds;
mod folder;
pub mod typing;

pub use folder::{checked_dir, connect, dir, make_dir, peer_uid, trusted};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    time::Duration,
};

/// The variable that names the session to the programs inside it.
pub const SESSION_ENV: &str = "NOVA_TERM_SESSION";
/// The file a session's shell reads a folder from when a folder link is
/// clicked ([`Request::Cd`], `session/bashrc`).
pub const CD_ENV: &str = "NOVA_TERM_CD";
/// How long a session may take to answer a request: it answers from
/// memory at once, so silence this long means it hangs.
pub(crate) const ANSWER_WAIT: Duration = Duration::from_secs(3);

/// The session this process runs in, if any.
pub fn this_session() -> Option<u32> {
    std::env::var(SESSION_ENV).ok()?.parse().ok()
}

pub fn socket(dir: &Path, id: u32) -> PathBuf {
    dir.join(format!("{id}.sock"))
}

/// Session `id`'s file for [`CD_ENV`].
pub fn cd_file(dir: &Path, id: u32) -> PathBuf {
    dir.join(format!("{id}.cd"))
}

/// The session a socket file belongs to.
pub fn id_of(path: &Path) -> Option<u32> {
    path.file_name()?.to_str()?.strip_suffix(".sock")?.parse().ok()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Show the session in the terminal whose tty comes with the request
    /// (SCM_RIGHTS). The reply brings the PTY's master for the keys; the
    /// connection then stays open: the client says `Resize` on SIGWINCH,
    /// the session says `Exited` or `Detached` at the end.
    Attach,
    /// The attached terminal changed size (read from its tty).
    Resize,
    /// The text of the screen and `history` lines above it, wrapped lines
    /// joined.
    Dump {
        #[serde(default)]
        history: usize,
    },
    Info,
    /// End the session: its programs get SIGHUP, as when a terminal closes.
    Kill,
    /// Where the program in front works, and whether the shell waits at its
    /// prompt → [`Reply::Shell`]. A link in the terminal is taken from there.
    Shell,
    /// Take the shell to folder `dir`, as `cd` typed at its prompt would,
    /// keeping what is typed there. Only NovaOS's bash at its prompt can
    /// (`session/bashrc`); anything else is [`Reply::Error`].
    Cd { dir: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    Attached,
    /// Another terminal took the session.
    Detached,
    /// The session's program ended with this status (128 + signal when killed).
    Exited { status: i32 },
    Screen { text: String },
    Info(SessionInfo),
    /// [`Request::Shell`]: the folder of the program in front (the shell's
    /// own when nothing runs), and whether NovaOS's bash waits at its
    /// prompt, so it can take a [`Request::Cd`].
    Shell { cwd: String, at_prompt: bool },
    Done,
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: u32,
    /// The keeper process.
    pub pid: u32,
    /// A terminal shows it now.
    pub attached: bool,
    /// The window title the programs set last.
    #[serde(default)]
    pub title: String,
    /// Whose session it is (`nova-keeper new --owner`): empty for a foot
    /// window's, which `nova-term --restore` reopens; an app that draws
    /// its terminals itself (Помощник: `brain:<folder>`) finds its own by
    /// it, and foot leaves them be.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// The command it was started with, words joined; empty for a shell.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
}

pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    let mut line = serde_json::to_vec(msg).expect("protocol types serialize");
    line.push(b'\n');
    line
}

pub fn decode<'a, T: Deserialize<'a>>(line: &'a [u8]) -> io::Result<T> {
    serde_json::from_slice(line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// One request to session `id` and its reply.
pub fn request(dir: &Path, id: u32, req: &Request) -> io::Result<Reply> {
    let mut stream = connect(dir, id)?;
    stream.set_read_timeout(Some(ANSWER_WAIT))?;
    stream.write_all(&encode(req))?;
    let mut line = Vec::new();
    BufReader::new(stream).read_until(b'\n', &mut line).map_err(|e| match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => io::Error::new(io::ErrorKind::TimedOut, format!("terminal session {id} did not answer in {} s", ANSWER_WAIT.as_secs())),
        _ => e,
    })?;
    decode(&line)
}

/// The last lines of session `id`: the screen and `history` lines above it.
pub fn dump(id: u32, history: usize) -> io::Result<String> {
    match request(&checked_dir()?, id, &Request::Dump { history })? {
        Reply::Screen { text } => Ok(text),
        other => Err(io::Error::other(format!("unexpected reply {other:?}"))),
    }
}

/// Where session `id`'s program in front works, and whether its shell
/// waits at the prompt ([`Request::Shell`]).
pub fn shell(id: u32) -> io::Result<(String, bool)> {
    match request(&checked_dir()?, id, &Request::Shell)? {
        Reply::Shell { cwd, at_prompt } => Ok((cwd, at_prompt)),
        Reply::Error { message } => Err(io::Error::other(message)),
        other => Err(io::Error::other(format!("unexpected reply {other:?}"))),
    }
}

/// Take session `id`'s shell to folder `dir` ([`Request::Cd`]).
pub fn cd(id: u32, dir: &str) -> io::Result<()> {
    match request(&checked_dir()?, id, &Request::Cd { dir: dir.to_string() })? {
        Reply::Done => Ok(()),
        Reply::Error { message } => Err(io::Error::other(message)),
        other => Err(io::Error::other(format!("unexpected reply {other:?}"))),
    }
}

/// End session `id`; a session that is already gone is no error.
pub fn kill(id: u32) -> io::Result<()> {
    match checked_dir().and_then(|dir| request(&dir, id, &Request::Kill)) {
        Ok(_) => Ok(()),
        Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => Ok(()),
        Err(e) => Err(e),
    }
}

/// The living sessions, oldest first. A socket nobody answers on is what a
/// crashed keeper left behind: it is removed. None when the folder is not
/// the user's own.
pub fn sessions() -> Vec<SessionInfo> {
    checked_dir().map(|dir| sessions_in(&dir)).unwrap_or_default()
}

/// End every session of `dir` (a desk's own folder whose terminals go
/// with it, #1341) → how many were asked to end. A session ends its
/// programs and removes its socket by itself.
pub fn end_all_in(dir: &Path) -> usize {
    sessions_in(dir).into_iter().filter(|s| request(dir, s.id, &Request::Kill).is_ok()).count()
}

/// The living sessions of `dir`, as [`sessions`] finds them.
pub fn sessions_in(dir: &Path) -> Vec<SessionInfo> {
    let mut ids: Vec<u32> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| id_of(&e.path())).collect();
    ids.sort_unstable();
    ids.into_iter()
        .filter_map(|id| match request(dir, id, &Request::Info) {
            Ok(Reply::Info(info)) => Some(info),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                let _ = std::fs::remove_file(socket(dir, id));
                None
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_json_lines() {
        assert_eq!(encode(&Request::Dump { history: 60 }), b"{\"op\":\"dump\",\"history\":60}\n");
        assert_eq!(decode::<Request>(b"{\"op\":\"dump\"}").unwrap(), Request::Dump { history: 0 }, "fields have defaults");
        assert_eq!(decode::<Reply>(b"{\"reply\":\"exited\",\"status\":3,\"later\":1}").unwrap(), Reply::Exited { status: 3 }, "unknown fields are ignored");
        let info = Reply::Info(SessionInfo { id: 4, pid: 77, attached: true, title: "~".into(), owner: String::new(), command: String::new() });
        assert_eq!(decode::<Reply>(&encode(&info)).unwrap(), info);
        assert!(!String::from_utf8(encode(&info)).unwrap().contains("owner"), "a foot session says what it always said");
        let old = decode::<Reply>(b"{\"reply\":\"info\",\"id\":4,\"pid\":77,\"attached\":false}").unwrap();
        assert!(matches!(old, Reply::Info(SessionInfo { ref owner, .. }) if owner.is_empty()), "an older keeper's session is foot's");
        assert_eq!(encode(&Request::Cd { dir: "/a b".into() }), b"{\"op\":\"cd\",\"dir\":\"/a b\"}\n");
        let shell = Reply::Shell { cwd: "/srv".into(), at_prompt: true };
        assert_eq!(decode::<Reply>(&encode(&shell)).unwrap(), shell);
    }

    #[test]
    fn sockets_name_their_session() {
        let dir = Path::new("/run/user/1000/nova/keep");
        assert_eq!(id_of(&socket(dir, 12)), Some(12));
        assert_eq!(id_of(Path::new("/x/next")), None);
        assert_eq!(id_of(Path::new("/x/a.sock")), None);
    }
}
