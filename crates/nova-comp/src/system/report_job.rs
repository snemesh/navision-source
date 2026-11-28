// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → О системе on the compositor's side: what runs here, read once
//! a session on a thread the first time the page shows ([`look`],
//! [`super::about`]); «Собрать отчёт» starts `nova-report` (a program of its own beside the
//! compositor) and a thread that waits for it to end; its last line comes
//! back through the event loop and the page shows the report. Nothing is
//! read in the compositor, nothing runs when no report is being made, and
//! nothing is sent anywhere: «Создать issue» opens GitHub's form in the
//! user's browser, filled in, and Files at the file to attach — the user
//! reads it there and publishes it themselves.

use nova_settings::report::{About, ReportDone, ReportState};
use nova_settings::{ReportAction, ReportModel, SectionModel};
use smithay::reexports::calloop::channel;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// The compositor takes explicit sync (`linux-drm-syncobj-v1`): it does
/// not yet (#1513); the report says so on NVIDIA's driver.
const EXPLICIT_SYNC: &str = "no";

/// What a report's run comes back as.
pub type Made = Result<ReportDone, String>;

/// A report being made or the last one made.
#[derive(Debug, Default)]
pub struct ReportJob {
    state: ReportState,
    about: About,
    /// [`look`] has started reading [`Self::about`].
    looked: bool,
}

/// What the job needs of the compositor.
pub(crate) trait Port {
    fn job(&mut self) -> &mut ReportJob;
    /// Wait for `rx` in the event loop and hand what comes to [`made`];
    /// false when it cannot be watched.
    fn wait_for(&mut self, rx: channel::Channel<Made>) -> bool;
    /// Wait for `rx` and hand what comes to [`about_read`].
    fn wait_about(&mut self, rx: channel::Channel<About>) -> bool;
    /// Start `argv` on the shown desktop.
    fn spawn(&mut self, argv: Vec<OsString>);
    fn toast(&mut self, text: String);
    /// The session's browser command (`scripts/nova-browser`), as the dock starts it.
    fn browser(&self) -> String;
    /// The page's model changed: Settings draws it again.
    fn touched(&mut self);
}

/// What the program's run came to: its last line read, or why there is none.
fn outcome(run: std::io::Result<std::process::Output>) -> Made {
    let out = run.map_err(|e| format!("nova-report не запустился: {e}"))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let line = said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("без объяснения").trim().to_string();
        return Err(format!("nova-report завершился с ошибкой: {line}"));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let last = stdout.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    serde_json::from_str(last).map_err(|e| format!("nova-report ответил непонятно: {e}"))
}

impl ReportJob {
    fn done(&self) -> Option<&ReportDone> {
        match &self.state {
            ReportState::Done(d) => Some(d),
            _ => None,
        }
    }

    /// The page's model: what runs here, the state and the repository.
    /// Nothing is read from disk here (the compositor's thread).
    pub fn model(&self) -> SectionModel {
        let mut state = self.state.clone();
        if let ReportState::Done(d) = &mut state {
            d.path = nova_paths::xdg::tilde(&d.path);
        }
        // The folder is read with what runs here (on its thread); named in words until then.
        let folder = if self.about.folder.is_empty() { "«Документы»".to_string() } else { self.about.folder.clone() };
        ReportModel { about: self.about.clone(), state, repo: nova_settings::report::repo(), folder }.into()
    }
}

/// The page shows: what runs here is read, the first time in this session
/// (a running compositor's build, its machine and the release installed
/// change only with a restart or an install, which the page then says).
pub(crate) fn look(p: &mut impl Port) {
    if std::mem::replace(&mut p.job().looked, true) {
        return;
    }
    let (tx, rx) = channel::channel::<About>();
    if !p.wait_about(rx) {
        return;
    }
    let renderer = nova_render::gpu::renderer().map(String::from);
    if let Err(err) = nova_panic::spawn("about", move || {
        let _ = tx.send(super::about::gather(renderer));
    }) {
        tracing::warn!(%err, "report: no thread to read what runs here");
    }
}

/// What runs here was read.
pub(crate) fn about_read(p: &mut impl Port, about: About) {
    tracing::info!(build = %about.build, waiting = about.waiting, "report: what runs here");
    p.job().about = about;
    p.touched();
}

/// What a button of the page does.
pub(crate) fn act(p: &mut impl Port, a: ReportAction) {
    let done = p.job().done().cloned();
    match (a, done) {
        (ReportAction::Make, _) | (ReportAction::Issue, None) => make(p, a == ReportAction::Issue),
        (ReportAction::Issue, Some(d)) => issue(p, &d),
        (ReportAction::Show, Some(d)) => p.spawn(crate::state::files_argv(Path::new(&d.path))),
        (ReportAction::Open, Some(d)) => p.spawn(nova_launch::open_argv(Path::new(&d.path))),
        (ReportAction::Show | ReportAction::Open, None) => {}
    }
}

/// Start `nova-report`; `issue`: open the form once it is made. Asked
/// again while one is made, it only takes the `issue` on.
fn make(p: &mut impl Port, issue: bool) {
    if let ReportState::Making { issue: already } = &mut p.job().state {
        *already |= issue;
        return;
    }
    let (tx, rx) = channel::channel::<Made>();
    if !p.wait_for(rx) {
        p.job().state = ReportState::Failed("Navision не смогла дождаться отчёта: подробности в журнале".into());
        p.touched();
        return;
    }
    let program = nova_launch::sibling("nova-report");
    // It waits while the program runs: each of its probes has its own
    // limit (`nova_report::host::PROGRAM_WAIT`), so it ends.
    let spawned = nova_panic::spawn("report", move || {
        let run = Command::new(&program).args(["--json", "--explicit-sync", EXPLICIT_SYNC]).stdin(std::process::Stdio::null()).output();
        let _ = tx.send(outcome(run));
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "report: no thread to make a report");
        p.job().state = ReportState::Failed(format!("Navision не смогла начать отчёт: {err}"));
        p.touched();
        return;
    }
    tracing::info!(issue, "report: making a system report");
    p.job().state = ReportState::Making { issue };
    p.touched();
}

