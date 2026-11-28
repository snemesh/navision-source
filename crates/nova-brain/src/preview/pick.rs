// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Picking an element of the «Превью» page for the chat, as Claude Code's
//! preview does: «Выбрать элемент», a click on the page, and the element
//! comes to the draft — where it is (a CSS path), its HTML, and a picture
//! of it as an attachment — for the agent to be told «this one».
//!
//! The page is in the preview browser: Chrome with a profile of its own
//! ([`profile`], kept between starts) and DevTools on a free port, opened
//! by [`super::place`]. A pick talks to its DevTools ([`nova_devtools`]) on
//! a thread of its own: every page of it is put into inspect mode (the
//! highlight under the pointer is Chrome's own), the thread sleeps until
//! the click, and reads the element. Nothing ticks meanwhile; «Отменить»
//! cuts the connection, Esc on the page and a closed browser end it too.

use crate::{words::preview as w, BrainApp};
use nova_devtools::Session;
use serde_json::{json, Value};
use std::{
    net::{Shutdown, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver},
        Arc, Mutex,
    },
};

/// The most of an element's HTML given to the chat, in letters: a card or
/// a form whole, not a page's worth.
const MOST_HTML: usize = 3000;
/// Pages of the browser put into inspect mode at most: the one looked at
/// is among them; a browser of more tabs than this is no preview.
const MOST_PAGES: usize = 8;
/// Around the element in its picture, in CSS pixels.
const MARGIN: f64 = 6.0;

/// The preview browser's profile.
pub fn profile() -> PathBuf {
    nova_paths::xdg::cache_home().join("nova/preview-browser")
}

/// An element picked on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub url: String,
    pub selector: String,
    pub html: String,
    /// Its picture, written with the pasted ones; none when it shows nowhere.
    pub picture: Option<PathBuf>,
}

impl Picked {
    /// What the draft is given: the page, the path, the HTML.
    pub fn text(&self) -> String {
        format!("{}\n```html\n{}\n```\n", w::picked(&self.url, &self.selector), self.html)
    }
}

/// A pick going on, and how to end it.
struct Going {
    rx: Receiver<Result<Picked, String>>,
    /// The connection, once there is one: shutting it down wakes the thread.
    socket: Arc<Mutex<Option<TcpStream>>>,
    cancelled: Arc<AtomicBool>,
}

/// The pick of «Превью».
#[derive(Default)]
pub struct Pick {
    going: Option<Going>,
}

impl Pick {
    pub fn going(&self) -> bool {
        self.going.is_some()
    }

    fn cancel(&mut self) {
        if let Some(g) = self.going.take() {
            g.cancelled.store(true, Ordering::SeqCst);
            if let Some(s) = g.socket.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = s.shutdown(Shutdown::Both);
            }
        }
    }

    /// What the pick came to, once it did.
    fn take(&mut self) -> Option<Result<Picked, String>> {
        let got = self.going.as_ref()?.rx.try_recv().ok()?;
        self.going = None;
        Some(got)
    }
}

