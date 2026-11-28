// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One command, on a thread of its own: ask the user ([`Authority`]), run
//! the command as root with the caller's stdin, stdout and stderr, wait for
//! it. The caller holds the write end of a pipe (the lifeline) while it
//! waits; a second thread sleeps in `poll` on its read end, and when the
//! caller is gone (killed, or its agent gave up) it takes the question back
//! or stops the command: SIGTERM to its process group, SIGKILL a few
//! seconds later if it is still there.

use crate::{authority::Authority, command::Prepared};
use std::{
    io,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::process::{CommandExt, ExitStatusExt},
    },
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

/// How long a stopped command has between SIGTERM and SIGKILL.
const GRACE: Duration = Duration::from_secs(3);

/// Who asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// Its unique name on the bus: who polkit is asked about.
    pub sender: String,
    pub uid: u32,
    pub gid: u32,
    pub user: String,
    /// The program behind the request, for the dialog.
    pub name: Option<String>,
}

/// How a job ended, when no exit code came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    NotAllowed,
    /// The caller went away first.
    Cancelled,
    Failed(String),
}

/// Where a job is, for its watcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Asking,
    Running(i32),
    Done,
    Cancelled,
}

pub struct Job {
    pub command: Prepared,
    pub caller: Caller,
    pub stdio: [OwnedFd; 3],
    pub lifeline: OwnedFd,
    /// polkit's name for the question.
    pub cancel_id: String,
}

/// Runs `job`: its exit code (128 + the signal that ended it).
pub fn run(job: Job, authority: Arc<dyn Authority>) -> Result<i32, Ended> {
    let Job { command, caller, stdio, lifeline, cancel_id } = job;
    let stage = Arc::new(Mutex::new(Stage::Asking));
    let (done, finished) = std::io::pipe().map_err(|e| Ended::Failed(e.to_string()))?;
    let watcher = {
        let (stage, authority, cancel_id) = (stage.clone(), authority.clone(), cancel_id.clone());
        std::thread::Builder::new().name("nova-rootd-watch".into()).spawn(move || watch(&lifeline, &OwnedFd::from(done), &stage, authority.as_ref(), &cancel_id))
    };
    let watcher = watcher.map_err(|e| Ended::Failed(format!("no thread to watch the caller: {e}")));
    let result = watcher.and_then(|_| ask_then_run(&command, &caller, stdio, authority.as_ref(), &cancel_id, &stage));
    set(&stage, Stage::Done);
    // The watcher wakes on the pipe closing and ends.
    drop(finished);
    result
}

fn ask_then_run(command: &Prepared, caller: &Caller, stdio: [OwnedFd; 3], authority: &dyn Authority, cancel_id: &str, stage: &Mutex<Stage>) -> Result<i32, Ended> {
    let allowed = authority.allowed(&caller.sender, &command.details(caller.name.as_deref()), cancel_id);
    if get(stage) == Stage::Cancelled {
        return Err(Ended::Cancelled);
    }
    match allowed {
        Ok(true) => {}
        Ok(false) => return Err(Ended::NotAllowed),
        Err(why) => return Err(Ended::Failed(why)),
    }
    // Command arguments can contain credentials. Keep the approval event without them.
    tracing::info!(user = caller.user, caller = ?caller.name, program = %command.program.display(), "allowed: running as root");
    let mut child = spawn(command, caller, stdio).map_err(|e| Ended::Failed(format!("{}: {e}", command.program.display())))?;
    {
        let mut s = stage.lock().unwrap_or_else(|e| e.into_inner());
        if *s == Stage::Cancelled {
            drop(s);
            // The caller went away between the answer and the start: the
            // watcher has ended, so the stop is this job's own, off the
            // thread that waits for the command.
            let pid = child.id() as i32;
            let stopper = std::thread::Builder::new().name("nova-rootd-stop".into()).spawn(move || stop_for_good(pid, None));
            if stopper.is_err() {
                // SAFETY: a signal to the command's own process group.
                unsafe { libc::kill(-pid, libc::SIGKILL) };
            }
        } else {
            *s = Stage::Running(child.id() as i32);
        }
    }
    let status = child.wait().map_err(|e| Ended::Failed(e.to_string()))?;
    if get(stage) == Stage::Cancelled {
        return Err(Ended::Cancelled);
    }
    Ok(status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0)))
}

