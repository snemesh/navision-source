// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Стол агента»: the agent's own NovaOS in a window of the user's, so the
//! agent can test apps with its hands while the user keeps working on
//! their own desktop and watches the window. `desk_open` starts it and
//! points every other tool at it; `desk_use` switches between it and the
//! user's desktop ([`crate::host::Target`]); `desk_close` ends it. The
//! user's desktop is not the agent's to take: `desk_use("user")` says why
//! and NovaOS asks the user in a window of its own ([`lend`]). With
//! `build`, `desk_open` starts a «Стенд» of that build instead
//! ([`super::stand`]): the same tools then check a change before it lands.
//!
//! Those three switch the desktop: calls under way finish first and new
//! ones wait until the switch is done ([`ToolSet::switches_desk`]). While
//! something holds the tools where they are — a test session records its
//! pictures and video of one desktop ([`Hold`]) — switching is refused.

use super::{stand, text, Args, Tool, ToolSet};
use crate::host::{connect_user, nova, set_target, target, Target};
use nova_ipc::{DeskAction, DeskInfo};
use serde_json::Value;
use std::{cell::Cell, path::PathBuf, sync::Arc};

thread_local! {
    /// The user allowed this thread's `desk_use("user")`
    /// ([`AgentDesk::before_switch`]); taken once by the switch itself.
    static LENT: Cell<bool> = const { Cell::new(false) };
}

/// What keeps the tools on the desktop they act on now.
pub trait Hold: Send + Sync {
    /// Why the desktop must not be switched now, if it must not.
    fn held(&self) -> Option<String>;
}

pub struct AgentDesk {
    hold: Arc<dyn Hold>,
}

impl AgentDesk {
    pub fn new(hold: Arc<dyn Hold>) -> Self {
        Self { hold }
    }
}

const SWITCHES: [&str; 3] = ["desk_open", "desk_close", "desk_use"];

impl ToolSet for AgentDesk {
    fn tools(&self) -> Vec<Value> {
        [
            Tool::new(
                "desk_open",
                "Open your own NovaOS desktop («Стол агента»): a NovaOS in a window on the configured testing workspace, with its own pointer, keyboard focus, windows and dock. From then on every other nova tool (windows, screenshot, click, type_text, launch_app, run, test_…) acts on it, so you can test apps with your hands while the user keeps working undisturbed; tell the user they can watch you in the «Стол агента» window, and that clicking into it takes over. Apps you start there open inside it. desk_close ends it.",
            )
            .optional("width", "integer", "Width of its window, logical pixels (default: 70% of the user's work area)")
            .optional("height", "integer", "Height of its window, logical pixels")
            .optional(
                "build",
                "string",
                "To check a change of NovaOS itself: the absolute folder of a build (a worktree's target/release, after cargo build --release --workspace --bins). Opens a «Стенд» of that build instead of «Стол агента» — started fresh every time, named after the worktree, one per build — and every tool acts on it.",
            ),
            Tool::new("desk_close", "Close the desktop the tools act on if it is a «Стенд», else your own desktop («Стол агента»): apps in it lose their desktop and close. The next desktop tool reopens the configured testing desktop."),
            Tool::new(
                "desk_use",
                "Choose which desktop every nova tool acts on: \"agent\" — your own desktop («Стол агента», desk_open starts it), the name of a «Стенд» that runs (desk_open with build said it), or \"user\" — the user's own desktop, the one they work on. By default everything goes on your testing desktop, checks and tests too (a «live» check of the installed NovaOS as well: it runs the installed build). The user's desktop is theirs: only when the user themself asked for it — something done to their own windows, or something checked or tested on their own desktop («проверь мой сайт у меня на столе»); never by your own choice. For \"user\" say why: with a lease from your dispatcher it goes at once, else NovaOS asks the user in a window of its own and the call waits for their answer, however long it takes; «Отмена» comes back as an error — then stay on your desktop. There, do only what was asked, then desk_use(\"agent\").",
            )
            .arg("target", "string", "\"agent\", \"user\" or a stand's name")
            .optional(
                "why",
                "string",
                "With \"user\": what you will do on the user's desktop and what for, a sentence in the user's language; they read it before answering",
            ),
            Tool::new("desk_status", "Whether your own desktop («Стол агента») is open, its window on the user's desktop, and which desktop the nova tools act on now.").read_only(),
        ]
        .into_iter()
        .map(Tool::json)
        .collect()
    }

