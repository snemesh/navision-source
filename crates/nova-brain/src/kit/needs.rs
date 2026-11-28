// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Поставить» on a program a plugin needs ([`nova_vet::needs`]): the
//! plugin's language server runs it, and Claude Code does not find it. The
//! command (with no root: `rustup component add rust-analyzer`, or a link
//! into `~/.local/bin`) runs on a thread of its own for as long as it takes
//! (rustup fetches over the network) and is killed with the window or
//! «Отменить»; then every card and row that named the program shows it found.

use super::run::{Run, Runs};
use crate::BrainApp;
use nova_vet::needs::{Found, Need};
use nova_vet::Stop;
use std::sync::mpsc::{channel, Receiver, Sender};

/// What came of an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub program: String,
    pub ok: bool,
    pub text: String,
}

/// An install's end: of which run, of which program.
type End = (Run, String, Result<Found, String>);

/// The installs of needed programs: one at a time.
pub struct Needs {
    tx: Sender<End>,
    rx: Receiver<End>,
    /// The runs: only the live one's end is taken in, a killed one's is let go.
    runs: Runs,
    /// The program being installed, and what calls it off.
    doing: Option<(String, Stop)>,
    pub said: Option<Said>,
}

impl Default for Needs {
    fn default() -> Self {
        let (tx, rx) = channel();
        Needs { tx, rx, runs: Runs::default(), doing: None, said: None }
    }
}

impl Needs {
    /// The program being installed now.
    pub fn doing(&self) -> Option<&str> {
        self.doing.as_ref().map(|(p, _)| p.as_str())
    }
}

impl Drop for Needs {
    fn drop(&mut self) {
        if let Some((_, stop)) = self.doing.take() {
            stop.stop();
        }
    }
}

impl BrainApp {
    /// The need for `program` the page shows: on the gate's card, or an
    /// installed plugin's.
    fn need(&self, program: &str) -> Option<Need> {
        let kit = &self.projects.kit;
        let gate = self.gate().map(|p| p.needs.as_slice()).unwrap_or(&[]);
        let installed = kit.plugins.needs.iter().flat_map(|(_, n)| n.iter());
        gate.iter().chain(installed).find(|n| n.program == program).cloned()
    }

    /// «Поставить» on `program`: its install runs, unless another does.
    pub fn install_need(&mut self, program: &str) {
        if self.projects.kit.needs.doing.is_some() {
            return;
        }
        let Some(need) = self.need(program).filter(|n| n.install.as_ref().is_some_and(|i| !i.root)) else { return };
        let n = &mut self.projects.kit.needs;
        let (stop, tx, run) = (Stop::new(), n.tx.clone(), n.runs.start());
        let thread_stop = stop.clone();
        let spawned = nova_jobs::spawn("nova-brain-need", self.wake.clone(), move || {
            let _ = tx.send((run, need.program.clone(), nova_vet::needs::install(&need, &thread_stop)));
        });
        let n = &mut self.projects.kit.needs;
        match spawned {
            Ok(_) => {
                n.doing = Some((program.to_string(), stop));
                n.said = None;
            }
            Err(err) => {
                n.runs.end();
                n.said = Some(Said { program: program.into(), ok: false, text: err.to_string() });
            }
        }
    }

    /// «Отменить» an install that runs: it is killed.
    pub fn cancel_need(&mut self) {
        let n = &mut self.projects.kit.needs;
        n.runs.end();
        if let Some((_, stop)) = n.doing.take() {
            stop.stop();
        }
    }

    /// Take in an install's end; true when the page changed.
    pub(crate) fn take_needs(&mut self) -> bool {
        // A killed run's end says nothing worth showing, and is not the end of the one after it.
        let n = &mut self.projects.kit.needs;
        let Some((program, result)) = std::iter::from_fn(|| n.rx.try_recv().ok()).find_map(|(run, p, r)| n.runs.is_live(run).then_some((p, r)))
        else {
            return false;
        };
        let kit = &mut self.projects.kit;
        kit.needs.runs.end();
        kit.needs.doing = None;
        let text = match &result {
            Ok(Found::Here(at) | Found::Aside(at)) => at.display().to_string(),
            Ok(Found::No) => String::new(),
            Err(why) => why.clone(),
        };
        kit.needs.said = Some(Said { program: program.clone(), ok: result.is_ok(), text });
        if let Ok(found) = result {
            let installed = kit.plugins.needs.iter_mut().flat_map(|(_, n)| n.iter_mut());
            let gate = kit.gate.pending_needs();
            for n in installed.chain(gate).filter(|n| n.program == program) {
                n.found = found.clone();
                n.install = None;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_vet::needs::Install;

    fn need(program: &str, steps: Vec<Vec<String>>, root: bool) -> Need {
        Need { server: program.into(), program: program.into(), found: Found::No, install: Some(Install { steps, root }) }
    }

    /// «Поставить» runs the install off the window's thread and says what
    /// came of it; a root one is never run by the window.
    #[test]
    fn an_install_runs_and_says_what_came_of_it() {
        let mut a = crate::tests::app();
        let failing = need("nova-brain-no-such-ls", vec![vec!["sh".into(), "-c".into(), "echo no network >&2; exit 3".into()]], false);
        a.projects.kit.plugins.needs = vec![("x@m".into(), vec![failing, need("clangd", vec![vec!["apt".into()]], true)])];
        a.install_need("clangd");
        assert!(a.projects.kit.needs.doing().is_none(), "root: shown, not run");
        a.install_need("nova-brain-no-such-ls");
        assert_eq!(a.projects.kit.needs.doing(), Some("nova-brain-no-such-ls"));
        nova_jobs::rest(&a.wake);
        a.pump();
        let said = a.projects.kit.needs.said.clone().expect("said");
        assert!(!said.ok && said.text.contains("no network"), "{said:?}");
        assert!(a.projects.kit.needs.doing().is_none());
        assert!(!a.projects.kit.plugins.needs("x@m")[0].ok(), "still not found");
    }

    /// «Отменить», then «Поставить» the same program before the killed run
    /// said its end (#1593): that end is not the new run's — no error is
    /// shown, the new run goes on and «Отменить» still reaches it.
    #[test]
    fn a_cancelled_run_s_late_end_leaves_the_next_run_alone() {
        let mut a = crate::tests::app();
        let slow = need("nova-brain-slow-ls", vec![vec!["sleep".into(), "60".into()]], false);
        a.projects.kit.plugins.needs = vec![("x@m".into(), vec![slow])];
        a.install_need("nova-brain-slow-ls");
        a.cancel_need();
        a.install_need("nova-brain-slow-ls");
        assert_eq!(a.projects.kit.needs.doing(), Some("nova-brain-slow-ls"), "the second run started");
        // The killed run answers (waited for on its channel, then handed back); the second still runs.
        let n = &a.projects.kit.needs;
        let end = n.rx.recv_timeout(nova_jobs::PATIENCE).expect("the killed run answers");
        n.tx.send(end).unwrap();
        a.pump();
        assert_eq!(a.projects.kit.needs.said, None, "the killed run's end is no error of the new one");
        assert_eq!(a.projects.kit.needs.doing(), Some("nova-brain-slow-ls"), "the new run is still shown");
        a.cancel_need();
        a.rest();
        assert!(a.projects.kit.needs.doing().is_none());
        assert_eq!(a.projects.kit.needs.said, None, "the second was called off too: it was killed, not lost");
    }
}