/// The program ended with `done`.
pub(crate) fn made(p: &mut impl Port, done: Made) {
    let issue = matches!(p.job().state, ReportState::Making { issue: true });
    match done {
        Ok(d) => {
            tracing::info!(path = %d.path, gaps = d.gaps, findings = d.lines.len(), "report: made");
            p.toast(format!("Отчёт сохранён: {}", nova_paths::xdg::tilde(&d.path)));
            if issue {
                self::issue(p, &d);
            }
            p.job().state = ReportState::Done(d);
        }
        Err(why) => {
            tracing::warn!(%why, "report: not made");
            p.job().state = ReportState::Failed(why);
        }
    }
    p.touched();
}

/// GitHub's form in the browser, and Files at the file to attach.
fn issue(p: &mut impl Port, d: &ReportDone) {
    if !d.issue_url.starts_with("https://github.com/") {
        return;
    }
    let agent_desk = std::env::var_os("NOVA_AGENT_DESK").is_some();
    p.spawn(opener(agent_desk, &p.browser(), &d.issue_url));
    p.spawn(crate::state::files_argv(Path::new(&d.path)));
}

/// What opens the issue's form: the user's own browser (`xdg-open`), or on an
/// agent's desk the desk's browser, whose profile is its own — the user's
/// browser would take the address into its running window on the user's desk.
fn opener(agent_desk: bool, browser: &str, url: &str) -> Vec<OsString> {
    let mut argv: Vec<OsString> = if agent_desk { nova_launch::words(browser).into_iter().map(Into::into).collect() } else { Vec::new() };
    if argv.is_empty() {
        argv.push("xdg-open".into());
    }
    argv.push(url.into());
    argv
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn out(code: i32, stdout: &str, stderr: &str) -> std::io::Result<std::process::Output> {
        Ok(std::process::Output { status: std::process::ExitStatus::from_raw(code << 8), stdout: stdout.into(), stderr: stderr.into() })
    }

    #[derive(Default)]
    struct Fake {
        job: ReportJob,
        spawned: Vec<Vec<OsString>>,
        toasts: Vec<String>,
    }

    impl Port for Fake {
        fn job(&mut self) -> &mut ReportJob {
            &mut self.job
        }
        fn wait_for(&mut self, _: channel::Channel<Made>) -> bool {
            true
        }
        fn wait_about(&mut self, _: channel::Channel<About>) -> bool {
            true
        }
        fn spawn(&mut self, argv: Vec<OsString>) {
            self.spawned.push(argv);
        }
        fn toast(&mut self, text: String) {
            self.toasts.push(text);
        }
        fn touched(&mut self) {}
        fn browser(&self) -> String {
            "'/opt/nova/scripts/nova-browser'".into()
        }
    }

    #[test]
    fn issue_opens_the_form_and_the_file_only_once_a_report_is_made() {
        let mut p = Fake::default();
        p.job.state = ReportState::Making { issue: false };
        act(&mut p, ReportAction::Make);
        assert!(p.spawned.is_empty(), "one report at a time");
        act(&mut p, ReportAction::Issue);
        assert_eq!(p.job.state, ReportState::Making { issue: true }, "«Создать issue» pressed while it is made is kept");
        let d = ReportDone { path: "/home/u/Documents/r.md".into(), issue_url: "https://github.com/snemesh/navision/issues/new?title=x".into(), ..Default::default() };
        made(&mut p, Ok(d));
        assert_eq!(p.spawned.len(), 2, "the form and Files");
        assert_eq!(p.spawned[0][0], "xdg-open");
        assert!(matches!(p.job.state, ReportState::Done(_)) && p.toasts[0].contains("r.md"));
        act(&mut p, ReportAction::Open);
        assert_eq!(p.spawned.len(), 3);
        made(&mut p, Err("нет места".into()));
        assert_eq!(p.job.state, ReportState::Failed("нет места".into()));
    }

    #[test]
    fn on_an_agents_desk_the_form_opens_in_the_desks_own_browser() {
        let url = "https://github.com/snemesh/navision/issues/new";
        assert_eq!(opener(false, "'/opt/nova/scripts/nova-browser'", url), ["xdg-open", url]);
        assert_eq!(opener(true, "'/opt/nova/scripts/nova-browser'", url), ["/opt/nova/scripts/nova-browser", url]);
        assert_eq!(opener(true, "", url), ["xdg-open", url], "no browser command: the default one");
    }

    #[test]
    fn the_last_line_is_the_report_and_a_failure_says_why() {
        let done = outcome(out(0, "noise\n{\"path\":\"/home/u/Documents/r.md\",\"headline\":\"Найдено\"}\n", "")).unwrap();
        assert_eq!(done.path, "/home/u/Documents/r.md");
        assert_eq!(outcome(out(1, "", "nova-report: cannot save the report in /x: denied\n")).unwrap_err(), "nova-report завершился с ошибкой: nova-report: cannot save the report in /x: denied");
        assert!(outcome(out(0, "not json", "")).unwrap_err().starts_with("nova-report ответил непонятно"));
        assert!(outcome(Err(std::io::Error::from(std::io::ErrorKind::NotFound))).unwrap_err().starts_with("nova-report не запустился"));
    }
}
