// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's own desktop by a dispatcher's lease ([`nova_agent::user_desk`]):
//! before the consent window, `nova-agentd` is asked whose lease the process
//! asking (`Request::UserDesk`) works under — by its pid, as the kernel gave
//! it when it connected; the service reads its ancestors itself. Only a
//! lease alive there lends the desktop without the window; anything else
//! (no lease, the service away or silent, no pid) asks the user as before.
//! The task never holds the lease: there is nothing for it to show or forge.
//!
//! The question goes on a thread of its own: the event loop never waits for
//! the service. The asking client waits meanwhile, as for the window.

use super::handlers::Asker;
use nova_agent::user_desk::{Act, Lease};
use nova_ipc::Request;
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::{fs::MetadataExt, net::UnixStream},
    path::Path,
    time::Duration,
};

/// How long the service may take to say whose lease a process works under.
///
/// - Why: it is a look into the service's memory and comes at once; a
///   service that hangs must not hold the agent's request (nor the user's
///   window) behind it.
/// - What it cuts: no answer in time is no lease: the user is asked in the
///   window as before, and a check while lent sends the tools back to the
///   testing desktop. The log says how long it waited.
/// - Load: the service answers on its own threads; even a busy actor takes
///   milliseconds, far under this.
pub(super) const PATIENCE: Duration = Duration::from_secs(5);

/// Said to an agent's tools that asked to go on by a lease they no longer have.
pub(super) const NO_LEASE: &str = "no lease: the dispatcher's lease on the user's desktop for this task ended or was taken back";

/// The service's answer, for client `asker` and its request.
pub(super) struct Leased {
    pub asker: Asker,
    pub req: Request,
    pub lease: Option<Lease>,
}

/// The wall clock, Unix ms.
pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Whose lease process `pid` works under, as the service at `socket` says
/// (only a lease still alive at `now`, Unix ms); `None` on any trouble.
pub(super) fn ask(socket: &Path, pid: u32, now: i64) -> Option<Lease> {
    let answered = (|| -> Result<Option<Lease>, String> {
        // The service's socket is the user's own (its folder is private): another user's would not be asked.
        let owner = std::fs::metadata(socket).map_err(|e| e.to_string())?.uid();
        // SAFETY: getuid(2) cannot fail.
        if owner != unsafe { libc::getuid() } {
            return Err(format!("{} is not the user's", socket.display()));
        }
        let mut stream = UnixStream::connect(socket).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(PATIENCE)).map_err(|e| e.to_string())?;
        stream.set_write_timeout(Some(PATIENCE)).map_err(|e| e.to_string())?;
        let req = nova_agent::wire::Request::UserDesk { act: Act::Lease { pid, chain: Vec::new() } };
        let mut line = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        line.push('\n');
        stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        let mut reply = String::new();
        BufReader::new(&stream).read_line(&mut reply).map_err(|e| format!("{e} (waited at most {PATIENCE:?})"))?;
        match serde_json::from_str::<nova_agent::wire::Message>(&reply).map_err(|e| e.to_string())? {
            nova_agent::wire::Message::UserDesk { state } => Ok(state.leases.into_iter().find(|l| l.until > now)),
            nova_agent::wire::Message::Error { message } => Err(message),
            other => Err(format!("unexpected reply {other:?}")),
        }
    })();
    answered.unwrap_or_else(|err| {
        tracing::info!(%err, pid, "user desk: no lease from the agents' service");
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{user_desk::State, wire::Message as Said};
    use std::os::unix::net::UnixListener;

    /// A service at a socket of its own that answers one question with `reply`, and the line it was asked.
    fn service(reply: Said) -> (std::path::PathBuf, std::thread::JoinHandle<String>) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("nova-comp-lease-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("agent.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            let mut out = serde_json::to_string(&reply).unwrap();
            out.push('\n');
            stream.write_all(out.as_bytes()).unwrap();
            line
        });
        (socket, served)
    }

    fn lease(until: i64) -> Lease {
        Lease { task: 7, by: 1, why: "закрыть окно".into(), until, since: 0 }
    }

    #[test]
    fn only_a_lease_alive_in_the_service_lends_the_desktop() {
        let state = |leases| Said::UserDesk { state: Box::new(State { leases, ..Default::default() }) };
        let (socket, served) = service(state(vec![lease(2_000)]));
        assert_eq!(ask(&socket, 42, 1_000), Some(lease(2_000)));
        let asked = served.join().unwrap();
        assert!(asked.contains(r#""act":"lease""#) && asked.contains(r#""pid":42"#) && !asked.contains("chain"), "only the pid: {asked}");
        let (socket, served) = service(state(vec![lease(500)]));
        assert_eq!(ask(&socket, 42, 1_000), None, "a lease past its time is none");
        served.join().unwrap();
        let (socket, served) = service(state(vec![]));
        assert_eq!(ask(&socket, 42, 1_000), None);
        served.join().unwrap();
        let (socket, served) = service(Said::Error { message: "only the user may ask".into() });
        assert_eq!(ask(&socket, 42, 1_000), None, "a refusal is no lease");
        served.join().unwrap();
        let gone = std::env::temp_dir().join(format!("nova-comp-lease-none-{}.sock", std::process::id()));
        assert_eq!(ask(&gone, 42, 1_000), None, "no service, no lease: the window asks");
    }
}
