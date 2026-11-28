// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Transport hook for the pending settings view. Rendering is deliberately not connected yet.
use nova_brain::dispatcher_settings::{request_at, Message, Request};
use nova_app::{worker::{Order, Worker}, Waker};
use nova_brain::dispatcher_settings::Controller;
use std::path::PathBuf;

pub struct Transport {
    worker: Worker<Request, Message>,
}

impl Transport {
    pub fn new(socket: PathBuf, wake: Waker) -> Self {
        let worker = Worker::new("nova-brain-dispatcher-settings", Order::InTurn, wake, move |request| {
            request_at(&socket, &request)
        });
        Self { worker }
    }

    pub fn send(&self, request: Request) { self.worker.push(request); }

    /// Call after the worker's wake, outside paint.
    pub fn pump(&self, controller: &mut Controller) -> bool {
        let mut changed = false;
        for message in self.worker.answers() { changed |= controller.receive(message); }
        changed
    }

    pub fn busy(&self) -> bool { self.worker.busy() }
}
