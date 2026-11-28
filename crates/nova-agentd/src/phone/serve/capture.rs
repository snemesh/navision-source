// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Capture v1 (docs/phone/b2-media-capture.md): the phone asks what can be taken a picture of on this computer and
//! for a picture of one of those things, taken now by the compositor itself — never by words put into a
//! conversation. The picture is a capability of the phone's scope, like a session's shot: `Preview` draws it small,
//! `Download` gives its bytes, `SayWith` puts it into the conversation. Nothing is said to anyone by a capture.
//!
//! What may be shown is the compositor's rule, not a new one here: while the session is locked it lists no windows
//! and its screenshot shows the locker alone, so the screen and its windows answer `Locked`. The agent's desk is the
//! agent's own desktop, whose pictures the agent already sends into its conversation, so it is offered also then.
//!
//! A picture is opaque, as a person sees it on the screen (`opaque`): a window is taken as NovaOS shows it, with its
//! frame and the screen's glass under it, and only on another desktop as its app draws it, laid on its theme's glass.
use super::{media_store::{MediaStore, FILE_MAX}, opaque::{self, Under}};
use nova_phone::app::{digest, media::{CaptureSource, FileRef, Manifest, MediaError, MediaKind, SourceKind, MAX_SOURCES, MAX_SOURCE_TEXT}, Id};

/// A picture's longer side at most, in pixels: a phone reads it zoomed in, and it travels over the phone's network.
pub(crate) const EDGE: u32 = 2560;

/// A window of the user's desktop as the phone is told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Window { pub id: u64, pub title: String, pub app: String, pub active: bool }

/// What capture needs of the desktop: one narrow port. `Compositor` is the adapter over the control socket.
pub(crate) trait Desktop: Send + Sync {
    /// The windows of the user's desktop now. `Locked` while the session is locked, `Unavailable` without a desktop.
    fn windows(&self) -> Result<Vec<Window>, MediaError>;
    /// Whether the agent's desk is open.
    fn desk(&self) -> bool;
    /// A PNG of one source as it is now, its longer side at most `EDGE`, and what lies under its transparency.
    fn picture(&self, kind: SourceKind, id: u64) -> Result<(Vec<u8>, Under), MediaError>;
    /// Light or dark now.
    fn mode(&self) -> nova_theme::Mode;
}

/// Words for the phone within the contract's rule: one line, no control characters, at most `MAX_SOURCE_TEXT` bytes.
fn words(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if out.len() + c.len_utf8() > MAX_SOURCE_TEXT { break; }
        out.push(c);
    }
    out.trim().to_string()
}

/// What can be taken a picture of now: the screen, the agent's desk when it is open, then the windows, the active
/// one first. A locked session offers the desk alone, and `Locked` when there is none.
pub(crate) fn sources(desktop: &dyn Desktop) -> Result<Vec<CaptureSource>, MediaError> {
    let one = |kind| CaptureSource { kind, id: 0, title: String::new(), app: String::new(), active: false };
    let desk = desktop.desk();
    let mut out = Vec::new();
    match desktop.windows() {
        Ok(mut windows) => {
            out.push(one(SourceKind::Screen));
            if desk { out.push(one(SourceKind::Desk)); }
            // Stable: the compositor's own order below the active window.
            windows.sort_by_key(|w| !w.active);
            let mut active = false;
            for w in windows.into_iter().filter(|w| w.id != 0) {
                if out.len() == MAX_SOURCES || out.iter().any(|s| s.kind == SourceKind::Window && s.id == w.id) { continue; }
                // At most one window is the active one, whatever the compositor says.
                let is = w.active && !active;
                active |= is;
                out.push(CaptureSource { kind: SourceKind::Window, id: w.id, title: words(&w.title), app: words(&w.app), active: is });
            }
        }
        Err(e) if !desk => return Err(e),
        Err(_) => out.push(one(SourceKind::Desk)),
    }
    Ok(out)
}

/// The file's name: what it shows and when it was taken (the user's wall clock), one valid component.
fn name(kind: SourceKind) -> String {
    name_at(kind, nova_time::local_now())
}

fn name_at(kind: SourceKind, t: jiff::civil::DateTime) -> String {
    let what = match kind { SourceKind::Screen => "screen", SourceKind::Window => "window", SourceKind::Desk => "desk" };
    format!("{what}-{}.png", t.strftime("%Y%m%d-%H%M%S"))
}

