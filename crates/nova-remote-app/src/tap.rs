// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--audio-tap PATH [--seconds N]`: the server's sound written to a file
//! with no window and no device, for checks on any OS (T6).
//!
//! The API the tests below hold the code to:
//! - `pub struct Tap { pub attach: Attach, pub host: String, pub path: PathBuf, pub seconds: u64 }`
//!   (with `Debug`, `PartialEq`);
//! - `pub fn parse(args: &[String]) -> Result<Option<Tap>, String>` — the
//!   command line without the program's name: `Ok(None)` when there is no
//!   `--audio-tap` (the `--shot` and window paths are untouched), `Err` with
//!   a readable reason when the flag is there but the rest is not
//!   (`--attach`, `--host`, the file, a number after `--seconds`);
//!   `seconds` is 5 unless given;
//! - `pub fn summary(hear: &FileHear) -> Result<String, String>` — one JSON
//!   line `{"bytes":…,"chunks":…,"gaps":…}`, `Err` when no byte came;
//! - `pub fn run(tap: Tap) -> Result<String, String>` (network, checked
//!   live on the server, not here);
//! - T11: `pub fn screen() -> Screen` — the screen the tap names in Hello:
//!   id `"tap"`, not the Mac client's `live::SCREEN`, so the compositor does
//!   not lay the Mac's windows out for the tap's size.


use crate::audio::{FileHear, Hear};
use crate::net::{self, FromNet, Hearing};
use nova_remote_protocol::audio;
use nova_remote_protocol::hello::{Attach, Auth};
use nova_remote_protocol::{Answer, Hello, Screen};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// What `--audio-tap` asks for.
#[derive(Debug, PartialEq)]
pub struct Tap {
    pub attach: Attach,
    pub host: String,
    pub path: PathBuf,
    pub seconds: u64,
}

/// How long the sound is written when `--seconds` is not given.
const SECONDS: u64 = 5;

/// `--audio-tap PATH [--seconds N]` with `--attach JSON --host HOST`, in any
/// order; the other flags are the other modes' and are passed over.
pub fn parse(args: &[String]) -> Result<Option<Tap>, String> {
    let (mut attach, mut host, mut path, mut seconds, mut tap) = (None, None, None, Ok(SECONDS), false);
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--attach" => attach = Some(args.next().map(|j| serde_json::from_str::<Attach>(j).map_err(|e| e.to_string()))),
            "--host" => host = args.next().cloned(),
            "--audio-tap" => {
                tap = true;
                path = args.next().map(PathBuf::from);
            }
            "--seconds" => seconds = args.next().ok_or("no number".to_owned()).and_then(|n| n.parse::<u64>().map_err(|e| format!("{n:?}: {e}"))),
            _ => {}
        }
    }
    if !tap {
        return Ok(None);
    }
    let path = path.ok_or("--audio-tap: no file to write the sound to")?;
    let attach = match attach {
        None => return Err("--audio-tap needs --attach JSON (what `nova-remote attach` printed)".into()),
        Some(None) => return Err("--attach: no JSON after it".into()),
        Some(Some(Err(why))) => return Err(format!("--attach: not what `nova-remote attach` prints: {why}")),
        Some(Some(Ok(a))) => a,
    };
    let host = host.ok_or("--audio-tap needs --host HOST: the server to listen to")?;
    let seconds = seconds.map_err(|why| format!("--seconds: {why}"))?;
    Ok(Some(Tap { attach, host, path, seconds }))
}

/// What came, as one JSON line; no byte at all is an error (silence is
/// zeros, and zeros are bytes).
pub fn summary(hear: &FileHear) -> Result<String, String> {
    if hear.bytes() == 0 {
        return Err(format!("no sound came ({} chunks)", hear.chunks()));
    }
    Ok(serde_json::json!({ "bytes": hear.bytes(), "chunks": hear.chunks(), "gaps": hear.gaps() }).to_string())
}

/// The screen named in Hello: its own id, not the Mac client's
/// `live::SCREEN`, as windows are laid out by screen id and the layout
/// outlives the connection.
pub fn screen() -> Screen {
    Screen { id: "tap".into(), width: 1280, height: 800, scale: 1.0, refresh_mhz: 0, primary: true }
}

/// The file the connection writes to, still readable here for the summary.
struct Shared(Arc<Mutex<FileHear>>);

impl Hear for Shared {
    fn take(&mut self, seq: u64, pcm: &[u8]) {
        match self.0.lock() {
            Ok(mut hear) => hear.take(seq, pcm),
            Err(err) => tracing::warn!(%err, seq, "remote: sound chunk not written"),
        }
    }
}