impl BrainApp {
    /// «Выбрать элемент»: wait for a click on the preview page; again: stop waiting.
    pub fn pick_element(&mut self) {
        if self.preview.pick.going() {
            self.preview.pick.cancel();
            self.forget_hint();
            return;
        }
        let (tx, rx) = channel();
        let (socket, cancelled) = (Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
        let (profile, pastes, wake) = (profile(), self.pastes_dir.clone(), self.wake.clone());
        let (s, c) = (socket.clone(), cancelled.clone());
        let spawned = std::thread::Builder::new().name("nova-brain-pick".into()).spawn(move || {
            let picked = pick(&profile, &pastes, &s, &c);
            if !c.load(Ordering::SeqCst) {
                own_window_forward();
            }
            let _ = tx.send(picked);
            wake();
        });
        match spawned {
            Ok(_) => {
                self.preview.pick.going = Some(Going { rx, socket, cancelled });
                self.status = Some(w::picking().into());
            }
            Err(err) => self.status = Some(w::pick_failed(&err)),
        }
    }

    /// Whether «Превью» waits for a click on the page.
    pub fn picking(&self) -> bool {
        self.preview.pick.going()
    }

    /// Take in a picked element: its words into the draft at the caret, its
    /// picture with the files. True when a pick ended.
    pub(crate) fn take_pick(&mut self) -> bool {
        let Some(got) = self.preview.pick.take() else { return false };
        self.forget_hint();
        match got {
            Ok(picked) => {
                let draft = &mut self.composer.draft;
                let before = if draft.text()[..draft.caret()].trim_end().is_empty() { "" } else { "\n" };
                draft.paste(&format!("{before}{}", picked.text()));
                if let Some(p) = picked.picture {
                    self.composer.attachments.add(p);
                }
            }
            Err(why) if why.is_empty() => {}
            Err(why) => self.status = Some(why),
        }
        true
    }
}

impl BrainApp {
    /// The status line no longer asks for the click.
    fn forget_hint(&mut self) {
        if self.status.as_deref() == Some(w::picking()) {
            self.status = None;
        }
    }
}

/// Pick an element in the browser of `profile`: wait for the click, read
/// it, write its picture into `pastes`. An empty error: the pick was let go.
fn pick(profile: &Path, pastes: &Path, socket: &Mutex<Option<TcpStream>>, cancelled: &AtomicBool) -> Result<Picked, String> {
    let (port, path) = nova_devtools::listening(profile).ok_or_else(|| w::no_page().to_string())?;
    let mut s = Session::open(port, &path).map_err(|_| w::no_page().to_string())?;
    *socket.lock().unwrap_or_else(|e| e.into_inner()) = s.socket().ok();
    if cancelled.load(Ordering::SeqCst) {
        return Err(String::new());
    }
    let ended = |e: String| if cancelled.load(Ordering::SeqCst) { String::new() } else { w::pick_failed(&e) };
    let pages = inspect(&mut s).map_err(ended)?;
    let chosen = loop {
        let event = s.event().map_err(ended)?;
        let on = event["sessionId"].as_str().and_then(|id| pages.iter().find(|(s, _)| s == id));
        match (event["method"].as_str(), on) {
            (Some("Overlay.inspectNodeRequested"), Some(page)) => break (page.clone(), event["params"]["backendNodeId"].clone()),
            (Some("Overlay.inspectModeCanceled"), Some(_)) => {
                stop_inspecting(&mut s, &pages);
                return Err(String::new());
            }
            _ => {}
        }
    };
    stop_inspecting(&mut s, &pages);
    let ((page, url), node) = chosen;
    let picked = describe(&mut s, &page, &node, pastes).map_err(|e| w::pick_failed(&e))?;
    Ok(Picked { url, ..picked })
}

/// Every page of the browser into inspect mode → their sessions and addresses.
fn inspect(s: &mut Session) -> Result<Vec<(String, String)>, String> {
    let targets = s.call(None, "Target.getTargets", json!({}))?;
    let page = |t: &&Value| t["type"] == "page" && !t["url"].as_str().unwrap_or("").starts_with("devtools://");
    let pages = targets["targetInfos"].as_array().into_iter().flatten().filter(page);
    let mut out = Vec::new();
    for t in pages.take(MOST_PAGES) {
        let attached = s.call(None, "Target.attachToTarget", json!({"targetId": t["targetId"], "flatten": true}))?;
        let Some(id) = attached["sessionId"].as_str().map(String::from) else { continue };
        let inspect = json!({"mode": "searchForNode", "highlightConfig": highlight()});
        for (method, params) in [("DOM.enable", json!({})), ("Overlay.enable", json!({})), ("Overlay.setInspectMode", inspect)] {
            s.call(Some(&id), method, params)?;
        }
        out.push((id, t["url"].as_str().unwrap_or("").to_string()));
    }
    if out.is_empty() {
        return Err(w::no_page().into());
    }
    Ok(out)
}

/// Chrome's highlight of the element under the pointer: DevTools' own colours.
fn highlight() -> Value {
    let rgba = |r: u8, g: u8, b: u8, a: f64| json!({"r": r, "g": g, "b": b, "a": a});
    json!({"showInfo": true, "contentColor": rgba(111, 168, 220, 0.66), "paddingColor": rgba(147, 196, 125, 0.55),
           "borderColor": rgba(255, 229, 153, 0.66), "marginColor": rgba(246, 178, 107, 0.66)})
}

fn stop_inspecting(s: &mut Session, pages: &[(String, String)]) {
    for (id, _) in pages {
        let _ = s.call(Some(id), "Overlay.setInspectMode", json!({"mode": "none", "highlightConfig": {}}));
    }
}

/// The element `node` of the page of `page`: its path, HTML and picture.
fn describe(s: &mut Session, page: &str, node: &Value, pastes: &Path) -> Result<Picked, String> {
    let html = s.call(Some(page), "DOM.getOuterHTML", json!({"backendNodeId": node}))?;
    let object = s.call(Some(page), "DOM.resolveNode", json!({"backendNodeId": node}))?;
    let run = json!({"objectId": object["object"]["objectId"], "functionDeclaration": SELECTOR, "returnByValue": true});
    let path = s.call(Some(page), "Runtime.callFunctionOn", run)?;
    let picture = picture(s, page, node).and_then(|png| crate::attach::write_paste(pastes, "image/png", &png, std::time::SystemTime::now()).ok());
    Ok(Picked {
        url: String::new(),
        selector: path["result"]["value"].as_str().unwrap_or("").to_string(),
        html: cut(html["outerHTML"].as_str().unwrap_or("")),
        picture,
    })
}

/// A picture of what of `node` shows on the page; none when nothing does.
fn picture(s: &mut Session, page: &str, node: &Value) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let model = s.call(Some(page), "DOM.getBoxModel", json!({"backendNodeId": node})).ok()?;
    let metrics = s.call(Some(page), "Page.getLayoutMetrics", json!({})).ok()?;
    let border: Vec<f64> = model["model"]["border"].as_array()?.iter().filter_map(Value::as_f64).collect();
    let clip = clip(&border, &metrics["cssLayoutViewport"])?;
    // A page not in front draws no frame, and its picture waits for one.
    let _ = s.call(Some(page), "Page.bringToFront", json!({}));
    let shot = s.call(Some(page), "Page.captureScreenshot", json!({"format": "png", "clip": clip})).ok()?;
    base64::engine::general_purpose::STANDARD.decode(shot["data"].as_str()?).ok()
}

