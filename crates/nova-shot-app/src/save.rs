// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Writing the marked-up picture and copying it, on a thread: a 4K PNG
//! takes longer than a frame. The clipboard is the compositor's
//! (`copy_image`), so the copy stays after the editor is gone.

use nova_app::worker::{Order, Worker};
use nova_app::Waker;
use crate::claim::Claim;
use nova_shot::{export, Fonts};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// What to do with the picture.
pub struct Job {
    pub export: export::Export,
    pub fonts: Arc<Mutex<Option<Fonts>>>,
    pub family: String,
    /// Write it here (the screenshot itself); `None`: only copy it.
    pub write: Option<PathBuf>,
    /// `write` is the name a marked copy wants, not its own yet: the first
    /// write takes it, or another if a window took it first ([`Claim`]).
    pub claim: Option<Arc<Claim>>,
    /// Keep the file as it was in this folder before the first write over
    /// it ([`crate::original`]).
    pub originals: Option<PathBuf>,
    /// The file to copy when nothing changed: no need to draw it again.
    pub unchanged: Option<PathBuf>,
    pub copy: bool,
    /// Words to copy with the picture (the AI arrow's answer).
    pub text: Option<String>,
    /// Markdown to write next to the picture (`.md` of the same name).
    pub markdown: Option<String>,
    /// The window's `.md`: its first write takes the name, or a numbered
    /// one beside a file the window did not write ([`Claim::numbered`]).
    pub answer: Option<Arc<Claim>>,
    /// Close the window afterwards («Готово»).
    pub close: bool,
    /// Show the picture, once written, to the AI.
    pub analyze: bool,
    /// The document's change count it was taken at.
    pub changes: u64,
}

impl Job {
    /// A job with nothing to do yet but to be about `export`.
    pub fn new(export: export::Export, fonts: Arc<Mutex<Option<Fonts>>>, family: String, changes: u64) -> Self {
        Self { export, fonts, family, write: None, claim: None, originals: None, unchanged: None, copy: false, text: None, markdown: None, answer: None, close: false, analyze: false, changes }
    }
}

/// How a job went.
#[derive(Debug)]
pub struct Outcome {
    pub changes: u64,
    pub written: Option<Result<PathBuf, String>>,
    /// The file's original is kept: it can be put back.
    pub original: bool,
    pub copied: Option<Result<(), String>>,
    pub close: bool,
    pub analyze: bool,
    /// Copied with words.
    pub with_text: bool,
}

/// The jobs, one after another on a thread that lives while there are
/// some (`nova_app::worker`), made with the first.
#[derive(Default)]
pub struct Saver {
    worker: Option<Worker<Job, Outcome>>,
    /// Jobs started whose outcome was not taken yet.
    pending: usize,
}

impl Saver {
    pub fn busy(&self) -> bool {
        self.pending > 0
    }

    /// Run `job` after those before it.
    pub fn start(&mut self, job: Job, waker: &Waker) {
        self.worker.get_or_insert_with(|| Worker::new("nova-shot-save", Order::InTurn, waker.clone(), run)).push(job);
        self.pending += 1;
    }

    /// What finished since the last look.
    pub fn poll(&mut self) -> Vec<Outcome> {
        let done = self.worker.as_ref().map(Worker::answers).unwrap_or_default();
        self.pending = self.pending.saturating_sub(done.len());
        done
    }
}

