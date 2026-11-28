// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reading a picture off the window's thread: the file decoded by
//! `nova-image` (turned upright, SVG drawn), its pixels premultiplied for
//! the screen; a PDF opened by `nova-pdf`, its pages drawn when shown
//! ([`Art`]); the first time, the folder's pictures too ([`Album`]).

use crate::album::Album;
use nova_app::worker::{Order, Worker};
use nova_app::Waker;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::Arc;

/// A PDF page's pixels per point at 100 %: 144 dpi, the page at its
/// printed size on a screen of scale 2.
pub const PDF_PX: f32 = 2.0;

/// Bigger files are not read: no picture a person looks at is this big.
const MAX_FILE: u64 = 1 << 30;
/// Nor pictures of more pixels (16384², 1 GB of RGBA): a small file can
/// claim a huge picture.
const MAX_PIXELS: u64 = 16384 * 16384;

/// Where a picture's pixels come from: any part at any size, premultiplied.
pub trait Art: Send + Sync {
    /// `region` (the picture's px) as `w`×`h` px; none if it cannot be drawn.
    fn part(&self, region: nova_image::Region, w: u32, h: u32) -> Option<Vec<u8>>;
}

/// A decoded picture: parts resampled by Lanczos.
pub struct Raster {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA rows.
    pub rgba: Vec<u8>,
}

impl Art for Raster {
    fn part(&self, region: nova_image::Region, w: u32, h: u32) -> Option<Vec<u8>> {
        Some(nova_image::resample(&self.rgba, self.width, self.height, region, w, h))
    }
}

/// A PDF page: parts drawn afresh, so a zoomed page stays sharp.
pub struct Page {
    pub doc: Arc<dyn nova_pdf::Document>,
    pub page: usize,
}

impl Art for Page {
    fn part(&self, r: nova_image::Region, w: u32, h: u32) -> Option<Vec<u8>> {
        let area = nova_pdf::Area { x: r.x as f32 / PDF_PX, y: r.y as f32 / PDF_PX, w: r.w as f32 / PDF_PX, h: r.h as f32 / PDF_PX };
        self.doc.draw(self.page, area, w, h)
    }
}

/// A picture as the screen takes it.
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub art: Arc<dyn Art>,
    /// The file's size, bytes.
    pub bytes: u64,
    /// A PDF's page shown and how many there are.
    pub pages: Option<(usize, usize)>,
}

/// Page `i` of `doc` (a file of `bytes`); none past its pages.
pub fn page(doc: &Arc<dyn nova_pdf::Document>, i: usize, bytes: u64) -> Option<Picture> {
    let (pw, ph) = doc.size(i)?;
    let px = |pt: f32| ((pt * PDF_PX).round() as u32).max(1);
    Some(Picture { width: px(pw), height: px(ph), art: Arc::new(Page { doc: doc.clone(), page: i }), bytes, pages: Some((i, doc.pages())) })
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture {}×{}", self.width, self.height)
    }
}

pub struct Job {
    pub path: PathBuf,
    /// Read the folder's pictures as well.
    pub album: bool,
}

pub struct Loaded {
    pub path: PathBuf,
    pub picture: Result<(Picture, Option<Arc<dyn nova_pdf::Document>>), String>,
    pub album: Option<Album>,
}

/// The picture at `path` (a PDF's first page, with the PDF), or why
/// not, in words for the user.
pub fn read(path: &std::path::Path) -> Result<(Picture, Option<Arc<dyn nova_pdf::Document>>), String> {
    // Opening a FIFO for reading must not wait for a writer. Check the
    // descriptor we will actually read, so a path replaced meanwhile is safe too.
    let mut file = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path).map_err(|e| io_words(&e))?;
    let meta = file.metadata().map_err(|e| io_words(&e))?;
    if !meta.is_file() {
        return Err("Это не обычный файл".into());
    }
    let bytes = meta.len();
    if bytes > MAX_FILE {
        return Err(format!("{}: слишком большой файл", nova_words::size(bytes)));
    }
    let mut data = Vec::with_capacity(bytes as usize);
    file.read_to_end(&mut data).map_err(|e| io_words(&e))?;
    if nova_pdf::is_pdf(&data) {
        let doc = nova_pdf::open(Arc::new(data), "").map_err(|e| {
            tracing::debug!(%e, "view: cannot open the PDF");
            "PDF повреждён или защищён паролем".to_string()
        })?;
        let first = page(&doc, 0, bytes).ok_or("в PDF нет страниц")?;
        return Ok((first, Some(doc)));
    }
    let (width, height, mut rgba) = nova_image::decode(&data, MAX_PIXELS)?;
    nova_image::premultiply(&mut rgba);
    Ok((Picture { width, height, art: Arc::new(Raster { width, height, rgba }), bytes, pages: None }, None))
}