    fn switches_desk(&self, name: &str) -> bool {
        SWITCHES.contains(&name)
    }

    /// `desk_use("user")` asks the user before it holds the other calls
    /// back: their answer may take minutes, and the agent may give up.
    fn before_switch(&self, name: &str, args: &Value) -> Option<Result<(), String>> {
        LENT.with(|l| l.set(false));
        // On the user's desktop by a dispatcher's lease: NovaOS says before each step whether it still holds.
        if let Some(ended) = super::desk_lease::check(name, |req| connect_user().map_err(nova_ipc::Error::Protocol)?.request(req)) {
            return Some(ended);
        }
        if name != "desk_use" || args["target"] != "user" || target() == Target::User {
            return None;
        }
        if let Some(why) = self.hold.held() {
            return Some(Err(why));
        }
        Some(ask_user(args["why"].as_str().unwrap_or_default()).map(|()| LENT.with(|l| l.set(true))))
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let a = Args(args);
        if SWITCHES.contains(&name) {
            if let Some(why) = self.hold.held() {
                return Some(Err(why));
            }
        }
        let done = match name {
            "desk_open" => size(&a).and_then(|s| match &args["build"] {
                Value::Null => open(s),
                Value::String(b) => open_stand(std::path::Path::new(b), s),
                _ => Err("build must be text: the absolute folder of a build".into()),
            }),
            "desk_close" => close(),
            "desk_use" => a.text("target").and_then(|t| use_desk(&t)),
            "desk_status" => status(),
            _ => return None,
        };
        Some(done.map(|t| vec![text(t)]))
    }
}

/// The window size asked for: both sides, one (the other by default) or none.
fn size(a: &Args) -> Result<Option<(u32, u32)>, String> {
    let side = |key: &str| match &a.0[key] {
        Value::Null => Ok(None),
        v => v.as_u64().filter(|&n| (1..=16_384).contains(&n)).map(|n| Some(n as u32)).ok_or_else(|| format!("{key} must be a whole number of pixels")),
    };
    Ok(match (side("width")?, side("height")?) {
        (None, None) => None,
        // The compositor fills in a missing side from the work area.
        (w, h) => Some((w.unwrap_or(0), h.unwrap_or(0))),
    })
}

fn desk(action: DeskAction, size: Option<(u32, u32)>) -> Result<DeskInfo, String> {
    let (width, height) = size.map_or((None, None), |(w, h)| ((w > 0).then_some(w), (h > 0).then_some(h)));
    let req = nova_ipc::Request::AgentDesk { action, width, height };
    match connect_user()?.request(&req).map_err(nova)? {
        nova_ipc::Message::AgentDesk(info) => Ok(info),
        other => Err(format!("NovaOS: unexpected reply {other:?}")),
    }
}

pub(crate) fn open(size: Option<(u32, u32)>) -> Result<String, String> {
    let info = desk(DeskAction::Open, size)?;
    let socket = PathBuf::from(&info.socket);
    ready(&socket)?;
    set_target(Target::Agent(socket));
    let info = desk(DeskAction::Status, None).unwrap_or(info);
    Ok(format!(
        "Your desktop is open{}. Every nova tool now acts on it (screenshot shows it, apps start in it); the user keeps working on their own desktop. The window is on the testing desktop chosen in System Brain settings; the user can switch there to watch — tell them so.",
        window(&info)
    ))
}