/// The part of the page to take: the element's `border` quad (viewport
/// pixels) with a margin, within the shown part of the `viewport`, in the
/// page's pixels as `Page.captureScreenshot` takes them.
fn clip(border: &[f64], viewport: &Value) -> Option<Value> {
    if border.len() != 8 {
        return None;
    }
    let xs = [border[0], border[2], border[4], border[6]];
    let ys = [border[1], border[3], border[5], border[7]];
    let low = |v: [f64; 4]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let high = |v: [f64; 4]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (vw, vh) = (viewport["clientWidth"].as_f64()?, viewport["clientHeight"].as_f64()?);
    let (x0, y0) = ((low(xs) - MARGIN).max(0.0), (low(ys) - MARGIN).max(0.0));
    let (x1, y1) = ((high(xs) + MARGIN).min(vw), (high(ys) + MARGIN).min(vh));
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 {
        return None;
    }
    let (px, py) = (viewport["pageX"].as_f64().unwrap_or(0.0), viewport["pageY"].as_f64().unwrap_or(0.0));
    Some(json!({"x": x0 + px, "y": y0 + py, "width": x1 - x0, "height": y1 - y0, "scale": 1}))
}

/// The element's HTML, at most [`MOST_HTML`] letters.
fn cut(html: &str) -> String {
    match html.char_indices().nth(MOST_HTML) {
        Some((at, _)) => format!("{}…", &html[..at]),
        None => html.to_string(),
    }
}

/// The element's CSS path, run on it in the page: up to its nearest id, or
/// six steps; tag, two classes, and its place among its kind.
const SELECTOR: &str = r#"function () {
  const step = (e) => {
    if (e.id) return e.localName + '#' + CSS.escape(e.id);
    let s = e.localName + [...e.classList].slice(0, 2).map((c) => '.' + CSS.escape(c)).join('');
    const kin = e.parentElement ? [...e.parentElement.children].filter((c) => c.localName === e.localName) : [];
    if (kin.length > 1) s += ':nth-of-type(' + (kin.indexOf(e) + 1) + ')';
    return s;
  };
  const path = [];
  for (let e = this.nodeType === 1 ? this : this.parentElement; e && path.length < 6; e = e.parentElement) {
    path.unshift(step(e));
    if (e.id || e.localName === 'body') break;
  }
  return path.join(' > ');
}"#;