/// Takes the picture and keeps it as the capability `blob` of `scope`.
pub(crate) fn capture(store: &MediaStore, scope: Id, desktop: &dyn Desktop, kind: SourceKind, id: u64, blob: Id) -> Result<FileRef, MediaError> {
    let (png, under) = desktop.picture(kind, id)?;
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") { return Err(MediaError::Storage); }
    // On this connection's thread, as the picture was taken: decoding and encoding are not the Hub's.
    let png = opaque::opaque(png, under, desktop.mode()).map_err(|e| { tracing::warn!(%e, "phone: the picture is not made opaque"); MediaError::Storage })?;
    if png.len() as u64 > FILE_MAX { return Err(MediaError::TooLarge); }
    let manifest = Manifest { name: name(kind), kind: MediaKind::Image, size: png.len() as u64, sha256: digest(&png) };
    store.shot(scope, blob, &png, &manifest)?;
    Ok(FileRef { blob, manifest })
}

/// The user's compositor and the agent's desk nested in it, over their control sockets. One short connection a
/// request: the owner holds no connection to the desktop between requests.
pub(crate) struct Compositor;

impl Compositor {
    fn user() -> Result<nova_ipc::Client, MediaError> { nova_ipc::Client::connect().map_err(|_| MediaError::Unavailable) }
    fn agent() -> Option<nova_ipc::Client> {
        nova_ipc::Client::connect_to(&nova_ipc::agent_desk_socket(std::env::var_os("WAYLAND_DISPLAY").as_deref())).ok()
    }
    /// A refusal of the compositor's as the phone is told of it. A locked session refuses with words that say so
    /// (`nova-comp`'s `ipc::locked::REFUSED`); the socket gone is no desktop.
    fn refused(error: nova_ipc::Error, otherwise: MediaError) -> MediaError {
        match error {
            nova_ipc::Error::Refused(why) if why.contains("locked") => MediaError::Locked,
            nova_ipc::Error::Refused(_) => otherwise,
            nova_ipc::Error::Io(_) | nova_ipc::Error::Protocol(_) => MediaError::Unavailable,
        }
    }
    fn listed(client: &mut nova_ipc::Client) -> Result<Vec<nova_ipc::WindowInfo>, MediaError> {
        client.windows().map_err(|e| Self::refused(e, MediaError::Unavailable))
    }
    /// A window with `frame`: as NovaOS shows it, the screen's glass under it (only on the active desktop); without:
    /// what its app draws, also on another desktop. No window: the active monitor, with the pointer.
    fn shot(client: &mut nova_ipc::Client, window: Option<u64>, frame: bool) -> Result<Vec<u8>, nova_ipc::Error> {
        let request = nova_ipc::Request::Screenshot { window, frame, region: None, output: None, path: None, cursor: window.is_none(),
            max_size: Some(EDGE), save: false };
        client.screenshot(&request)?.png_bytes().and_then(Result::ok).ok_or_else(|| nova_ipc::Error::Protocol("no PNG in the reply".into()))
    }
    fn png(shot: Result<Vec<u8>, nova_ipc::Error>, missing: MediaError) -> Result<Vec<u8>, MediaError> {
        shot.map_err(|e| match e { nova_ipc::Error::Protocol(_) => MediaError::Storage, e => Self::refused(e, missing) })
    }
    /// A window as the screen shows it; refused that (on another desktop, a built-in window), as its app draws it.
    fn window(client: &mut nova_ipc::Client, id: u64) -> Result<(Vec<u8>, Under), MediaError> {
        match Self::shot(client, Some(id), true) {
            Ok(png) => Ok((png, Under::Desktop)),
            Err(nova_ipc::Error::Refused(_)) => Self::png(Self::shot(client, Some(id), false), MediaError::NotFound).map(|png| (png, Under::Window)),
            Err(e) => Self::png(Err(e), MediaError::NotFound).map(|png| (png, Under::Desktop)),
        }
    }
}

impl Desktop for Compositor {
    fn windows(&self) -> Result<Vec<Window>, MediaError> {
        let mut client = Self::user()?;
        let listed = Self::listed(&mut client)?;
        // The agent's desk is a window of the user's too: it is offered as the desk, not twice.
        let desk = client.agent_desk(nova_ipc::DeskAction::Status, None).ok().and_then(|d| d.window);
        Ok(listed.into_iter().filter(|w| Some(w.id) != desk)
            .map(|w| Window { id: w.id, title: w.title, app: w.app_id, active: w.focused }).collect())
    }
    fn desk(&self) -> bool { Self::agent().is_some_and(|mut c| c.version().is_ok()) }
    fn picture(&self, kind: SourceKind, id: u64) -> Result<(Vec<u8>, Under), MediaError> {
        let screen = |client: &mut nova_ipc::Client| Self::png(Self::shot(client, None, false), MediaError::Unavailable).map(|png| (png, Under::Desktop));
        match kind {
            SourceKind::Desk => screen(&mut Self::agent().ok_or(MediaError::Unavailable)?),
            SourceKind::Screen | SourceKind::Window => {
                let mut client = Self::user()?;
                // The list first: a locked session refuses it, and its screenshot would show the locker alone.
                let listed = Self::listed(&mut client)?;
                if kind == SourceKind::Screen { return screen(&mut client); }
                if !listed.iter().any(|w| w.id == id) { return Err(MediaError::NotFound); }
                Self::window(&mut client, id)
            }
        }
    }
    fn mode(&self) -> nova_theme::Mode { opaque::mode_now() }
}

