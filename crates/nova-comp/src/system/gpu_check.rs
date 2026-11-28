// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The check of the graphics driver at login (#1630): once a session on a
//! monitor starts, `nova-report --gpu-check` (a program of its own, on a
//! thread that waits for it) reads the card and its driver by the report's
//! rules; when `scripts/install-gpu` can put something right that the
//! person did not turn down before, the banner at the top right says what
//! is wrong and what will be done. A click runs `install-gpu` through
//! `nova-sudo` (the password window shows the command) and the banner says
//! how it goes, line by line, for as long as it runs — apt and DKMS take
//! minutes, nothing cuts them; the cross is «Не сейчас», remembered by the
//! problem's key. Nothing runs or wakes after the check unless the person
//! asks.

use nova_settings::report::GpuOffer;
use smithay::reexports::calloop::channel;
use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

/// Tests only: the check's command instead of `nova-report --gpu-check`,
/// on any backend (a headless copy too). With it `install-gpu` is never
/// run: «Починить» runs [`FIX_ENV`], and without that it refuses.
pub const CHECK_ENV: &str = "NOVA_GPU_CHECK";
/// Tests only: the command «Починить» runs instead of `nova-sudo install-gpu`.
pub const FIX_ENV: &str = "NOVA_GPU_FIX";
/// The fix's whole output, kept for the person to read.
const FIX_LOG: &str = "gpu-fix.log";

/// What a run of the check or the fix sends back.
#[derive(Debug)]
pub enum Heard {
    Checked(Result<GpuOffer, String>),
    /// A line the fix said.
    Line(String),
    Ended(Ended),
}

/// How the fix ended.
#[derive(Debug, Default, PartialEq)]
pub struct Ended {
    pub ok: bool,
    pub reboot: bool,
    /// Its lines with «!»: what did not work, or what to do at the reboot (MOK).
    pub warnings: Vec<String>,
    /// Why it did not start or was refused.
    pub why: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
enum Stage {
    #[default]
    Idle,
    Checking,
    Offer(GpuOffer),
    /// `line`: the last it said; `hidden`: the cross put the banner away, the end shows it again.
    Fixing { line: String, hidden: bool },
    Fixed(Ended),
    Failed(String),
    Gone,
}

/// The commands, chosen once.
#[derive(Debug, Clone, Default, PartialEq)]
struct Programs {
    check: Vec<OsString>,
    /// None: a test that gave no stand-in for the fix.
    fix: Option<Vec<OsString>>,
    dismiss: Vec<OsString>,
}

#[derive(Debug, Default)]
pub struct GpuCheck {
    stage: Stage,
    programs: Programs,
    /// What the banner shows: its first line, and the lines under it.
    view: Option<(String, String)>,
}

/// What the check needs of the compositor.
pub(crate) trait Port {
    fn gpu(&mut self) -> &mut GpuCheck;
    /// Hand what comes on `rx` to [`heard`] in the event loop; false when it cannot be watched.
    fn listen(&mut self, rx: channel::Channel<Heard>) -> bool;
    /// The banner changed.
    fn shown(&mut self);
}

/// The test's command `var`, in words, when it is set.
fn test_words(var: &str) -> Option<Vec<OsString>> {
    std::env::var(var).ok().filter(|v| !v.trim().is_empty()).map(|v| nova_launch::words(&v).into_iter().map(Into::into).collect())
}

/// `install-gpu` of the running build: its `scripts/` beside `target/release`.
fn install_gpu() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.parent()?.parent()?.join("scripts/install-gpu")).filter(|p| p.is_file())
}

impl Programs {
    /// On a monitor: the real ones; elsewhere only a test's ([`CHECK_ENV`]).
    fn chosen(monitor: bool, drawn: Option<(&str, &str)>) -> Option<Self> {
        let report: OsString = nova_launch::sibling("nova-report").into();
        let dismiss = vec![report.clone(), "--gpu-dismiss".into()];
        if let Some(check) = test_words(CHECK_ENV) {
            return Some(Self { check, fix: test_words(FIX_ENV), dismiss });
        }
        if !monitor {
            return None;
        }
        let mut check: Vec<OsString> = vec![report, "--gpu-check".into(), "--json".into()];
        if let Some((driver, renderer)) = drawn {
            check.extend(["--driver".into(), driver.into(), "--renderer".into(), renderer.into()]);
        }
        let fix = install_gpu().map(|script| vec![nova_launch::sibling(nova_root::SUDO).into(), script.into()]);
        Some(Self { check, fix, dismiss })
    }
}