/// The Помощник window to the front again, for the message to be typed.
fn own_window_forward() {
    let Ok(mut ctl) = nova_ipc::Client::connect() else { return };
    let pid = std::process::id();
    if let Some(me) = ctl.windows().ok().and_then(|ws| ws.into_iter().find(|w| w.pid == Some(pid))) {
        let _ = ctl.act(&nova_ipc::Request::Focus { id: me.id });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use tungstenite::Message;

    #[test]
    fn the_picture_is_of_what_shows_of_the_element() {
        let view = json!({"pageX": 0, "pageY": 400, "clientWidth": 800, "clientHeight": 600});
        assert_eq!(clip(&[10.0, 20.0, 110.0, 20.0, 110.0, 60.0, 10.0, 60.0], &view), Some(json!({"x": 4.0, "y": 414.0, "width": 112.0, "height": 52.0, "scale": 1})));
        let wide = clip(&[-50.0, 500.0, 900.0, 500.0, 900.0, 700.0, -50.0, 700.0], &view).unwrap();
        assert_eq!((wide["x"].as_f64(), wide["width"].as_f64(), wide["height"].as_f64()), (Some(0.0), Some(800.0), Some(106.0)), "cut to what shows, with its margin");
        assert_eq!(clip(&[0.0, 700.0, 10.0, 700.0, 10.0, 710.0, 0.0, 710.0], &view), None, "below the fold");
        assert_eq!(clip(&[1.0, 2.0], &view), None);
    }

    #[test]
    fn a_long_element_is_cut() {
        assert_eq!(cut("<b>да</b>"), "<b>да</b>");
        let long = cut(&"я".repeat(MOST_HTML + 10));
        assert_eq!(long.chars().count(), MOST_HTML + 1);
        assert!(long.ends_with('…'));
    }

    /// A stand-in browser of one page: the click comes once it is in
    /// inspect mode; then it answers what is asked of the element.
    fn browser(profile: &Path, cancel: bool) -> std::thread::JoinHandle<Vec<String>> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::fs::write(profile.join(nova_devtools::PORT_FILE), format!("{port}\n/devtools/browser/x\n")).unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            let mut asked = Vec::new();
            while let Ok(Message::Text(c)) = ws.read() {
                let c: Value = serde_json::from_str(c.as_str()).unwrap();
                let method = c["method"].as_str().unwrap().to_string();
                use base64::Engine as _;
                let result = match method.as_str() {
                    "Target.getTargets" => json!({"targetInfos": [{"targetId": "T", "type": "page", "url": "http://localhost:5173/"}, {"targetId": "D", "type": "page", "url": "devtools://x"}]}),
                    "Target.attachToTarget" => json!({"sessionId": "S"}),
                    "DOM.getOuterHTML" => json!({"outerHTML": "<button class=\"go\">Go</button>"}),
                    "DOM.resolveNode" => json!({"object": {"objectId": "o"}}),
                    "Runtime.callFunctionOn" => json!({"result": {"type": "string", "value": "main > button.go"}}),
                    "DOM.getBoxModel" => json!({"model": {"border": [10, 20, 110, 20, 110, 60, 10, 60]}}),
                    "Page.getLayoutMetrics" => json!({"cssLayoutViewport": {"pageX": 0, "pageY": 0, "clientWidth": 800, "clientHeight": 600}}),
                    "Page.captureScreenshot" => json!({"data": base64::engine::general_purpose::STANDARD.encode(b"PNG of it")}),
                    _ => json!({}),
                };
                ws.send(Message::text(json!({"id": c["id"], "result": result}).to_string())).unwrap();
                if method == "Overlay.setInspectMode" && c["params"]["mode"] == "searchForNode" {
                    let event = if cancel { "Overlay.inspectModeCanceled" } else { "Overlay.inspectNodeRequested" };
                    ws.send(Message::text(json!({"method": event, "sessionId": "S", "params": {"backendNodeId": 7}}).to_string())).unwrap();
                }
                asked.push(format!("{method} {}", c["params"]["mode"].as_str().unwrap_or("")).trim().to_string());
            }
            asked
        })
    }

    #[test]
    fn a_clicked_element_comes_with_its_path_html_and_picture() {
        let dir = std::env::temp_dir().join(format!("nova-brain-pick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let none = pick(&dir, &dir, &Mutex::new(None), &AtomicBool::new(false)).unwrap_err();
        assert_eq!(none, w::no_page(), "no preview browser");
        let seen = browser(&dir, false);
        let picked = pick(&dir, &dir.join("pastes"), &Mutex::new(None), &AtomicBool::new(false)).unwrap();
        assert_eq!((picked.url.as_str(), picked.selector.as_str(), picked.html.as_str()), ("http://localhost:5173/", "main > button.go", "<button class=\"go\">Go</button>"));
        assert_eq!(std::fs::read(picked.picture.as_ref().unwrap()).unwrap(), b"PNG of it");
        assert!(picked.text().contains("`main > button.go`") && picked.text().contains("```html\n<button"));
        let asked = seen.join().unwrap();
        assert_eq!(asked.iter().filter(|a| a.starts_with("Target.attachToTarget")).count(), 1, "the DevTools page is left alone: {asked:?}");
        let modes: Vec<&String> = asked.iter().filter(|a| a.starts_with("Overlay.setInspectMode")).collect();
        assert_eq!(modes, ["Overlay.setInspectMode searchForNode", "Overlay.setInspectMode none"], "the page is let go after the click");
        let esc = browser(&dir, true);
        assert_eq!(pick(&dir, &dir, &Mutex::new(None), &AtomicBool::new(false)), Err(String::new()), "Esc on the page: let go, nothing said");
        esc.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_picked_element_goes_to_the_draft_at_the_caret() {
        let mut a = crate::tests::app();
        a.composer.draft = crate::Draft::new("Почини это:");
        let (tx, rx) = channel();
        a.preview.pick.going = Some(Going { rx, socket: Default::default(), cancelled: Default::default() });
        a.status = Some(w::picking().into());
        assert!(a.picking());
        tx.send(Ok(Picked { url: "http://localhost:5173/".into(), selector: "main > button.go".into(), html: "<button>Go</button>".into(), picture: Some("/tmp/p.png".into()) })).unwrap();
        assert!(a.take_pick() && !a.picking());
        assert_eq!(a.status, None, "the hint went with the pick");
        assert!(a.composer.draft.text().starts_with("Почини это:\n"), "{}", a.composer.draft.text());
        assert!(a.composer.draft.text().contains("<button>Go</button>"));
        assert_eq!(a.composer.attachments.list()[0].path, PathBuf::from("/tmp/p.png"));
        assert!(!a.take_pick(), "once");
    }

    /// Against a real Chrome: `NOVA_TEST_CHROME=/path/to/chrome cargo test
    /// -p nova-brain real_chrome -- --ignored`. A click DevTools sends
    /// stands for the user's.
    #[test]
    #[ignore = "needs a Chrome: NOVA_TEST_CHROME"]
    fn a_real_chrome_gives_the_clicked_element() {
        let chrome = std::env::var("NOVA_TEST_CHROME").expect("NOVA_TEST_CHROME");
        let dir = std::env::temp_dir().join(format!("nova-brain-pick-chrome-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let page = "data:text/html,<body style='margin:0'><main><p>a</p><button class='go big' style='margin:40px;width:120px;height:40px'>Go</button></main></body>";
        let mut browser = std::process::Command::new(chrome)
            .args(["--headless=new", "--no-sandbox", "--remote-debugging-port=0", "--window-size=800,600"])
            .arg(format!("--user-data-dir={}", dir.display()))
            .arg(page)
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let (port, path) = loop {
            if let Some(l) = nova_devtools::listening(&dir) {
                break l;
            }
            assert!(std::time::Instant::now() < until, "no DevTools");
            std::thread::sleep(std::time::Duration::from_millis(50));
        };
        let pastes = dir.join("pastes");
        let (d, p) = (dir.clone(), pastes.clone());
        let picking = std::thread::spawn(move || pick(&d, &p, &Mutex::new(None), &AtomicBool::new(false)));
        let mut s = Session::open(port, &path).unwrap();
        let targets = s.call(None, "Target.getTargets", json!({})).unwrap();
        let target = targets["targetInfos"].as_array().unwrap().iter().find(|t| t["type"] == "page").unwrap()["targetId"].clone();
        let id = s.call(None, "Target.attachToTarget", json!({"targetId": target, "flatten": true})).unwrap()["sessionId"].as_str().unwrap().to_string();
        std::thread::sleep(std::time::Duration::from_secs(1));
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            let e = json!({"type": kind, "x": 80, "y": 90, "button": "left", "clickCount": 1});
            s.call(Some(&id), "Input.dispatchMouseEvent", e).unwrap();
        }
        let picked = picking.join().unwrap().unwrap();
        browser.kill().unwrap();
        let _ = browser.wait();
        assert_eq!(picked.selector, "body > main > button.go.big");
        assert!(picked.html.starts_with("<button class=\"go big\""), "{}", picked.html);
        let png = std::fs::read(picked.picture.as_ref().unwrap()).unwrap();
        if let Some(keep) = std::env::var_os("NOVA_TEST_PICK_PICTURE") {
            std::fs::copy(picked.picture.as_ref().unwrap(), keep).unwrap();
        }
        assert_eq!(&png[1..4], b"PNG");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