/// Why a file could not be read, in words for the user (#965): the
/// system says it in English.
fn io_words(e: &std::io::Error) -> String {
    use std::io::ErrorKind::*;
    tracing::debug!(%e, "view: cannot read the file");
    match e.kind() {
        NotFound => "файла нет — его переместили или удалили".into(),
        PermissionDenied => "нет прав на чтение".into(),
        IsADirectory => "это папка".into(),
        _ => "файл не читается".into(),
    }
}

/// Only the latest picture asked for is read: ← held down skips the rest.
pub fn worker(waker: Waker) -> Worker<Job, Loaded> {
    Worker::new("nova-view-load", Order::Latest, waker, |job: Job| {
        let picture = read(&job.path).map_err(|err| {
            tracing::warn!(%err, path = %job.path.display(), "view: cannot read the picture");
            err
        });
        // A PDF's arrows go through its pages, not the folder.
        let pdf = picture.as_ref().is_ok_and(|(_, doc)| doc.is_some());
        let album = job.album.then(|| if pdf { Album::single(&job.path) } else { Album::read(&job.path) });
        Loaded { path: job.path, picture, album }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #965: what keeps a picture from opening is said in Russian.
    #[test]
    fn why_a_picture_does_not_open_is_said_in_russian() {
        let dir = std::env::temp_dir().join(format!("nova-view-words-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cut = dir.join("cut.png");
        let mut png = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png, 8, 8);
            enc.set_color(png::ColorType::Rgb);
            enc.write_header().unwrap().write_image_data(&[90; 8 * 8 * 3]).unwrap();
        }
        std::fs::write(&cut, &png[..png.len() - 16]).unwrap();
        let said = |p: &std::path::Path| read(p).err().expect("refused");
        assert_eq!(said(&cut), "файл PNG повреждён или обрезан");
        assert_eq!(said(&dir.join("none.png")), "файла нет — его переместили или удалили");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_named_pipe_is_refused_without_waiting_for_a_writer() {
        use std::ffi::CString;
        use std::fs;
        use std::os::unix::ffi::OsStrExt;
        use std::process::Command;

        const PIPE: &str = "NOVA_VIEW_TEST_PIPE";
        if let Some(path) = std::env::var_os(PIPE) {
            assert_eq!(read(std::path::Path::new(&path)).err(), Some("Это не обычный файл".into()));
            return;
        }
        let dir = std::env::temp_dir().join(format!("nova-view-pipe-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("queue.png");
        let name = CString::new(path.as_os_str().as_bytes()).unwrap();
        // Safety: name is a valid, terminated path in the test's directory.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);

        // Bound the test even on the old loader, which blocks inside open.
        let status = Command::new("timeout")
            .arg("5s")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", "load::tests::a_named_pipe_is_refused_without_waiting_for_a_writer"])
            .env(PIPE, &path)
            .status()
            .unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(status.success(), "opening a picture must not wait for a FIFO writer: {status}");
    }

    #[test]
    fn a_picture_comes_premultiplied_and_a_non_picture_says_so() {
        let dir = std::env::temp_dir().join(format!("nova-view-load-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("half.svg");
        std::fs::write(&svg, br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2"><rect width="4" height="2" fill="white" fill-opacity="0.5"/></svg>"#).unwrap();
        let (p, doc) = read(&svg).unwrap();
        assert_eq!((p.width, p.height, doc.is_none()), (2048, 1024, true));
        let all = nova_image::Region { x: 0.0, y: 0.0, w: 2048.0, h: 1024.0 };
        let px = &p.art.part(all, 4, 2).unwrap()[..4];
        assert!((px[3] as i32 - 128).abs() <= 1 && (px[0] as i32 - px[3] as i32).abs() <= 1, "premultiplied white at half: {px:?}");
        let txt = dir.join("a.txt");
        std::fs::write(&txt, b"hello").unwrap();
        assert_eq!(read(&txt).err(), Some("не картинка".into()));
        assert!(read(&dir.join("none.png")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