/// The last line of the check's output as the offer.
fn offer(run: std::io::Result<std::process::Output>) -> Result<GpuOffer, String> {
    let out = run.map_err(|e| format!("nova-report did not start: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!("nova-report failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    serde_json::from_str(stdout.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("")).map_err(|e| format!("nova-report said no offer: {e}"))
}

/// Start the check, once; `monitor`: the session is on a monitor (the
/// udev backend, not a nested or headless copy); `drawn`: its DRM driver
/// and GL renderer.
pub(crate) fn start(p: &mut impl Port, monitor: bool, drawn: Option<(&str, &str)>) {
    if p.gpu().stage != Stage::Idle {
        return;
    }
    let Some(programs) = Programs::chosen(monitor, drawn) else { return };
    let (tx, rx) = channel::channel::<Heard>();
    if !p.listen(rx) {
        return;
    }
    let argv = programs.check.clone();
    // It waits while the program runs: each of its probes has its own
    // limit (`nova_report::host::PROGRAM_WAIT`), so it ends.
    let spawned = nova_panic::spawn("gpu-check", move || {
        let run = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).output();
        let _ = tx.send(Heard::Checked(offer(run)));
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "gpu check: no thread");
        return;
    }
    let gpu = p.gpu();
    gpu.programs = programs;
    gpu.stage = Stage::Checking;
}

/// What a run sent.
pub(crate) fn heard(p: &mut impl Port, what: Heard) {
    let gpu = p.gpu();
    match what {
        Heard::Checked(Ok(offer)) if offer.ask => {
            tracing::info!(key = %offer.key, problem = %offer.problem, "gpu check: a fix to offer");
            gpu.stage = Stage::Offer(offer);
        }
        Heard::Checked(Ok(offer)) => {
            tracing::info!(key = %offer.key, "gpu check: nothing to offer (none, or turned down before)");
            gpu.stage = Stage::Gone;
        }
        Heard::Checked(Err(why)) => {
            tracing::warn!(%why, "gpu check: not made");
            gpu.stage = Stage::Gone;
        }
        Heard::Line(line) => {
            if let Stage::Fixing { line: last, .. } = &mut gpu.stage {
                *last = line;
            }
        }
        Heard::Ended(end) => {
            tracing::info!(ok = end.ok, reboot = end.reboot, warnings = end.warnings.len(), why = end.why.as_deref().unwrap_or(""), "gpu fix: ended");
            gpu.stage = match end.why.clone() {
                Some(why) => Stage::Failed(why),
                None => Stage::Fixed(end),
            };
        }
    }
    p.gpu().view = view(&p.gpu().stage);
    p.shown();
}

/// A click on the banner (`open`) or its cross.
pub(crate) fn act(p: &mut impl Port, open: bool) {
    let stage = std::mem::take(&mut p.gpu().stage);
    p.gpu().stage = match (stage, open) {
        (Stage::Offer(offer), true) => fix(p, &offer),
        (Stage::Offer(offer), false) => {
            dismiss(p.gpu().programs.dismiss.clone(), offer.key);
            Stage::Gone
        }
        (Stage::Fixing { line, .. }, false) => Stage::Fixing { line, hidden: true },
        (s @ Stage::Fixing { .. }, true) => s,
        (_, _) => Stage::Gone,
    };
    p.gpu().view = view(&p.gpu().stage);
    p.shown();
}

/// «Не сейчас»: remembered by `nova-report --gpu-dismiss KEY` on a thread of its own.
fn dismiss(mut argv: Vec<OsString>, key: String) {
    tracing::info!(%key, "gpu check: not now");
    argv.push(key.into());
    let spawned = nova_panic::spawn("gpu-dismiss", move || match Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).status() {
        Ok(s) if s.success() => {}
        Ok(s) => tracing::warn!(status = %s, "gpu check: the refusal was not remembered"),
        Err(err) => tracing::warn!(%err, "gpu check: the refusal was not remembered"),
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "gpu check: no thread to remember the refusal");
    }
}

/// «Починить»: the fix on a thread that waits for it as long as it runs.
fn fix(p: &mut impl Port, offer: &GpuOffer) -> Stage {
    let Some(argv) = p.gpu().programs.fix.clone() else {
        tracing::warn!("gpu fix: no fix command (a test without NOVA_GPU_FIX, or no scripts/install-gpu beside this build)");
        return Stage::Failed("В этой сборке нет scripts/install-gpu".into());
    };
    let (tx, rx) = channel::channel::<Heard>();
    if !p.listen(rx) {
        return Stage::Failed("NovaOS не может дождаться починки: подробности в журнале".into());
    }
    tracing::info!(key = %offer.key, program = ?argv, "gpu fix: started");
    let log = nova_paths::xdg::state_home().join("nova").join(FIX_LOG);
    let spawned = nova_panic::spawn("gpu-fix", move || {
        let end = run_fix(&argv, &log, &mut |line| {
            let _ = tx.send(Heard::Line(line));
        });
        let _ = tx.send(Heard::Ended(end));
    });
    match spawned {
        Ok(_) => Stage::Fixing { line: String::new(), hidden: false },
        Err(err) => Stage::Failed(format!("NovaOS не смогла начать починку: {err}")),
    }
}

