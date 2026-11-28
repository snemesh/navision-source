// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `scanout` on the control socket: what a test monitor shows, read back
//! from the display after it composed its planes (vkms's writeback under
//! `nova-comp --drm`). The checks set it beside `screenshot`, which draws
//! the scene again: where the two differ, the planes showed something the
//! scene did not have — the Dock under a window on an overlay plane, a
//! cursor gone under a window.

use super::{Answer, Asker, Handler};
use crate::ipc::handle::{output_id, View};
use crate::state::NovaState;
use nova_core::OutputId;
use nova_ipc::Request;
use std::path::PathBuf;

/// What the read-back needs of the compositor.
pub(crate) trait Scanouts: View {
    /// Read back what `output` shows into the PNG at `path`; the reply
    /// comes once it is written.
    fn scanout(&mut self, asker: Asker, output: OutputId, path: PathBuf) -> Result<(), String>;
}

pub(crate) struct Scanout;

impl<S: Scanouts> Handler<S> for Scanout {
    fn name(&self) -> &'static str {
        "scanout"
    }

    fn takes(&self, req: &Request) -> bool {
        matches!(req, Request::Scanout { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        match decide(&*state, req) {
            Ok((output, path)) => Answer::later(state.scanout(asker, output, path)),
            Err(message) => Answer::error(message),
        }
    }
}

/// The output and the file a read-back is for.
fn decide(view: &impl View, req: Request) -> Result<(OutputId, PathBuf), String> {
    let Request::Scanout { output, path } = req else { return Err("not a scanout".into()) };
    let d = view.desktop();
    let output = output.map(|name| output_id(d, &name)).transpose()?.unwrap_or(d.active_output());
    let path = PathBuf::from(path);
    if !path.is_absolute() {
        return Err("the path must be absolute: the compositor runs in a directory of its own".into());
    }
    Ok((output, path))
}

impl Scanouts for NovaState {
    fn scanout(&mut self, asker: Asker, output: OutputId, path: PathBuf) -> Result<(), String> {
        self.ipc_scanout(asker.id, output, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::handle::tests::fake;

    #[test]
    fn a_scanout_names_an_output_there_is_and_an_absolute_path() {
        let f = fake();
        let out = f.desktop.active_output();
        let req = |output: Option<&str>, path: &str| decide(&f, Request::Scanout { output: output.map(Into::into), path: path.into() });
        assert_eq!(req(None, "/tmp/s.png"), Ok((out, PathBuf::from("/tmp/s.png"))));
        assert!(req(None, "s.png").unwrap_err().contains("absolute"));
        assert!(req(Some("NOPE-1"), "/tmp/s.png").unwrap_err().contains("no output NOPE-1"));
    }
}