/// A desktop for tests: what it lists and the picture it gives are set by the test.
#[cfg(test)]
pub(crate) struct Stage { pub windows: Result<Vec<Window>, MediaError>, pub desk: bool, pub png: Vec<u8> }
#[cfg(test)]
impl Stage {
    /// A window's own drawing, as the compositor gives it: dark text of the light theme on transparency.
    pub fn png() -> Vec<u8> {
        let rgba: Vec<u8> = (0..48 * 32).flat_map(|i| if i % 5 == 0 { [27, 29, 46, 255] } else { [0, 0, 0, 0] }).collect();
        nova_image::encode_png(48, 32, &rgba).expect("a PNG")
    }
    /// [`Self::png`] of a window as the phone gets it: laid on the light theme's glass.
    pub fn shown() -> Vec<u8> { opaque::opaque(Self::png(), Under::Window, nova_theme::Mode::Light).expect("opaque") }
    pub fn empty() -> Self { Self { windows: Ok(Vec::new()), desk: false, png: Self::png() } }
}
#[cfg(test)]
impl Desktop for Stage {
    fn windows(&self) -> Result<Vec<Window>, MediaError> { self.windows.clone() }
    fn desk(&self) -> bool { self.desk }
    fn picture(&self, kind: SourceKind, id: u64) -> Result<(Vec<u8>, Under), MediaError> {
        let png = match kind {
            SourceKind::Desk if self.desk => Ok(self.png.clone()),
            SourceKind::Desk => Err(MediaError::Unavailable),
            SourceKind::Screen => self.windows.clone().map(|_| self.png.clone()),
            SourceKind::Window => if self.windows.clone()?.iter().any(|w| w.id == id) { Ok(self.png.clone()) } else { Err(MediaError::NotFound) },
        }?;
        Ok((png, if kind == SourceKind::Window { Under::Window } else { Under::Desktop }))
    }
    fn mode(&self) -> nova_theme::Mode { nova_theme::Mode::Light }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pictures_name_is_what_and_when() {
        let t = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S%.f", "2026-01-02 03:04:05.9").unwrap();
        assert_eq!(name_at(SourceKind::Screen, t), "screen-20260102-030405.png");
        assert_eq!(name_at(SourceKind::Desk, t), "desk-20260102-030405.png");
    }

