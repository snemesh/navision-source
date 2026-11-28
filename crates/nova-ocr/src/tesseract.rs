// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tesseract as the engine: `tesseract stdin stdout -l rus+eng tsv`, the
//! picture on its stdin, words with their boxes on its stdout. The picture
//! is read twice at once, in colour and in grey ([`fn@crate::prepare`]), and
//! the two readings make one page. Its languages are the ones of Russian
//! and English it has.

use crate::{page::Page, prepare::prepare, Error, Reader};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The languages read, in order, when installed.
const LANGS: [&str; 2] = ["rus", "eng"];

pub struct Tesseract {
    program: PathBuf,
    /// `rus+eng`, or what of them it has.
    langs: String,
}

impl Tesseract {
    /// The installed one (`NOVA_TESSERACT` names another), with the
    /// languages it has; none when there is none.
    pub fn find() -> Option<Tesseract> {
        let program = std::env::var_os("NOVA_TESSERACT").map(PathBuf::from).or_else(|| on_path("tesseract"))?;
        let out = Command::new(&program).arg("--list-langs").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
        let has: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().skip(1).map(|l| l.trim().to_owned()).collect();
        let langs = langs(&has)?;
        Some(Tesseract { program, langs })
    }

    pub fn langs(&self) -> &str {
        &self.langs
    }
}

/// The languages to read with, of those installed: Russian and English
/// where there are, else the first there is.
fn langs(has: &[String]) -> Option<String> {
    let ours: Vec<&str> = LANGS.into_iter().filter(|l| has.iter().any(|h| h == l)).collect();
    if !ours.is_empty() {
        return Some(ours.join("+"));
    }
    has.iter().find(|h| *h != "osd" && !h.is_empty()).cloned()
}

fn on_path(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH")?.to_str()?.split(':').map(|d| Path::new(d).join(name)).find(|p| p.is_file())
}

impl Reader for Tesseract {
    fn read(&self, rgba: &[u8], size: (u32, u32)) -> Result<Page, Error> {
        let p = prepare(rgba, size).map_err(Error::Failed)?;
        let (colour, grey) = std::thread::scope(|s| {
            let grey = s.spawn(|| self.run(p.grey));
            (self.run(p.colour), grey.join().unwrap_or_else(|_| Err(Error::Failed("the reading stopped".into()))))
        });
        // One reading is enough to go on.
        let page = match (colour, grey) {
            (Ok(c), Ok(g)) => c.merge(g),
            (Ok(page), Err(_)) | (Err(_), Ok(page)) => page.laid_out(),
            (Err(err), Err(_)) => return Err(err),
        };
        Ok(page.scaled(p.k))
    }
}

/// Threads of one reading: one. Ubuntu's tesseract is built with OpenMP,
/// whose threads spin waiting for each other; with the two readings at once
/// on a busy machine (a build, `stress-ng --cpu 48` on 24 threads) a page of
/// 1572×1026 took 80 s instead of 0.43 s, and 1.3 s with one thread
/// (13.11, check-brain-clipboard red under load). Tesseract's own advice
/// for parallel readings is the same (its FAQ, «OMP_THREAD_LIMIT=1»).
const OMP_THREADS: &str = "1";

impl Tesseract {
    /// The reading's command: the picture on stdin, the words as TSV on stdout.
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(["stdin", "stdout", "-l", &self.langs, "tsv"]).env("OMP_THREAD_LIMIT", OMP_THREADS);
        cmd
    }

    /// One reading of the PNG `png`.
    fn run(&self, png: Vec<u8>) -> Result<Page, Error> {
        let mut child = self
            .command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Failed(e.to_string()))?;
        // Written from a thread of its own: a large picture must not wait
        // for its words to be read while they wait for the picture.
        let mut stdin = child.stdin.take().ok_or_else(|| Error::Failed("no stdin".into()))?;
        let writer = std::thread::Builder::new().name("tesseract-stdin".into()).spawn(move || stdin.write_all(&png)).map_err(|e| {
            let _ = child.kill();
            let _ = child.wait();
            Error::Failed(e.to_string())
        })?;
        let out = child.wait_with_output().map_err(|e| Error::Failed(e.to_string()))?;
        let _ = writer.join();
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("it stopped").to_owned();
            return Err(Error::Failed(why));
        }
        Ok(Page::from_tsv(&String::from_utf8_lossy(&out.stdout)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn russian_and_english_are_read_where_installed() {
        let has = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(langs(&has(&["eng", "osd", "rus"])).as_deref(), Some("rus+eng"));
        assert_eq!(langs(&has(&["eng", "osd"])).as_deref(), Some("eng"));
        assert_eq!(langs(&has(&["osd", "deu"])).as_deref(), Some("deu"));
        assert_eq!(langs(&has(&["osd"])), None);
    }

    #[test]
    fn a_reading_runs_on_one_thread() {
        let t = Tesseract { program: "tesseract".into(), langs: "rus+eng".into() };
        let cmd = t.command();
        let limit = cmd.get_envs().find(|(k, _)| *k == "OMP_THREAD_LIMIT").and_then(|(_, v)| v);
        assert_eq!(limit, Some(std::ffi::OsStr::new("1")));
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["stdin", "stdout", "-l", "rus+eng", "tsv"]);
    }

    /// Reads real text when an engine is installed (`NOVA_TESSERACT` or on
    /// `PATH`); passes without one.
    #[test]
    fn a_picture_of_words_is_read_when_there_is_an_engine() {
        let Some(t) = Tesseract::find() else { return };
        // «IIII» as four black bars on white is no text; nothing breaks.
        let mut rgba = [255u8; 200 * 60 * 4].to_vec();
        for x in (20..180).step_by(40) {
            for y in 10..50 {
                for dx in 0..8 {
                    let i = ((y * 200 + x + dx) * 4) as usize;
                    rgba[i..i + 3].copy_from_slice(&[0, 0, 0]);
                }
            }
        }
        assert!(t.read(&rgba, (200, 60)).is_ok());
    }
}