fn run(job: Job) -> Outcome {
    let mut out = Outcome { changes: job.changes, written: None, original: false, copied: None, close: job.close, analyze: job.analyze, with_text: job.text.is_some() };
    let png = match job.unchanged.is_some() && job.write.is_none() {
        true => None,
        false => {
            let mut fonts = job.fonts.lock().unwrap_or_else(|e| e.into_inner());
            let fonts = fonts.get_or_insert_with(|| Fonts::new(&job.family));
            match export::png(&job.export, fonts) {
                Ok(png) => Some(png),
                Err(err) => {
                    out.written = job.write.as_ref().map(|_| Err(format!("PNG: {err}")));
                    out.copied = job.copy.then(|| Err(format!("PNG: {err}")));
                    return out;
                }
            }
        }
    };
    if let (Some(want), Some(png)) = (&job.write, &png) {
        let (path, made) = match job.claim.as_deref().map(|c| c.take(want)).transpose() {
            Ok(taken) => taken.unwrap_or_else(|| (want.clone(), false)),
            Err(err) => {
                out.written = Some(Err(format!("{}: {err}", want.display())));
                return out;
            }
        };
        let path = &path;
        // A file made just now holds nothing to keep, as a file not there.
        out.original = made && job.originals.is_some();
        if let Some(dir) = job.originals.as_ref().filter(|_| !made) {
            // Never the only copy: the screenshot as it was stays, to go back to.
            match crate::original::keep(dir, path) {
                Ok(()) => out.original = true,
                Err(err) => {
                    // Written over now, the screenshot as it was would be gone for good.
                    tracing::warn!(%err, path = %path.display(), "cannot keep the original screenshot");
                    out.written = Some(Err(format!("исходный снимок не удалось сберечь ({err}), файл не тронут")));
                    return out;
                }
            }
        }
        out.written = Some(nova_paths::file::write_atomic(path, png).map(|()| path.clone()).map_err(|e| format!("{}: {e}", path.display())));
        if let (Some(claim), Some(Err(_)), true) = (&job.claim, &out.written, made) {
            claim.release(path);
        }
        if let (Some(dir), Some(Ok(_))) = (&job.originals, &out.written) {
            crate::original::wrote(dir, path, png);
        }
    }
    let file = match (&out.written, &job.unchanged) {
        (Some(Ok(path)), _) | (None, Some(path)) => Some(path.clone()),
        _ => None,
    };
    if let (Some(md), Some(path)) = (&job.markdown, &file) {
        write_answer(md, &path.with_extension("md"), job.answer.unwrap_or_else(|| Arc::new(Claim::numbered())));
    }
    if job.copy {
        let text = job.text.as_deref();
        out.copied = Some(match (&file, &png) {
            (Some(path), _) => copy_file(path, text, true),
            (None, Some(png)) => copy_bytes(png, text),
            _ => Err("nothing to copy".into()),
        });
    }
    out
}

/// The answer into the window's own `.md` (`want`, or a free name beside
/// it the first time): never over a file it did not write.
fn write_answer(md: &str, want: &Path, claim: Arc<Claim>) {
    let written = claim.take(want).and_then(|(path, made)| {
        let written = nova_paths::file::write_atomic(&path, md.as_bytes());
        if written.is_err() && made {
            claim.release(&path);
        }
        written.map(|()| path)
    });
    match written {
        Ok(path) => tracing::info!(path = %path.display(), "the answer is written"),
        Err(err) => tracing::warn!(%err, path = %want.display(), "cannot write the description"),
    }
}

/// The compositor reads the file and holds it on the clipboard; a file
/// that `stays` is offered as a file too.
fn copy_file(path: &Path, text: Option<&str>, stays: bool) -> Result<(), String> {
    let mut client = nova_ipc::Client::connect_to(&nova_ipc::socket_path()).map_err(|e| format!("the compositor: {e}"))?;
    client.act(&copy_request(path, text, stays)?).map_err(|e| e.to_string())
}

/// The request for [`copy_file`].
fn copy_request(path: &Path, text: Option<&str>, stays: bool) -> Result<nova_ipc::Request, String> {
    let path = path.to_str().ok_or("the file's name is not UTF-8")?.to_owned();
    Ok(nova_ipc::Request::CopyImage { path, text: text.map(String::from), file: stays })
}

/// A picture that is not in a file: through a file of our own, gone once
/// the compositor has it.
fn copy_bytes(png: &[u8], text: Option<&str>) -> Result<(), String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = runtime.join(format!("nova-shot-copy-{}.png", std::process::id()));
    std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
    let copied = copy_file(&path, text, false);
    let _ = std::fs::remove_file(&path);
    copied
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_ipc::Request;

    /// The AI card's «Копировать»: the picture's own file with the prompt,
    /// offered as a file too; a picture written only for the copy is not.
    #[test]
    fn a_copy_carries_the_words_and_names_a_file_that_stays() {
        let req = copy_request(Path::new("/home/u/Снимки/a.png"), Some("Кнопка съехала."), true).unwrap();
        assert_eq!(req, Request::CopyImage { path: "/home/u/Снимки/a.png".into(), text: Some("Кнопка съехала.".into()), file: true });
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("\"text\":\"Кнопка съехала.\"") && json.contains("\"file\":true"), "{json}");
        let temp = copy_request(Path::new("/run/user/1000/nova-shot-copy-7.png"), None, false).unwrap();
        assert_eq!(serde_json::to_string(&temp).unwrap(), r#"{"op":"copy_image","path":"/run/user/1000/nova-shot-copy-7.png"}"#, "old compositors read it as before");
    }
}