/// Connect with no window, write the server's sound to the file for
/// `seconds` or until the connection ends, and return [`summary`].
pub fn run(tap: Tap) -> Result<String, String> {
    let hear = FileHear::create(&tap.path).map_err(|e| format!("{}: {e}", tap.path.display()))?;
    let hear = Arc::new(Mutex::new(hear));
    let shared = hear.clone();
    // The file takes the server's own format: 48 kHz, as there is no device.
    let hearing: Hearing = Box::new(move || Some((Box::new(Shared(shared)) as Box<dyn Hear + Send>, audio::PCM)));
    let client = net::peer();
    let hello = Hello::new(Auth::Token(tap.attach.token.clone()), client, vec![screen()]);
    // Nothing to wake: the loop below waits on the inbox itself.
    let net = net::connect(tap.host.clone(), tap.attach.port, tap.attach.fingerprint.clone(), hello, Some(hearing), || {});
    // A time past what the clock can name is no end: until the connection ends.
    let until = Instant::now().checked_add(Duration::from_secs(tap.seconds));
    let mut welcomed = false;
    loop {
        let next = match until {
            Some(until) => net.from.recv_timeout(until.saturating_duration_since(Instant::now())),
            None => net.from.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        let msg = match next {
            Ok(msg) => msg,
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                tracing::info!(host = %tap.host, "remote: the connection's thread ended");
                break;
            }
        };
        match msg {
            FromNet::Answered(Answer::Welcome(_)) => welcomed = true,
            FromNet::Answered(Answer::Refused(why)) => return Err(format!("refused: {why:?}")),
            FromNet::Dropped(why) if !welcomed => return Err(format!("no connection to {}: {why}", tap.host)),
            FromNet::Dropped(why) => {
                tracing::info!(%why, host = %tap.host, "remote: the connection ended before the time was up");
                break;
            }
            _ => {}
        }
    }
    // Wait for the goodbye: the server then stops its capture at once, and the
    // counters below are final (the connection no longer writes).
    net.close();
    let hear = hear.lock().map_err(|e| format!("the sound's counters: {e}"))?;
    summary(&hear)
}

#[cfg(test)]
mod tests {
    use super::{parse, summary, Tap};
    use crate::audio::{FileHear, Hear};
    use nova_remote_protocol::hello::Attach;
    use std::path::PathBuf;