/// Run `argv` to its end — no limit: `apt` and DKMS take minutes, and the
/// password window waits for the person — its output into `log` and each
/// line of it to `said`.
fn run_fix(argv: &[OsString], log: &std::path::Path, said: &mut dyn FnMut(String)) -> Ended {
    if let Some(dir) = log.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut file = std::fs::File::create(log).map_err(|err| tracing::warn!(%err, log = %log.display(), "gpu fix: no log file")).ok();
    let (reader, writer) = match std::io::pipe() {
        Ok(p) => p,
        Err(e) => return Ended { why: Some(format!("Не удалось начать починку: {e}")), ..Default::default() },
    };
    let both = writer.try_clone();
    let child = both.and_then(|err| Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(writer).stderr(err).spawn());
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return Ended { why: Some(format!("Починка не запустилась: {e}")), ..Default::default() },
    };
    let mut end = Ended::default();
    let mut last = String::new();
    for line in std::io::BufReader::new(reader).lines().map_while(Result::ok) {
        if let Some(f) = file.as_mut() {
            let _ = writeln!(f, "{line}");
        }
        let text = line.trim();
        match text {
            "" => continue,
            "reboot=yes" => end.reboot = true,
            "reboot=no" => {}
            t if t.starts_with("== ") => said(t.trim_start_matches("== ").to_string()),
            t => {
                if let Some(w) = t.strip_prefix("! ") {
                    end.warnings.push(w.to_string());
                }
                last = t.to_string();
                said(last.clone());
            }
        }
    }
    let status = child.wait();
    end.ok = status.as_ref().is_ok_and(|s| s.success());
    if let Some(refused) = last.strip_prefix("nova-sudo:").map(str::trim) {
        end.why = Some(if refused.starts_with("отказано") { "Пароль не введён: ничего не изменено".into() } else { refused.to_string() });
    } else if !end.ok && end.warnings.is_empty() {
        end.why = Some(format!("Починка завершилась с ошибкой: {}", if last.is_empty() { "без объяснения".into() } else { last }));
    }
    end
}

/// The banner's first line and the two under it for `stage`; none: it shows nothing.
fn view(stage: &Stage) -> Option<(String, String)> {
    lines(stage).map(|(title, text, hint)| (title, if text.is_empty() { hint } else { format!("{text}\n{hint}") }))
}

fn lines(stage: &Stage) -> Option<(String, String, String)> {
    let log = format!("Журнал: ~/.local/state/nova/{FIX_LOG}");
    match stage {
        Stage::Offer(o) => Some((o.problem.clone(), format!("Починю: {}", o.does.join(", ")), "Нажмите — починить, × — не сейчас".into())),
        Stage::Fixing { hidden: true, .. } => None,
        Stage::Fixing { line, .. } => Some(("чиню драйвер".into(), if line.is_empty() { "Жду пароль администратора…".into() } else { line.clone() },
            "Это займёт несколько минут".into())),
        Stage::Fixed(e) if !e.ok => Some(("починено не всё".into(), e.warnings.first().cloned().unwrap_or_default(), log)),
        Stage::Fixed(e) => {
            // The whole warning is in the log; the banner has room for what to do.
            let mok = e.warnings.iter().any(|w| w.contains("MOK"));
            let text = match (mok, e.reboot) {
                (true, _) => "При перезагрузке подтвердите ключ MOK",
                (false, true) => "Перезагрузите компьютер",
                (false, false) => "Всё на месте",
            };
            Some(("готово".into(), text.into(), log))
        }
        Stage::Failed(why) => Some(("не получилось".into(), why.clone(), log)),
        Stage::Idle | Stage::Checking | Stage::Gone => None,
    }
}