/// Wait until the desk answers on `socket`, as long as it still runs and
/// up to [`nova_ipc::START_PATIENCE`]: on a busy machine it may take long.
fn ready(socket: &std::path::Path) -> Result<(), String> {
    let alive = || match desk(DeskAction::Status, None) {
        Ok(info) if info.running => Ok(()),
        Ok(_) => Err("it exited while starting (its window closed, or nova-comp --agent-desk failed: the session log says why)".to_string()),
        Err(e) => Err(format!("the user's desktop no longer answers ({e})")),
    };
    match nova_ipc::wait_starting(socket, nova_ipc::START_PATIENCE, alive) {
        Ok(_) => Ok(()),
        Err(e @ nova_ipc::NotReady::Gone(_)) => Err(format!("NovaOS: the agent desk did not start: {e}.")),
        Err(e) => Err(format!("NovaOS: the agent desk {e}. It is left open: desk_close ends it, desk_use(\"agent\") tries again.")),
    }
}

fn open_stand(build: &std::path::Path, size: Option<(u32, u32)>) -> Result<String, String> {
    let (plan, window) = stand::open(build, size)?;
    let name = plan.name.clone();
    set_target(Target::Stand { name: plan.name, socket: plan.socket });
    let window = window.map_or(String::new(), |id| format!(" (window {id} on the user's desktop)"));
    Ok(format!(
        "The stand «{name}» is open{window}: a fresh NovaOS from {}. Every nova tool now acts on it — screenshot shows it, apps start in it, test_start records it. The user can switch to the configured testing workspace to watch the «Стенд · {name}» window. desk_close ends it.",
        build.display()
    ))
}

fn close() -> Result<String, String> {
    if let Target::Stand { name, socket } = target() {
        let how = match stand::close(&name, &socket)? {
            stand::Closed::Closed => "is closed",
            stand::Closed::Ended => "did not close in time and was ended (SIGTERM, then SIGKILL if need be)",
            stand::Closed::NotOpen => "had closed already",
        };
        set_target(Target::Automatic);
        return Ok(format!("The stand «{name}» {how}. The next desktop tool opens the configured testing desktop."));
    }
    desk(DeskAction::Close, None)?;
    set_target(Target::Automatic);
    Ok("Your desktop is closing. The next desktop tool opens the configured testing desktop.".into())
}

/// Ask the user's NovaOS for the user's own desktop (`Request::UserDesk`):
/// it asks the user in its own window and answers when they did, or at
/// once where nobody sits (a headless or nested NovaOS). The agent's wish
/// alone never gets it: a refusal, an error or a NovaOS that does not know
/// the question all leave the tools where they are.
fn lend(why: &str, ask: impl FnOnce(&nova_ipc::Request) -> Result<nova_ipc::Message, nova_ipc::Error>) -> Result<(), String> {
    let why = reason(why)?;
    let lent = ask(&nova_ipc::Request::UserDesk { why: why.into(), lent: false }).and_then(super::desk_lease::lent_by);
    lent.map(super::desk_lease::hold).map_err(|err| match err {
        nova_ipc::Error::Refused(m) if m.contains("the user declined") => {
            "The user did not allow work on their desktop. The tools stay where they were: go on on your testing desktop, do not ask \
             again and do not go around it; if the task cannot be done without the user's desktop, tell the user so in words."
                .to_string()
        }
        nova_ipc::Error::Refused(m) if m.contains("bad request") => {
            "The running NovaOS is older than these tools and cannot ask the user for their desktop (it is restarted with the user's \
             consent); until then the tools work on your testing desktop only."
                .to_string()
        }
        other => format!("{}. The tools stay where they were.", nova(other)),
    })
}

/// The reason the user reads, trimmed; none refuses before anything is
/// asked or even connected to.
fn reason(why: &str) -> Result<&str, String> {
    let why = why.trim();
    if why.is_empty() {
        return Err("desk_use(\"user\") needs why: what you will do on the user's own desktop and what for (NovaOS shows it to the user, who \
                    decides). Unless the user asked for their own desktop, check and test on your testing desktop: desk_open, or just call the tool."
            .into());
    }
    Ok(why)
}

