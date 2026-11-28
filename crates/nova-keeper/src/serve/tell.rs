// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Telling the compositor that this session types out output letter by
//! letter (`term_typing`), so the system's typing is heard meanwhile
//! (Settings → Звуки → «Звук печати системы»). It says `on` when typing
//! starts and again every [`RENEW`] while it goes on, `off` when it ends:
//! a session that dies mid-line is let go by the compositor once it stops
//! hearing the renewals. The socket is written on a thread of its own,
//! started with the first typing, so the pump never waits for the
//! compositor; a compositor that is not there (NovaOS restarting) misses
//! the news, and nothing else happens.

use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

/// How often a session that goes on typing says so again: well inside the
/// compositor's lease (`chrome/typing_out.rs`, 2.5 s).
pub const RENEW: Duration = Duration::from_secs(1);

pub struct Tell {
    session: u32,
    /// When `on` was said last, while typing.
    said_on: Option<Instant>,
    tx: Option<Sender<bool>>,
}

impl Tell {
    pub fn new(session: u32) -> Self {
        Self { session, said_on: None, tx: None }
    }

    /// The session types (`typing`) at `now`: say what is news, or due again.
    pub fn typing(&mut self, typing: bool, now: Instant) {
        match (typing, self.said_on) {
            (true, Some(at)) if now.duration_since(at) < RENEW => {}
            (true, _) => {
                self.said_on = Some(now);
                self.say(true);
            }
            (false, Some(_)) => {
                self.said_on = None;
                self.say(false);
            }
            (false, None) => {}
        }
    }

    fn say(&mut self, on: bool) {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel();
            let session = self.session;
            if let Err(e) = nova_panic::spawn("tell", move || serve(session, rx)) {
                eprintln!("nova-keeper: session {session}: cannot start telling the compositor about typing: {e}");
                return;
            }
            self.tx = Some(tx);
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(on);
        }
    }
}

/// Pass each word on, the latest when several wait; one connection kept,
/// made again after an error.
fn serve(session: u32, rx: Receiver<bool>) {
    let mut client: Option<nova_ipc::Client> = None;
    let mut failed = false;
    while let Ok(mut on) = rx.recv() {
        while let Ok(later) = rx.try_recv() {
            on = later;
        }
        let req = nova_ipc::Request::TermTyping { session, on };
        for _ in 0..2 {
            let sent = match client.as_mut() {
                Some(c) => c.act(&req).map_err(|e| e.to_string()),
                None => nova_ipc::Client::connect().map_err(|e| e.to_string()).and_then(|mut c| {
                    let sent = c.act(&req).map_err(|e| e.to_string());
                    client = Some(c);
                    sent
                }),
            };
            match sent {
                Ok(()) => {
                    failed = false;
                    break;
                }
                Err(e) => {
                    client = None;
                    if !failed {
                        eprintln!("nova-keeper: session {session}: the compositor did not hear about typing: {e}");
                        failed = true;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A teller whose words land in a channel instead of the socket.
    fn heard(tell: &mut Tell) -> Receiver<bool> {
        let (tx, rx) = mpsc::channel();
        tell.tx = Some(tx);
        rx
    }

    #[test]
    fn it_says_the_news_and_renews_while_typing_goes_on() {
        let t0 = Instant::now();
        let mut tell = Tell::new(3);
        let rx = heard(&mut tell);
        tell.typing(false, t0);
        tell.typing(true, t0);
        tell.typing(true, t0 + Duration::from_millis(500));
        tell.typing(true, t0 + RENEW);
        tell.typing(false, t0 + RENEW + Duration::from_millis(100));
        tell.typing(false, t0 + RENEW * 2);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true, true, false], "on, on again after a second, off once");
    }
}