    fn attach() -> Attach {
        Attach { port: 4433, fingerprint: "ab".repeat(32), token: "t0k3n".into(), versions: (1, 1), build: "test".into() }
    }

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    /// `--attach JSON --host HOST` followed by `rest`.
    fn with_direct(rest: &[&str]) -> Vec<String> {
        let json = serde_json::to_string(&attach()).unwrap();
        let mut v = vec!["--attach".to_owned(), json, "--host".to_owned(), "localhost".to_owned()];
        v.extend(argv(rest));
        v
    }

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nova-remote-app-{}-tap-{name}.raw", std::process::id()))
    }

    #[test]
    fn tap_absent_leaves_other_modes_alone() {
        assert_eq!(parse(&[]), Ok(None));
        assert_eq!(parse(&with_direct(&["--shot", "/tmp/x.png", "--size", "800x600"])), Ok(None));
    }

    #[test]
    fn tap_full_set_with_default_seconds() {
        let got = parse(&with_direct(&["--audio-tap", "/tmp/tap.raw"])).unwrap();
        assert_eq!(
            got,
            Some(Tap { attach: attach(), host: "localhost".into(), path: PathBuf::from("/tmp/tap.raw"), seconds: 5 })
        );
    }

    #[test]
    fn tap_seconds_given_and_order_free() {
        let json = serde_json::to_string(&attach()).unwrap();
        let args = argv(&["--seconds", "3", "--audio-tap", "/tmp/tap.raw", "--host", "srv", "--attach", &json]);
        let tap = parse(&args).unwrap().expect("--audio-tap was given");
        assert_eq!(tap.seconds, 3);
        assert_eq!(tap.host, "srv");
        assert_eq!(tap.path, PathBuf::from("/tmp/tap.raw"));
        assert_eq!(tap.attach, attach());
    }

    #[test]
    fn tap_without_attach_is_an_error_naming_it() {
        let err = parse(&argv(&["--host", "localhost", "--audio-tap", "/tmp/tap.raw"])).unwrap_err();
        assert!(err.contains("--attach"), "the reason names the missing flag: {err:?}");
    }

    #[test]
    fn tap_without_host_is_an_error_naming_it() {
        // Unlike --shot, no default host: the check must say where it goes.
        let json = serde_json::to_string(&attach()).unwrap();
        let err = parse(&argv(&["--attach", &json, "--audio-tap", "/tmp/tap.raw"])).unwrap_err();
        assert!(err.contains("--host"), "the reason names the missing flag: {err:?}");
    }

    #[test]
    fn tap_without_file_is_an_error() {
        let err = parse(&with_direct(&["--audio-tap"])).unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn tap_with_unreadable_attach_is_an_error() {
        let err = parse(&argv(&["--attach", "{not json", "--host", "localhost", "--audio-tap", "/tmp/tap.raw"])).unwrap_err();
        assert!(err.contains("--attach"), "the reason names the bad flag: {err:?}");
    }

    #[test]
    fn tap_seconds_not_a_number_is_an_error() {
        let err = parse(&with_direct(&["--audio-tap", "/tmp/tap.raw", "--seconds", "abc"])).unwrap_err();
        assert!(err.contains("--seconds"), "the reason names the bad flag: {err:?}");
        assert!(parse(&with_direct(&["--audio-tap", "/tmp/tap.raw", "--seconds"])).is_err());
    }

    #[test]
    fn tap_summary_of_nothing_is_an_error() {
        let path = file("nothing");
        let hear = FileHear::create(&path).unwrap();
        let got = summary(&hear);
        let _ = std::fs::remove_file(&path);
        let err = got.unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn tap_summary_is_one_json_line() {
        let path = file("two");
        let mut hear = FileHear::create(&path).unwrap();
        hear.take(0, &[1u8; 3840]);
        hear.take(1, &[2u8; 3840]);
        let got = summary(&hear);
        let _ = std::fs::remove_file(&path);
        let json = got.unwrap();
        assert_eq!(json, r#"{"bytes":7680,"chunks":2,"gaps":0}"#);
        assert!(!json.contains('\n'));
    }

    #[test]
    fn tap_summary_counts_gaps() {
        let path = file("gap");
        let mut hear = FileHear::create(&path).unwrap();
        for seq in [0, 1, 3] {
            hear.take(seq, &[0u8; 3840]);
        }
        let got = summary(&hear);
        let _ = std::fs::remove_file(&path);
        let v: serde_json::Value = serde_json::from_str(&got.unwrap()).unwrap();
        assert_eq!(v, serde_json::json!({"bytes": 11520, "chunks": 3, "gaps": 1}));
    }

    #[test]
    fn tap_summary_silence_is_not_an_error() {
        // Zeros are bytes: a quiet server is a pass (code 0), only no sound at all fails.
        let path = file("silence");
        let mut hear = FileHear::create(&path).unwrap();
        hear.take(7, &[0u8; 3840]);
        let got = summary(&hear);
        let _ = std::fs::remove_file(&path);
        assert_eq!(got.unwrap(), r#"{"bytes":3840,"chunks":1,"gaps":0}"#);
    }

    #[test]
    fn tap_names_a_screen_of_its_own() {
        // Windows are laid out by screen id, and the layout outlives the
        // connection: a tap under the Mac's id would move the Mac's windows.
        let screen = super::screen();
        assert_eq!(screen.id, "tap");
        assert_ne!(screen.id, crate::live::SCREEN, "not the Mac client's screen");
    }

    #[test]
    fn tap_screen_is_a_usable_one() {
        // Still a screen the compositor takes: some size, the primary one.
        let screen = super::screen();
        assert!(screen.width > 0 && screen.height > 0, "{screen:?}");
        assert!(screen.primary, "{screen:?}");
    }

    // T60: the client says it decodes JPEG tiles (`Peer.decodes`), so that
    // the server sends a video region of a window as `Tile::Jpeg`; the
    // window and the tap name themselves with the same `net::peer()`.
    #[test]
    fn the_client_declares_jpeg_in_decodes() {
        use nova_remote_protocol::hello::Codec;
        use nova_remote_protocol::scene::Lenient;
        let peer = crate::net::peer();
        assert!(peer.decodes.contains(&Lenient::Known(Codec::Jpeg)), "the Mac client decodes JPEG tiles (zune-jpeg): {:?}", peer.decodes);
    }

    // У3d: the Mac decodes `Tile::H264` (VideoToolbox) and names it first,
    // so that the server sends a video region as H.264; a build elsewhere
    // has no decoder for it and must not ask for it (the server would send
    // tiles it cannot draw).
    #[test]
    fn h264_decodes_starts_with_h264_on_the_mac_only() {
        use nova_remote_protocol::hello::Codec;
        use nova_remote_protocol::scene::Lenient;
        let decodes = crate::net::peer().decodes;
        if cfg!(target_os = "macos") {
            assert_eq!(decodes, [Lenient::Known(Codec::H264), Lenient::Known(Codec::Jpeg)], "the Mac: H.264, then JPEG");
        } else {
            assert!(!decodes.contains(&Lenient::Known(Codec::H264)), "no H.264 decoder off the Mac: {decodes:?}");
        }
    }
}