/// [`lend`] on the user's NovaOS, as a call the agent may give up
/// ([`crate::host::Cancel`]): giving up withdraws the question. Without a
/// reason it is refused before the user's NovaOS is reached (#2000: it
/// connected first, and the refusal depended on a NovaOS being there).
fn ask_user(why: &str) -> Result<(), String> {
    reason(why)?;
    let mut outer = connect_user()?;
    let cancel = crate::host::cancel_of_call();
    if let (Some(cancel), Ok(handle)) = (&cancel, outer.handle()) {
        cancel.waits_on(handle);
    }
    let asked = lend(why, |req| outer.request(req));
    if cancel.is_some_and(|c| c.cancelled()) {
        return Err("The call was given up: the question to the user is withdrawn and the tools stay where they were.".into());
    }
    asked
}

fn use_desk(name: &str) -> Result<String, String> {
    match name {
        "user" => {
            if target() == Target::User {
                return Ok("The nova tools act on the user's desktop already.".into());
            }
            // Asked before the switch began; nothing moves on anything else.
            if !LENT.with(|l| l.replace(false)) {
                return Err("The user was not asked for their desktop: the tools stay where they were.".into());
            }
            set_target(Target::User);
            if let Some(lease) = super::desk_lease::held() {
                return Ok(format!(
                    "Your dispatcher lent you the user's desktop until {} (the user allowed such leases in Settings): the nova tools \
                     act on it now. Do only what you said, then go back: desk_use(\"agent\") or desk_open. When the lease ends, the \
                     tools go back to your testing desktop by themselves.",
                    super::dispatch::local_clock(lease.until)
                ));
            }
            Ok("The user allowed it: the nova tools act on the user's desktop now. Do only what you said, \
                then go back: desk_use(\"agent\") or desk_open."
                .into())
        }
        "agent" => {
            let info = desk(DeskAction::Status, None)?;
            if !info.running {
                return Err("Your desktop is not open: desk_open starts it.".into());
            }
            let socket = PathBuf::from(&info.socket);
            ready(&socket)?;
            set_target(Target::Agent(socket));
            Ok(format!("The nova tools act on your desktop now{}.", window(&info)))
        }
        other if nova_ipc::stand_name(other).as_deref() == Some(other) => {
            let socket = nova_ipc::stand_socket(Some(std::ffi::OsStr::new(&stand::outer_wayland()?)), other);
            select_stand(other, socket)
        }
        other => Err(format!("target must be \"agent\", \"user\" or a stand's name, not {other:?}")),
    }
}

fn select_stand(name: &str, socket: PathBuf) -> Result<String, String> {
    if !stand::answers(&socket) {
        return Err(format!("No stand «{name}» runs: desk_open with build starts one."));
    }
    set_target(Target::Stand { name: name.into(), socket });
    Ok(format!("The nova tools act on the stand «{name}» now."))
}

fn status() -> Result<String, String> {
    let info = desk(DeskAction::Status, None)?;
    let now = target();
    if let Target::Stand { name, socket } = &now {
        if !stand::answers(socket) {
            set_target(Target::Automatic);
            return Ok(format!("The stand «{name}» is closed (it was closed outside the tools); desktop tools return to automatic testing."));
        }
    }
    // A closed desk never silently redirects automation onto the user's desktop.
    if matches!(now, Target::Agent(_)) && !info.running {
        set_target(Target::Automatic);
        return Ok("Your desktop is closed (it was closed outside the tools); desktop tools return to automatic testing.".into());
    }
    Ok(describe(&info, &now))
}

fn describe(info: &DeskInfo, now: &Target) -> String {
    let open = if info.running { format!("Your desktop is open{}.", window(info)) } else { "Your desktop is closed.".to_string() };
    let on = match now {
        Target::Automatic => "Desktop tools will open the testing desktop automatically.".to_string(),
        Target::User => "The nova tools act on the user's desktop.".to_string(),
        Target::Agent(_) => "The nova tools act on your desktop.".to_string(),
        Target::Stand { name, .. } => format!("The nova tools act on the stand «{name}»."),
    };
    format!("{open} {on}")
}