    fn window(id: u64, title: &str, active: bool) -> Window { Window { id, title: title.into(), app: "nova-term".into(), active } }
    fn store(name: &str) -> (std::path::PathBuf, MediaStore) {
        let d = std::env::temp_dir().join(format!("nova-phone-capture-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let store = MediaStore::open(d.join("media"), true).unwrap();
        (d, store)
    }

    #[test]
    fn the_screen_the_desk_and_the_windows_are_listed_active_first_within_the_contract() {
        let long = "я".repeat(200) + "\n\tконец";
        let stage = Stage { windows: Ok(vec![window(3, "Файлы", false), window(5, &long, true), window(3, "twice", false), window(0, "no id", false),
            window(8, "also active", true)]), desk: true, png: Stage::png() };
        let listed = sources(&stage).unwrap();
        assert!(listed.iter().all(|s| s.title.len() <= MAX_SOURCE_TEXT && !s.title.chars().any(char::is_control)), "the contract's rule for words");
        let kinds: Vec<_> = listed.iter().map(|s| (s.kind, s.id, s.active)).collect();
        assert_eq!(kinds, vec![(SourceKind::Screen, 0, false), (SourceKind::Desk, 0, false), (SourceKind::Window, 5, true),
            (SourceKind::Window, 8, false), (SourceKind::Window, 3, false)], "one active window, first; a number is listed once");
        assert!(listed[2].title.len() <= MAX_SOURCE_TEXT && listed[2].title.chars().all(|c| c == 'я'));
        let many = Stage { windows: Ok((1..=200).map(|n| window(n, "w", false)).collect()), desk: false, png: Stage::png() };
        assert_eq!(sources(&many).unwrap().len(), MAX_SOURCES);
    }

    #[test]
    fn a_window_reaches_the_phone_opaque_and_readable_on_black() {
        // The compositor gives a window as its app draws it: dark text on transparency, which the phone lays on black.
        let (d, store) = store("opaque");
        let stage = Stage { windows: Ok(vec![window(5, "Помощник", true)]), desk: false, png: Stage::png() };
        let file = capture(&store, [7; 32], &stage, SourceKind::Window, 5, [1; 32]).unwrap();
        let png = store.read([7; 32], file.blob, 0, 1 << 20).unwrap().1;
        let (_, _, rgba) = nova_image::decode(&png, 1 << 24).unwrap();
        assert!(rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255), "every pixel opaque");
        let (text, glass) = rgba.as_chunks::<4>().0.iter().partition::<Vec<&[u8; 4]>, _>(|p| p[0] < 100);
        assert!(!text.is_empty() && glass.iter().all(|p| p[0] > 200), "the dark text lies on the light glass, not on black");
        assert_eq!(file.manifest.size, png.len() as u64);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Against a running NovaOS (a sandbox: `scripts/nova-sandbox run NAME -- cargo test -p nova-agentd -- --ignored
    /// every_window_of_a_live`): each window's picture by the phone's path, opaque, saved to `$NOVA_SHOTS_OUT` if set.
    #[test]
    #[ignore = "needs a running NovaOS"]
    fn every_window_of_a_live_desktop_reaches_the_phone_opaque() {
        let (d, store) = store("live");
        let windows = Compositor.windows().expect("a desktop");
        assert!(!windows.is_empty(), "open a window first");
        for (n, w) in windows.iter().enumerate() {
            let file = capture(&store, [7; 32], &Compositor, SourceKind::Window, w.id, [n as u8; 32]).expect("captured");
            let png = store.read([7; 32], file.blob, 0, 1 << 26).unwrap().1;
            let (width, height, rgba) = nova_image::decode(&png, 1 << 26).unwrap();
            let clear = rgba.as_chunks::<4>().0.iter().filter(|p| p[3] != 255).count();
            println!("{} «{}» {width}×{height}: {clear} pixels not opaque", w.app, w.title);
            if let Some(out) = std::env::var_os("NOVA_SHOTS_OUT") { std::fs::write(std::path::Path::new(&out).join(format!("{}.png", w.id)), &png).unwrap(); }
            assert_eq!(clear, 0, "{} is opaque", w.app);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_locked_session_offers_the_desk_alone_and_no_desktop_offers_nothing() {
        let locked = |desk| Stage { windows: Err(MediaError::Locked), desk, png: Stage::png() };
        assert_eq!(sources(&locked(false)), Err(MediaError::Locked));
        assert_eq!(sources(&locked(true)).unwrap().iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SourceKind::Desk]);
        let none = Stage { windows: Err(MediaError::Unavailable), desk: false, png: Stage::png() };
        assert_eq!(sources(&none), Err(MediaError::Unavailable));
    }

    #[test]
    fn a_picture_is_a_capability_of_its_scope_alone_and_only_the_newest_are_kept() {
        let (d, store) = store("kept");
        let stage = Stage { windows: Ok(vec![window(5, "Терминал", true)]), desk: false, png: Stage::png() };
        let file = capture(&store, [7; 32], &stage, SourceKind::Window, 5, [1; 32]).unwrap();
        assert!(file.manifest.name.starts_with("window-") && file.manifest.kind == MediaKind::Image);
        assert_eq!(store.read([7; 32], file.blob, 0, 1 << 20).unwrap().1, Stage::shown());
        assert_eq!(store.read([8; 32], file.blob, 0, 16).map(|_| ()), Err(MediaError::NotFound), "another scope");
        assert_eq!(store.resolve([7; 32], &[file.blob]).unwrap().len(), 1, "it can be said with a message");
        assert_eq!(capture(&store, [7; 32], &stage, SourceKind::Window, 6, [2; 32]), Err(MediaError::NotFound));
        assert_eq!(capture(&store, [7; 32], &stage, SourceKind::Desk, 0, [2; 32]), Err(MediaError::Unavailable));
        let not_png = Stage { png: b"GIF89a".to_vec(), ..Stage::empty() };
        assert_eq!(capture(&store, [7; 32], &not_png, SourceKind::Screen, 0, [2; 32]), Err(MediaError::Storage));
        for n in 0..super::super::media_store::SHOTS_KEPT as u8 { capture(&store, [7; 32], &stage, SourceKind::Screen, 0, [100 + n; 32]).unwrap(); }
        assert_eq!(store.files([7; 32]).unwrap().len(), super::super::media_store::SHOTS_KEPT, "the oldest picture went");
        assert_eq!(store.read([7; 32], file.blob, 0, 16).map(|_| ()), Err(MediaError::NotFound), "with its capability");
        assert_eq!(std::fs::read_dir(d.join("media/shots")).unwrap().count(), super::super::media_store::SHOTS_KEPT);
        let _ = std::fs::remove_dir_all(&d);
    }
}