/// The command as root, in a session of its own: no terminal of anyone's,
/// and a process group to stop as one. It starts in the folder opened when
/// it was checked (`fchdir`), never in whatever its path names by now.
///
/// It gets its own stdin, stdout and stderr and nothing else: every other
/// descriptor is closed on exec. zbus receives the callers' descriptors
/// without close-on-exec, and a call still waiting for its dialog keeps
/// them in its message, so without this a command would inherit another
/// caller's pipes and lifeline (#2060). No kernel without
/// `CLOSE_RANGE_CLOEXEC` (5.11) runs a command at all.
fn spawn(command: &Prepared, caller: &Caller, [stdin, stdout, stderr]: [OwnedFd; 3]) -> io::Result<std::process::Child> {
    let mut c = Command::new(&command.program);
    c.arg0(&command.argv[0])
        .args(&command.argv[1..])
        .env_clear()
        .envs(command.root_env(&caller.user, caller.uid, caller.gid))
        .stdin(Stdio::from(stdin))
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    let dir = command.dir.as_raw_fd();
    // SAFETY: setsid, fchdir, close_range and umask are async-signal-safe;
    // `dir` stays open until spawn returns (it is closed on exec in the
    // child). Std has put the three streams on 0-2 before this runs.
    unsafe {
        c.pre_exec(move || {
            if libc::setsid() < 0 || libc::fchdir(dir) < 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::close_range(3, libc::c_uint::MAX, libc::CLOSE_RANGE_CLOEXEC as libc::c_int) < 0 {
                return Err(io::Error::last_os_error());
            }
            libc::umask(0o022);
            Ok(())
        });
    }
    c.spawn()
}