fn window(info: &DeskInfo) -> String {
    info.window.map_or(String::new(), |id| format!(" (window {id} on the user's desktop)"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sizes_are_read_and_checked() {
        assert_eq!(size(&Args(&json!({}))), Ok(None));
        assert_eq!(size(&Args(&json!({ "width": 1600, "height": 1000 }))), Ok(Some((1600, 1000))));
        assert_eq!(size(&Args(&json!({ "width": 1600 }))), Ok(Some((1600, 0))), "the other side by default");
        assert!(size(&Args(&json!({ "width": -5 }))).is_err());
        assert!(size(&Args(&json!({ "height": "big" }))).is_err());
    }

    /// Holds the tools while `0` says why.
    struct Held(Option<&'static str>);

    impl Hold for Held {
        fn held(&self) -> Option<String> {
            self.0.map(str::to_string)
        }
    }

    #[test]
    fn a_wrong_target_is_refused_before_anything_happens() {
        let desk = AgentDesk::new(Arc::new(Held(None)));
        let err = desk.call("desk_use", &json!({ "target": "both of them" })).unwrap().unwrap_err();
        assert!(err.contains("\"agent\", \"user\" or a stand's name"), "{err}");
        let err = desk.call("desk_open", &json!({ "build": 3 })).unwrap().unwrap_err();
        assert!(err.contains("build must be text"), "{err}");
        assert!(desk.call("desk_use", &json!({})).unwrap().is_err());
        // From the testing desktop, whatever another test left: the refusal
        // is checked every run, not only when the target happens not to be
        // the user's (#2000), and with no NovaOS to answer (the test runner's
        // own runtime folder): a reason is asked for before NovaOS is reached.
        let _alone = crate::host::one_test_on_the_switch();
        let before = target();
        set_target(Target::Automatic);
        let err = desk.before_switch("desk_use", &json!({ "target": "user" })).unwrap().unwrap_err();
        assert!(err.contains("needs why"), "the user's desktop is never taken without a reason: {err}");
        let err = desk.before_switch("desk_use", &json!({ "target": "user", "why": "  " })).unwrap().unwrap_err();
        assert!(err.contains("needs why"), "blank is no reason: {err}");
        let err = desk.call("desk_use", &json!({ "target": "user", "why": "x" })).unwrap().unwrap_err();
        assert!(err.contains("was not asked"), "the switch alone never moves the tools: {err}");
        assert_eq!(target(), Target::Automatic);
        set_target(before);
        assert_eq!(desk.before_switch("desk_use", &json!({ "target": "agent" })), None, "only the user's desktop is asked for");
        assert_eq!(desk.before_switch("windows", &json!({})), None);
        assert!(desk.call("windows", &json!({})).is_none());
    }

    #[test]
    fn the_users_desktop_is_the_users_to_lend() {
        use nova_ipc::{Error, Request};
        // It sets what the tools hold the desktop by, which the lease's own test reads.
        let _alone = crate::host::one_test_on_the_switch();
        let never = |_: &Request| -> Result<nova_ipc::Message, Error> { panic!("nothing is asked without a reason") };
        assert!(lend("  ", never).unwrap_err().contains("needs why"));
        let mut asked = None;
        assert_eq!(lend(" закрыть окно Настроек ", |req| { asked = Some(req.clone()); Ok(nova_ipc::Message::Ok) }), Ok(()));
        assert_eq!(asked, Some(Request::UserDesk { why: "закрыть окно Настроек".into(), lent: false }));
        assert_eq!(super::super::desk_lease::held(), None, "the user's click: no lease to check");
        let leased = nova_ipc::Message::UserDeskLent { task: 3, until: 9, why: "x".into() };
        assert_eq!(lend("x", |_| Ok(leased)), Ok(()), "lent by the dispatcher's lease, no window");
        assert_eq!(super::super::desk_lease::held().map(|l| l.task), Some(3), "checked before each step from now on");
        super::super::desk_lease::hold(None);
        let declined = lend("x", |_| Err(Error::Refused("the user declined: theirs to lend".into()))).unwrap_err();
        assert!(declined.contains("did not allow") && declined.contains("testing desktop"), "{declined}");
        let old = lend("x", |_| Err(Error::Refused("bad request: unknown variant `user_desk`".into()))).unwrap_err();
        assert!(old.contains("older than these tools"), "{old}");
        let busy = lend("x", |_| Err(Error::Refused("NovaOS is already asking the user about another request".into()))).unwrap_err();
        assert!(busy.contains("already asking") && busy.contains("stay where they were"), "{busy}");
    }

    /// A NovaOS that answers each control request with `reply`, once.
    fn novaos(reply: nova_ipc::Message) -> (std::path::PathBuf, std::thread::JoinHandle<String>) {
        use std::io::{BufRead, Write};
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("nova-mcp-lend-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("comp.sock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            std::io::BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
            stream.write_all(&nova_ipc::to_line(&reply)).unwrap();
            line
        });
        (socket, served)
    }

    /// The whole of `desk_use("user")` against a NovaOS that says no, then
    /// yes: the tools move only on the user's yes (the regression of
    /// 2026-11-14: an agent chose the user's desktop for a live check).
    #[test]
    fn the_tools_move_to_the_users_desktop_only_when_novaos_says_the_user_agreed() {
        let _alone = crate::host::one_test_on_the_switch();
        let before = target();
        let call = |socket: &std::path::Path| {
            let mut outer = nova_ipc::Client::connect_to(socket).unwrap();
            lend("закрыть окно", |req| outer.request(req))
        };
        let (socket, served) = novaos(nova_ipc::Message::Error { message: "the user declined: theirs to lend".into() });
        assert!(call(&socket).unwrap_err().contains("did not allow"));
        assert!(served.join().unwrap().contains(r#""op":"user_desk""#));
        assert_eq!(target(), before, "a refusal moves nothing");
        let (socket, served) = novaos(nova_ipc::Message::Ok);
        assert_eq!(call(&socket), Ok(()));
        assert!(served.join().unwrap().contains("закрыть окно"), "the user reads why");
    }

    #[test]
    fn a_missing_stand_is_refused_without_changing_the_selected_desktop() {
        let _alone = crate::host::one_test_on_the_switch();
        let before = target();
        let socket = std::env::temp_dir().join(format!("nova-mcp-absent-stand-{}.sock", std::process::id()));
        let err = select_stand("no-such-stand-here", socket).unwrap_err();
        assert!(err.contains("No stand «no-such-stand-here» runs"), "{err}");
        assert_eq!(target(), before);
    }

    #[test]
    fn switching_is_refused_while_held_and_only_switches_wait() {
        let desk = AgentDesk::new(Arc::new(Held(Some("A test session is running on the user's desktop: test_finish it first."))));
        for (tool, args) in [("desk_use", json!({ "target": "agent" })), ("desk_use", json!({ "target": "user" })), ("desk_open", json!({})), ("desk_close", json!({}))] {
            let err = desk.call(tool, &args).unwrap().unwrap_err();
            assert!(err.contains("test_finish"), "{tool}: {err}");
            assert!(desk.switches_desk(tool), "{tool}");
        }
        assert!(!desk.switches_desk("desk_status") && !desk.switches_desk("click"));
    }

    #[test]
    fn status_says_where_the_tools_act() {
        let info = DeskInfo { running: true, window: Some(7), pid: None, wayland: "wayland-nova-agent".into(), socket: "/s".into() };
        let text = describe(&info, &Target::Agent("/s".into()));
        assert!(text.contains("open (window 7") && text.contains("act on your desktop"), "{text}");
        let text = describe(&DeskInfo { running: false, ..info }, &Target::User);
        assert!(text.contains("closed") && text.contains("user's desktop"), "{text}");
    }
}
