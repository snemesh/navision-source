// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Each speech to its outlet ([`super::Aloud`]): the speakers' queue,
//! started with the first speech that plays here, or the client
//! ([`super::client::ToClient`]) for one asked with `sink: client`. What
//! follows a speech (`append`, `stop`, `pause`) goes where it went.

use super::{client::ToClient, queue::Ask, Aloud, Providers};
use nova_voice::Sink;

/// Makes the speakers' outlet when it is first needed.
pub type Speakers = Box<dyn FnMut() -> Box<dyn Aloud> + Send>;

pub struct Route {
    speakers: Option<Box<dyn Aloud>>,
    make: Speakers,
    client: ToClient,
}

impl Route {
    pub fn new(providers: Providers, make: Speakers) -> Self {
        Self { speakers: None, make, client: ToClient::new(providers) }
    }

    pub fn speak(&mut self, ask: Ask) {
        match ask.sink {
            Sink::Speakers => self.speakers.get_or_insert_with(&mut self.make).ask(ask),
            Sink::Client => self.client.ask(ask),
        }
    }

    /// Where speech `id` went: none when it is not here (the speakers' queue
    /// not started yet knows of no speech).
    fn of(&mut self, id: u64) -> Option<&mut (dyn Aloud + 'static)> {
        if self.client.has(id) {
            Some(&mut self.client)
        } else {
            self.speakers.as_deref_mut()
        }
    }

    pub fn append(&mut self, id: u64, text: String, more: bool) {
        if let Some(outlet) = self.of(id) {
            outlet.append(id, text, more);
        }
    }

    pub fn hush(&mut self, id: u64) {
        if let Some(outlet) = self.of(id) {
            outlet.hush(id);
        }
    }

    pub fn hold(&mut self, id: u64, paused: bool) {
        if let Some(outlet) = self.of(id) {
            outlet.hold(id, paused);
        }
    }

    /// Only a speech to the client is given within a window.
    pub fn took(&mut self, id: u64, through: u64) {
        self.client.took(id, through);
    }

}
