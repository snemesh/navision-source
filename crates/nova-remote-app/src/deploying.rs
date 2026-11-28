// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An install started with «Развернуть»: main taken on this Mac and `ssh`
//! on a worker thread ([`nova_remote_client::deploy`]), its lines and its end sent to the
//! window's loop as [`Wake::Deploy`], and what the page shows of it.

use crate::live::{Wake, Waker};
use crate::ui::deploy::Now;
use nova_remote_client::deploy::{self, Failed, Progress, Source, SystemStream};
use nova_remote_client::Server;

/// What the worker says.
#[derive(Debug)]
pub enum Step {
    /// A line the server printed.
    Line(String),
    /// It ended: installed, or why not.
    Done(Result<(), Failed>),
}

/// The install under way, or the last one that failed.
pub struct Deploying {
    pub server: Server,
    pub now: Now,
}

impl Deploying {
    /// Start installing on `server` with `password` for sudo.
    pub fn start(server: Server, password: String, waker: Waker) -> Self {
        let on = server.clone();
        let spawned = std::thread::Builder::new()
            .name("remote-deploy".into())
            .spawn(move || {
                let wake = waker.clone();
                let mut line = |l: &str| wake(Wake::Deploy(Step::Line(l.to_owned())));
                line("== Беру свежий main на этом Mac");
                let done = Source::take().and_then(|main| {
                    line(&format!("  {}", main.commit()));
                    deploy::run(&SystemStream, &on, &password, Box::new(main), &mut line)
                });
                drop(password);
                waker(Wake::Deploy(Step::Done(done)));
            });
        let now = match spawned {
            Ok(_) => Now::Running(Progress::default()),
            Err(err) => Now::Failed(format!("Не удалось начать: {err}")),
        };
        Self { server, now }
    }

    pub fn running(&self) -> bool {
        matches!(self.now, Now::Running(_))
    }

    /// A line the server printed.
    pub fn line(&mut self, line: &str) {
        if let Now::Running(progress) = &mut self.now {
            progress.line(line);
        }
    }
}
