// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Programs and folders: the installed apps listed, started, hidden or
//! removed as «Программы» does, and a folder shown in Files. The disk is
//! read off the main thread, so every reply comes later.

use super::{Answer, Asker, Handler};
use crate::programs::scan::Ask;
use crate::state::NovaState;
use nova_ipc::Request;

/// What the requests about programs need of the compositor.
pub(crate) trait Programs {
    /// Read the installed apps and do `ask`; the reply comes once they are read.
    fn ask_apps(&mut self, asker: Asker, ask: Ask) -> Result<(), String>;
    /// Show `path` in Files; the reply comes once the path is looked at.
    fn open_folder(&mut self, asker: Asker, path: String) -> Answer;
}

pub(crate) struct Apps;

impl<S: Programs> Handler<S> for Apps {
    fn name(&self) -> &'static str {
        "apps"
    }

    fn takes(&self, req: &Request) -> bool {
        use Request as R;
        matches!(req, R::Apps | R::AppList | R::Launch { .. } | R::HideApp { .. } | R::ShowHiddenApps { .. } | R::RemoveApp { .. } | R::OpenFolder { .. })
    }

    fn handle(&self, state: &mut S, asker: Asker, req: Request) -> Answer {
        if let Request::OpenFolder { path } = req {
            return state.open_folder(asker, path);
        }
        match Ask::of(req) {
            Some(ask) => Answer::later(state.ask_apps(asker, ask)),
            None => Answer::error("not a request about apps"),
        }
    }
}

impl Programs for NovaState {
    fn ask_apps(&mut self, asker: Asker, ask: Ask) -> Result<(), String> {
        NovaState::ask_apps(self, asker.id, ask)
    }

    fn open_folder(&mut self, asker: Asker, path: String) -> Answer {
        self.ipc_open_folder(asker.id, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Door;

    struct Fake(Result<(), String>);

    impl Programs for Fake {
        fn ask_apps(&mut self, _: Asker, _: Ask) -> Result<(), String> {
            self.0.clone()
        }
        fn open_folder(&mut self, _: Asker, _: String) -> Answer {
            Answer::Later
        }
    }

    #[test]
    fn apps_are_answered_once_read() {
        let asker = Asker { id: 1, door: Door::Own };
        assert_eq!(Apps.handle(&mut Fake(Ok(())), asker, Request::Apps), Answer::Later);
        assert_eq!(Apps.handle(&mut Fake(Err("cannot read".into())), asker, Request::Launch { name: "foot".into() }), Answer::error("cannot read"));
    }
}