/// The watcher: sleeps until the caller lets go of its lifeline (stop the
/// job) or the job is done.
fn watch(lifeline: &OwnedFd, done: &OwnedFd, stage: &Mutex<Stage>, authority: &dyn Authority, cancel_id: &str) {
    let mut fds = [libc::pollfd { fd: lifeline.as_raw_fd(), events: libc::POLLIN, revents: 0 }, libc::pollfd { fd: done.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
    loop {
        // SAFETY: two live pollfds.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if n < 0 || fds[1].revents != 0 {
            return;
        }
        if fds[0].revents != 0 {
            break;
        }
    }
    let was = std::mem::replace(&mut *stage.lock().unwrap_or_else(|e| e.into_inner()), Stage::Cancelled);
    match was {
        Stage::Asking => {
            tracing::info!(cancel_id, "the caller went away: the question is taken back");
            authority.cancel(cancel_id);
        }
        Stage::Running(pid) => {
            tracing::info!(pid, "the caller went away: the command is stopped");
            stop_for_good(pid, Some(&mut fds[1]));
        }
        Stage::Done | Stage::Cancelled => {}
    }
}

/// Stops process group `pid` (the command and what it started): SIGTERM,
/// then SIGKILL to whoever of the group is left [`GRACE`] later. The wait
/// ends early when the command does (`done`, its end as a pollfd) and
/// nobody of its group is left. The leader may be gone while the group is
/// not: a child that ignores SIGTERM has the rest of its grace and then
/// goes too, so nothing keeps running as root after the caller went away.
fn stop_for_good(pid: i32, done: Option<&mut libc::pollfd>) {
    // SAFETY: a signal to the command's own process group.
    unsafe { libc::kill(-pid, libc::SIGTERM) };
    let asked = std::time::Instant::now();
    if let Some(done) = done {
        // SAFETY: a poll on one live pollfd, the job's end.
        unsafe { libc::poll(done, 1, GRACE.as_millis() as i32) };
    }
    // SAFETY: signal 0 asks whether the group has anyone left.
    if unsafe { libc::kill(-pid, 0) } == 0 {
        std::thread::sleep(GRACE.saturating_sub(asked.elapsed()));
        // SAFETY: a signal to the command's own process group.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
    }
}

fn get(stage: &Mutex<Stage>) -> Stage {
    *stage.lock().unwrap_or_else(|e| e.into_inner())
}

fn set(stage: &Mutex<Stage>, to: Stage) {
    let mut s = stage.lock().unwrap_or_else(|e| e.into_inner());
    if *s != Stage::Cancelled {
        *s = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;
    use std::{
        collections::HashMap,
        io::{Read, Write},
        sync::{Condvar, Mutex as StdMutex},
        time::Instant,
    };

    /// Answers `allow` at once, or with `wait` keeps asking until cancelled.
    struct Fake {
        allow: bool,
        wait: bool,
        cancelled: StdMutex<bool>,
        woken: Condvar,
        asked: StdMutex<Vec<HashMap<&'static str, String>>>,
    }

    impl Fake {
        fn new(allow: bool, wait: bool) -> Arc<Self> {
            Arc::new(Self { allow, wait, cancelled: StdMutex::new(false), woken: Condvar::new(), asked: StdMutex::new(Vec::new()) })
        }
    }

    impl Authority for Fake {
        fn allowed(&self, _sender: &str, details: &HashMap<&'static str, String>, _cancel_id: &str) -> Result<bool, String> {
            self.asked.lock().unwrap().push(details.clone());
            let mut c = self.cancelled.lock().unwrap();
            while self.wait && !*c {
                c = self.woken.wait(c).unwrap();
            }
            Ok(self.allow && !*c)
        }

        fn cancel(&self, _cancel_id: &str) {
            *self.cancelled.lock().unwrap() = true;
            self.woken.notify_all();
        }
    }

    fn caller() -> Caller {
        Caller { sender: ":1.42".into(), uid: 1000, gid: 1000, user: "u".into(), name: Some("claude".into()) }
    }

    fn job(argv: &[&str]) -> (Job, std::io::PipeReader, std::io::PipeWriter) {
        let command = Prepared::new(argv.iter().map(|s| s.to_string()).collect(), vec![], vec![], "/").unwrap();
        let (out_r, out_w) = std::io::pipe().unwrap();
        let (lifeline, keep) = std::io::pipe().unwrap();
        let stdin = std::fs::File::open("/dev/null").unwrap();
        let err = out_w.try_clone().unwrap();
        let stdio = [OwnedFd::from(stdin), OwnedFd::from(out_w), OwnedFd::from(err)];
        (Job { command, caller: caller(), stdio, lifeline: OwnedFd::from(lifeline), cancel_id: "c1".into() }, out_r, keep)
    }

    #[test]
    fn an_allowed_command_writes_to_the_callers_pipes_and_gives_its_code() {
        let fake = Fake::new(true, false);
        let (j, mut out, _keep) = job(&["sh", "-c", "echo out; echo err >&2; exit 3"]);
        assert_eq!(run(j, fake.clone()), Ok(3));
        let mut text = String::new();
        out.read_to_string(&mut text).unwrap();
        assert_eq!(text, "out\nerr\n");
        assert_eq!(fake.asked.lock().unwrap()[0][nova_root::detail::COMMAND_LINE], "sh -c 'echo out; echo err >&2; exit 3'");
    }

    #[test]
    fn the_command_runs_in_the_folder_opened_at_the_check() {
        let base = std::env::temp_dir().join(format!("nova-rootd-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("approved")).unwrap();
        std::fs::write(base.join("approved/mark"), "approved").unwrap();
        let (mut j, mut out, _keep) = job(&["cat", "mark"]);
        j.command = Prepared::new(vec!["cat".into(), "mark".into()], vec![], vec![], &base.join("approved").to_string_lossy()).unwrap();
        // Between the question and the run, the path comes to name another folder.
        std::fs::rename(base.join("approved"), base.join("old")).unwrap();
        std::fs::create_dir(base.join("approved")).unwrap();
        std::fs::write(base.join("approved/mark"), "swapped").unwrap();
        assert_eq!(run(j, Fake::new(true, false)), Ok(0));
        let mut text = String::new();
        out.read_to_string(&mut text).unwrap();
        assert_eq!(text, "approved");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn the_command_gets_no_descriptor_but_its_three_streams() {
        // Another caller's descriptor as zbus holds it: open, without close-on-exec.
        let mut foreign = [0; 2];
        // SAFETY: a pipe into a two-int array.
        assert_eq!(unsafe { libc::pipe(foreign.as_mut_ptr()) }, 0);
        let script = format!("for fd in {} {}; do [ -e /proc/$$/fd/$fd ] && echo \"leaked $fd\"; done; echo done", foreign[0], foreign[1]);
        let (j, mut out, _keep) = job(&["sh", "-c", &script]);
        let ran = run(j, Fake::new(true, false));
        // SAFETY: the two ends this test opened.
        unsafe {
            libc::close(foreign[0]);
            libc::close(foreign[1]);
        }
        assert_eq!(ran, Ok(0));
        let mut text = String::new();
        out.read_to_string(&mut text).unwrap();
        assert_eq!(text, "done\n");
    }

    #[test]
    fn a_refused_command_never_runs() {
        let (j, mut out, _keep) = job(&["sh", "-c", "echo ran"]);
        assert_eq!(run(j, Fake::new(false, false)), Err(Ended::NotAllowed));
        let mut text = String::new();
        out.read_to_string(&mut text).unwrap();
        assert_eq!(text, "");
    }

    #[test]
    fn a_caller_gone_while_asked_takes_the_question_back() {
        let fake = Fake::new(true, true);
        let (j, _out, keep) = job(&["true"]);
        let f = fake.clone();
        let t = std::thread::spawn(move || run(j, f));
        std::thread::sleep(Duration::from_millis(100));
        drop(keep);
        assert_eq!(t.join().unwrap(), Err(Ended::Cancelled));
        assert!(*fake.cancelled.lock().unwrap());
    }

    #[test]
    fn a_caller_gone_while_it_runs_stops_the_command_and_its_children() {
        let (j, mut out, mut keep) = job(&["sh", "-c", "sleep 30 & echo $!; exec sleep 30"]);
        let t = std::thread::spawn(move || run(j, Fake::new(true, false)));
        let mut line = [0u8; 16];
        let n = out.read(&mut line).unwrap();
        let child: i32 = String::from_utf8_lossy(&line[..n]).trim().parse().unwrap();
        let started = Instant::now();
        keep.write_all(b"").unwrap();
        drop(keep);
        assert_eq!(t.join().unwrap(), Err(Ended::Cancelled));
        assert!(started.elapsed() < GRACE, "SIGTERM was enough");
        std::thread::sleep(Duration::from_millis(100));
        // SAFETY: signal 0 only asks whether the process is there.
        assert!(unsafe { libc::kill(child, 0) } != 0, "the background child went with its group");
    }

    /// The caller goes away: a child of the command that ignores SIGTERM
    /// (it says its pid once it does) is killed with the group after [`GRACE`] (`docs/ROOT.md`: «SIGTERM
    /// всей группе и SIGKILL через 3 с»), even though the leader itself
    /// ended at SIGTERM.
    #[test]
    fn a_cancelled_commands_group_is_gone_after_the_grace() {
        let (j, mut out, keep) = job(&["sh", "-c", "(trap '' TERM; exec sh -c 'echo $$; exec sleep 30') & exec sleep 30"]);
        let t = std::thread::spawn(move || run(j, Fake::new(true, false)));
        let mut line = [0u8; 16];
        let n = out.read(&mut line).unwrap();
        let child: i32 = String::from_utf8_lossy(&line[..n]).trim().parse().unwrap();
        // SAFETY: pidfd_open of a live pid; the fd is owned below.
        let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, child, 0) } as i32;
        assert!(pidfd >= 0, "pidfd_open: {}", io::Error::last_os_error());
        // SAFETY: a fresh fd this test owns.
        let pidfd = unsafe { OwnedFd::from_raw_fd(pidfd) };
        drop(keep);
        assert_eq!(t.join().unwrap(), Err(Ended::Cancelled));
        let mut fd = libc::pollfd { fd: pidfd.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // A long guard: the kill comes GRACE after SIGTERM.
        let guard = GRACE + Duration::from_secs(10);
        // SAFETY: a poll on one live pollfd; it is readable once the process ended.
        let ended = unsafe { libc::poll(&mut fd, 1, guard.as_millis() as i32) } > 0;
        if !ended {
            // SAFETY: clean up the survivor.
            unsafe { libc::kill(child, libc::SIGKILL) };
        }
        assert!(ended, "pid {child} (ignores SIGTERM) still runs {guard:?} after the caller went away");
    }
}
