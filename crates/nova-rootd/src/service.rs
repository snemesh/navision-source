// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The `org.novaos.Root1` object. `Run` takes a command, its stdin, stdout
//! and stderr and the caller's lifeline (`nova_root::client`), learns who
//! the caller is from the bus (the kernel's word, not the caller's), checks
//! the command and hands it to a job thread ([`crate::job`]); the call
//! answers with the exit code when the command ends. Jobs run side by side,
//! at most [`MAX_JOBS`]; the service tells its main thread when one starts
//! and ends, so it stays up while any runs and ends once idle.

use crate::{
    authority::Authority,
    caller,
    command::{Bad, Prepared},
    job::{self, Caller, Ended, Job},
};
use std::sync::{
    atomic::{AtomicU64, AtomicUsize, Ordering},
    mpsc::Sender,
    Arc, Mutex,
};
use zbus::{fdo::DBusProxy, message::Header, names::BusName, zvariant::OwnedFd};

/// Commands running or asked about at once.
pub const MAX_JOBS: usize = 16;

/// The service's errors on the bus: `org.novaos.Root1.Error.<name>`.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.novaos.Root1.Error")]
pub enum RootError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotAllowed(String),
    NotFound(String),
    Invalid(String),
    Busy(String),
    Cancelled(String),
    Failed(String),
}

/// What the main thread hears.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Started,
    Ended,
}

pub struct Root {
    authority: Arc<dyn Authority>,
    running: Arc<AtomicUsize>,
    /// A `Mutex` only because `Sender` is not `Sync`; sends never wait.
    events: Mutex<Sender<Event>>,
    next: AtomicU64,
}

impl Root {
    pub fn new(authority: Arc<dyn Authority>, running: Arc<AtomicUsize>, events: Sender<Event>) -> Self {
        Self { authority, running, events: Mutex::new(events), next: AtomicU64::new(1) }
    }

    fn tell(&self, event: Event) {
        let _ = self.events.lock().unwrap_or_else(|e| e.into_inner()).send(event);
    }
}

/// The caller as the bus knows it: uid, gid and user name from the kernel's
/// credentials, the program's name from `/proc`.
async fn who(conn: &zbus::Connection, hdr: &Header<'_>) -> Result<Caller, RootError> {
    let sender = hdr.sender().ok_or_else(|| RootError::Invalid("no caller".into()))?;
    let creds = DBusProxy::new(conn).await?.get_connection_credentials(BusName::from(sender.to_owned())).await.map_err(|e| RootError::Failed(format!("who is calling: {e}")))?;
    let uid = creds.unix_user_id().ok_or_else(|| RootError::Invalid("the caller has no uid".into()))?;
    let (user, gid) = account(uid).ok_or_else(|| RootError::Invalid(format!("no user {uid}")))?;
    let name = creds.process_id().and_then(caller::name);
    Ok(Caller { sender: sender.to_string(), uid, gid, user, name })
}

/// User `uid`'s name and primary group.
fn account(uid: u32) -> Option<(String, u32)> {
    let mut buf = vec![0u8; 4096];
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut out = std::ptr::null_mut();
    // SAFETY: getpwuid_r fills `pw` with pointers into `buf`, both live here.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr().cast(), buf.len(), &mut out) };
    if rc != 0 || out.is_null() {
        return None;
    }
    // SAFETY: pw_name points into `buf`, NUL-terminated.
    let name = unsafe { std::ffi::CStr::from_ptr(pw.pw_name) }.to_string_lossy().into_owned();
    Some((name, pw.pw_gid))
}

#[zbus::interface(name = "org.novaos.Root1")]
impl Root {
    /// Runs `argv` as root once the user allows it; its exit code.
    #[allow(clippy::too_many_arguments)] // the D-Bus method's arguments are the interface's
    async fn run(
        &self,
        argv: Vec<String>,
        env: Vec<String>,
        keep: Vec<String>,
        cwd: String,
        stdin: OwnedFd,
        stdout: OwnedFd,
        stderr: OwnedFd,
        lifeline: OwnedFd,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> Result<i32, RootError> {
        let caller = who(conn, &hdr).await?;
        if caller.uid == 0 {
            return Err(RootError::Invalid("root runs commands itself".into()));
        }
        let command = Prepared::new(argv, env, keep, &cwd).map_err(|bad| match bad {
            Bad::NotFound(m) => RootError::NotFound(m),
            Bad::Invalid(m) => RootError::Invalid(m),
        })?;
        if self.running.fetch_add(1, Ordering::SeqCst) >= MAX_JOBS {
            self.running.fetch_sub(1, Ordering::SeqCst);
            return Err(RootError::Busy(format!("уже {MAX_JOBS} команд ждут или идут")));
        }
        self.tell(Event::Started);
        let cancel_id = format!("nova-rootd-{}-{}", std::process::id(), self.next.fetch_add(1, Ordering::Relaxed));
        let job = Job { command, caller, stdio: [stdin.into(), stdout.into(), stderr.into()], lifeline: lifeline.into(), cancel_id };
        let (reply, answer) = async_channel::bounded(1);
        let (authority, running, events) = (self.authority.clone(), self.running.clone(), self.events.lock().unwrap_or_else(|e| e.into_inner()).clone());
        let spawned = std::thread::Builder::new().name("nova-rootd-job".into()).spawn(move || {
            let result = job::run(job, authority);
            running.fetch_sub(1, Ordering::SeqCst);
            let _ = events.send(Event::Ended);
            let _ = reply.send_blocking(result);
        });
        if let Err(err) = spawned {
            self.running.fetch_sub(1, Ordering::SeqCst);
            self.tell(Event::Ended);
            return Err(RootError::Failed(format!("no thread for the command: {err}")));
        }
        match answer.recv().await.map_err(|_| RootError::Failed("the job thread is gone".into()))? {
            Ok(code) => Ok(code),
            Err(Ended::NotAllowed) => Err(RootError::NotAllowed("the user did not allow it".into())),
            Err(Ended::Cancelled) => Err(RootError::Cancelled("the caller went away".into())),
            Err(Ended::Failed(why)) => Err(RootError::Failed(why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_account_is_found() {
        // SAFETY: getuid cannot fail.
        let uid = unsafe { libc::getuid() };
        let (name, _) = account(uid).unwrap();
        assert!(!name.is_empty());
        assert_eq!(account(u32::MAX - 7), None);
    }
}
