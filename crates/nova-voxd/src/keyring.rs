// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The keys the service keeps in the desktop keyring through `secret-tool`:
//! Soniox's (dictation and Soniox's voice), OpenAI's (its voice and its
//! dictation) and xAI's. A key job runs on the service's runtime and
//! reports through a channel;
//! a key goes to `secret-tool` on its stdin, never as an argument.
//! When `secret-tool` brings nothing, the Secret Service is asked whether
//! the key is missing or only locked away (`nova_keyring::secrets`), so the
//! user is told to unlock the keyring, not to add a key they have.

use crate::rt::{emit, emit_error, spawn};
use nova_keyring::secrets::Found;
use nova_voice::{Event, KeyJob, KeyOf};
use crate::speech::provider::KEY_WAIT;
use std::{process::Stdio, sync::mpsc};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

pub const KEYRING_SILENT: &str = "Связка ключей не ответила";
/// The key is there, but the keyring stayed locked (its password was not
/// typed, or the dialog was closed).
pub const KEYRING_LOCKED: &str = "Связка ключей заперта: отоприте её, NovaOS спросит пароль";

/// `secret-tool` on the key of `of`: Soniox's under the attributes the Go
/// Vox used, the others under NovaOS's own (`application nova-voice
/// provider openai|xai`).
fn secret(action: &str, of: KeyOf) -> Command {
    let mut command = Command::new("secret-tool");
    nova_child::bind_to_parent(command.as_std_mut(), libc::SIGKILL);
    command.arg(action);
    let (label, attributes) = names(of);
    if action == "store" {
        command.arg(label);
    }
    // The service's stdin is not for secret-tool: callers that write the key
    // pipe it; stdout is the caller's choice.
    command.args(attributes).kill_on_drop(true).stdin(Stdio::null()).stderr(Stdio::null());
    command
}

/// The label and the attributes of `of`'s key.
fn names(of: KeyOf) -> (&'static str, [&'static str; 4]) {
    match of {
        KeyOf::Soniox => ("--label=NovaOS Vox · Soniox", ["application", "nova-vox", "provider", "soniox"]),
        KeyOf::OpenAi => ("--label=NovaOS · голос OpenAI", ["application", "nova-voice", "provider", "openai"]),
        KeyOf::Xai => ("--label=NovaOS · голос xAI", ["application", "nova-voice", "provider", "xai"]),
    }
}

/// The stored key of `of`; `None` when there is none. A locked keyring
/// asks for its password (NovaOS's window) while `secret-tool` waits; one
/// left locked is [`KEYRING_LOCKED`], not a missing key.
pub async fn stored(of: KeyOf) -> Result<Option<String>, &'static str> {
    let output = secret("lookup", of).output().await.map_err(|_| "Установите libsecret-tools")?;
    let key = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if output.status.success() && !key.is_empty() {
        return Ok(Some(key));
    }
    let (_, attributes) = names(of);
    let found = tokio::task::spawn_blocking(move || {
        let pairs: Vec<(&str, &str)> = attributes.chunks(2).map(|p| (p[0], p[1])).collect();
        nova_keyring::secrets::find(&pairs)
    })
    .await;
    absent(found.ok())
}

/// What a lookup that brought nothing means, by where the Secret Service
/// says the key stands (`None`: it could not be asked).
fn absent(found: Option<Result<Found, nova_keyring::secrets::Unreachable>>) -> Result<Option<String>, &'static str> {
    match found {
        Some(Ok(Found::Locked)) => Err(KEYRING_LOCKED),
        // Missing, or there and open but empty: nothing to use.
        Some(Ok(Found::Missing | Found::Unlocked)) => Ok(None),
        Some(Err(e)) => {
            tracing::warn!(%e, "vox: the keyring did not say where the key stands");
            Err(KEYRING_SILENT)
        }
        None => Err(KEYRING_SILENT),
    }
}

/// Checks, stores or deletes the key of `of`: `KeyReady` / `MissingKey` /
/// `Error`, then `KeyJobDone`.
pub fn key_job(job: KeyJob, of: KeyOf, tx: mpsc::Sender<Event>) {
    let whose = whose(of);
    let failed = tx.clone();
    let started = spawn(async move {
        let task = async {
            match job {
                KeyJob::Check => match stored(of).await {
                    Ok(Some(_)) => emit(&tx, Event::KeyReady("Ключ сохранён".into())),
                    Ok(None) => emit(&tx, Event::MissingKey(format!("Добавьте ключ {whose}"))),
                    // Locked or silent: the key is not known to be missing
                    // (the compositor checks again on the next press, and the
                    // keyring asks for its password then).
                    Err(why) => emit_error(&tx, why),
                },
                KeyJob::Store(key) => {
                    let key = key.0;
                    if !valid_key(&key) {
                        return Err(match of {
                            KeyOf::Soniox => "Некорректный ключ Soniox",
                            KeyOf::OpenAi => "Некорректный ключ OpenAI",
                            KeyOf::Xai => "Некорректный ключ xAI",
                        });
                    }
                    let mut child = secret("store", of).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().map_err(|_| "Установите libsecret-tools")?;
                    let mut input = child.stdin.take().unwrap();
                    input.write_all(key.trim().as_bytes()).await.map_err(|_| "Не удалось передать ключ")?;
                    drop(input);
                    if !child.wait().await.is_ok_and(|s| s.success()) {
                        return Err("Не удалось сохранить ключ: разблокируйте связку ключей");
                    }
                    emit(&tx, Event::KeyReady("Ключ сохранён".into()));
                }
                KeyJob::Delete => {
                    if !secret("clear", of).stdout(Stdio::null()).status().await.is_ok_and(|s| s.success()) {
                        return Err("Не удалось удалить ключ");
                    }
                    emit(&tx, Event::MissingKey("Ключ удалён".into()));
                }
            }
            Ok(())
        };
        // The keyring's own wait: a locked one asks for its password first.
        match timeout(KEY_WAIT, task).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => emit_error(&tx, e),
            Err(_) => emit_error(&tx, &format!("Связка ключей не ответила за {} секунд", KEY_WAIT.as_secs())),
        }
        emit(&tx, Event::KeyJobDone);
    });
    if let Err(e) = started {
        emit_error(&failed, e);
        emit(&failed, Event::KeyJobDone);
    }
}

/// Whose key it is, in a message.
pub fn whose(of: KeyOf) -> &'static str {
    match of {
        KeyOf::Soniox => "Soniox",
        KeyOf::OpenAi => "OpenAI",
        KeyOf::Xai => "xAI",
    }
}

/// A key worth storing: printable ASCII, not empty, at most 4 KB.
pub fn valid_key(key: &str) -> bool {
    !key.trim().is_empty() && key.len() <= 4096 && key.trim().bytes().all(|b| b.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_key_is_not_a_missing_one() {
        use nova_keyring::secrets::Unreachable;
        assert_eq!(absent(Some(Ok(Found::Locked))), Err(KEYRING_LOCKED));
        assert_eq!(absent(Some(Ok(Found::Missing))), Ok(None));
        assert_eq!(absent(Some(Err(Unreachable("no bus".into())))), Err(KEYRING_SILENT));
        assert_eq!(absent(None), Err(KEYRING_SILENT));
    }

    #[test]
    fn keys_are_validated_before_storage() {
        assert!(valid_key(" key-123 "));
        for key in ["", " ", "key\nother", "key\0", "ключ"] {
            assert!(!valid_key(key));
        }
        assert!(!valid_key(&"x".repeat(4097)));
    }
}