impl GpuCheck {
    /// The banner's first line and what it says under it, while it shows.
    pub fn view(&self) -> Option<(&str, &str)> {
        self.view.as_ref().map(|(a, b)| (a.as_str(), b.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        gpu: GpuCheck,
        shown: usize,
    }

    impl Port for Fake {
        fn gpu(&mut self) -> &mut GpuCheck {
            &mut self.gpu
        }
        fn listen(&mut self, _: channel::Channel<Heard>) -> bool {
            true
        }
        fn shown(&mut self) {
            self.shown += 1;
        }
    }

    fn nouveau() -> GpuOffer {
        GpuOffer { key: "nvidia-driver".into(), ask: true, problem: "NVIDIA на nouveau".into(), does: vec!["поставлю драйвер NVIDIA".into()],
            reboot: true }
    }

    #[test]
    fn an_offer_shows_and_the_cross_turns_it_down() {
        let mut p = Fake::default();
        heard(&mut p, Heard::Checked(Ok(nouveau())));
        let (title, text) = p.gpu.view().expect("the banner");
        let (text, hint) = text.split_once('\n').expect("two lines");
        assert_eq!((title, text, hint), ("NVIDIA на nouveau", "Починю: поставлю драйвер NVIDIA", "Нажмите — починить, × — не сейчас"));
        // The dismissal runs a program: a harmless one here.
        p.gpu.programs.dismiss = vec!["true".into()];
        act(&mut p, false);
        assert_eq!(p.gpu.stage, Stage::Gone);
        assert!(p.gpu.view().is_none());
    }

    #[test]
    fn nothing_to_offer_or_turned_down_shows_nothing() {
        let mut p = Fake::default();
        heard(&mut p, Heard::Checked(Ok(GpuOffer { ask: false, ..nouveau() })));
        assert!(p.gpu.view().is_none());
        heard(&mut p, Heard::Checked(Ok(GpuOffer::default())));
        assert!(p.gpu.view().is_none());
        heard(&mut p, Heard::Checked(Err("nova-report did not start".into())));
        assert!(p.gpu.view().is_none(), "a failed check is the log's, not the person's");
    }

    #[test]
    fn a_test_without_a_stand_in_for_the_fix_never_runs_one() {
        let mut p = Fake::default();
        heard(&mut p, Heard::Checked(Ok(nouveau())));
        p.gpu.programs.fix = None;
        act(&mut p, true);
        assert!(matches!(p.gpu.stage, Stage::Failed(_)), "{:?}", p.gpu.stage);
    }

    #[test]
    fn the_fix_says_how_it_goes_and_how_it_ended() {
        let mut p = Fake { gpu: GpuCheck { stage: Stage::Fixing { line: String::new(), hidden: false }, ..Default::default() }, shown: 0 };
        assert_eq!(p.gpu.view, None);
        heard(&mut p, Heard::Line("Ставлю драйвер NVIDIA…".into()));
        assert_eq!(p.gpu.view().and_then(|v| v.1.lines().next()), Some("Ставлю драйвер NVIDIA…"));
        act(&mut p, false);
        assert!(p.gpu.view().is_none(), "the cross hides it while it runs");
        let mok = "Secure Boot включён, а драйвер собран из исходников (DKMS): при перезагрузке подтвердите его ключ (MOK)".to_string();
        heard(&mut p, Heard::Ended(Ended { ok: true, reboot: true, warnings: vec![mok], why: None }));
        let end = Some(("готово", Some("При перезагрузке подтвердите ключ MOK")));
        assert_eq!(p.gpu.view().map(|v| (v.0, v.1.lines().next())), end, "the end shows again, with the key to confirm");
        act(&mut p, true);
        assert!(p.gpu.view().is_none());
    }

    #[test]
    fn a_run_is_read_to_its_end_and_a_refused_password_is_said() {
        let dir = std::env::temp_dir().join(format!("gpu-fix-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("log");
        let sh = |script: &str| vec![OsString::from("sh"), "-c".into(), script.into()];
        let mut lines = Vec::new();
        let end = run_fix(&sh("echo '== Видеокарта NVIDIA'; echo '  Ставлю драйвер'; echo '  ! подтвердите MOK' >&2; echo reboot=yes"), &log,
            &mut |l| lines.push(l));
        assert_eq!(end, Ended { ok: true, reboot: true, warnings: vec!["подтвердите MOK".into()], why: None });
        assert_eq!(lines, ["Видеокарта NVIDIA", "Ставлю драйвер", "! подтвердите MOK"]);
        assert!(std::fs::read_to_string(&log).unwrap().contains("reboot=yes"), "the whole output is kept");
        let refused = run_fix(&sh("echo 'nova-sudo: отказано: пароль не введён' >&2; exit 1"), &log, &mut |_| {});
        assert_eq!(refused.why.as_deref(), Some("Пароль не введён: ничего не изменено"));
        let missing = run_fix(&[OsString::from("/nonexistent/install-gpu")], &log, &mut |_| {});
        assert!(missing.why.unwrap().starts_with("Починка не запустилась"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_headless_copy_checks_only_when_a_test_asks() {
        assert_eq!(Programs::chosen(false, None), None, "no monitor, no test command: no check");
    }
}
