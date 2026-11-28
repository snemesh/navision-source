// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the service's voice work runs and how it reports: one tokio
//! runtime for the whole service, built with the first job that needs it
//! (sessions, key jobs, speech, the voice page's jobs all run on it as
//! tasks), children that die with the service, and events on a job's channel.
//!
//! The runtime's two workers sleep in epoll while there is nothing to do;
//! the service itself ends when its client lets it go.

use nova_voice::Event;
use std::sync::{mpsc, OnceLock};

/// Workers of the runtime. Not a cap on jobs — any number of tasks run on
/// them — but on threads: the work is waiting on sockets and pipes, so one
/// worker would do; a second keeps a dictation's audio moving while
/// another task does a burst of CPU (decoding a WAV, base64 of speech).
const WORKERS: usize = 2;

static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();

/// Runs `task` on the service's runtime. Without a runtime (no threads
/// left in the system) the task is dropped and the reason returned: the
/// caller tells its client.
pub(crate) fn spawn(task: impl std::future::Future<Output = ()> + Send + 'static) -> Result<(), &'static str> {
    // rustls panics on the first TLS handshake without a process-wide crypto
    // provider, and a panic aborts the service. Installing twice is harmless
    // (the second call just returns Err).
    let _ = rustls::crypto::ring::default_provider().install_default();
    let runtime = RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread().worker_threads(WORKERS).thread_name("voice").enable_all().build().map_err(|err| err.to_string())
    });
    match runtime {
        Ok(runtime) => {
            runtime.spawn(task);
            Ok(())
        }
        Err(err) => {
            tracing::warn!(%err, "vox: no runtime for voice jobs");
            Err("Служба голоса не смогла запустить работу: не хватает ресурсов системы")
        }
    }
}

/// [`spawn`] for a page job that ends in `failed`: one that cannot start says why there.
pub(crate) fn spawn_or_fail(tx: &mpsc::Sender<Event>, task: impl std::future::Future<Output = ()> + Send + 'static) {
    if let Err(error) = spawn(task) {
        emit(tx, Event::Failed(error.into()));
    }
}

// A closed receiver means the service dropped this job; nothing to report.
pub(crate) fn emit(tx: &mpsc::Sender<Event>, event: Event) {
    let _ = tx.send(event);
}

pub(crate) fn emit_error(tx: &mpsc::Sender<Event>, error: &str) {
    tracing::warn!(error, "vox: voice job failed");
    emit(tx, Event::Error(error.into()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_share_one_runtime_started_on_demand() {
        let (tx, rx) = mpsc::channel();
        for n in 0..3 {
            let tx = tx.clone();
            spawn(async move {
                let _ = tx.send(std::thread::current().name().map(str::to_owned).unwrap_or_default() + &n.to_string());
            })
            .unwrap();
        }
        drop(tx);
        let names: Vec<String> = rx.iter().collect();
        assert_eq!(names.len(), 3);
        assert!(names.iter().all(|n| n.starts_with("voice")), "{names:?}");
    }
}
