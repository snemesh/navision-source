// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A4: the isolated D1 owner fixture as a long-running loopback process for simulator clients. Test executable only.
//!
//! `scripts/check-phone-d1 --serve` runs the ignored `serve_fixture` helper of the unit-test executable in its own
//! HOME/state. It listens on `127.0.0.1` only; every TCP connection is copied opaquely into the SAME reviewed
//! owner path the tests use (`Gateway::serve_any`: TLS 1.3 pin, exporter, signed proof, actual Hub actor, journal,
//! delivery ledger). The agent is World's trait fake answering «echo: <text>». All keys are publicly disclosed test
//! vectors: this is NOT production and NOT canonical. `serve_probe` is an independent client process over the
//! written fixture JSON (the evidence that the handoff is self-sufficient).
use super::*;
use super::client_port::{Keys, Rng, Tls};
use super::tests::Runtime;
use nova_phone::app::client::{self, Ended, Items, Timeline, Walk, media::{Media, Sink, Source, Uploaded}};
use nova_phone::app::media as m;
use std::{io::{BufRead, BufReader, Read, Write}, net::{Shutdown, TcpListener, TcpStream}, os::unix::net::UnixStream, path::{Path, PathBuf},
    sync::{atomic::{AtomicUsize, Ordering}, mpsc}, thread, time::Duration};
use tls::{adapter::{self, Channel}, certs, policy::Declaration};

/// Owner side of one connection: handshake, Intent and Proof frames must come at once from a local client. A
/// stalled client is cut after this; an idle Watch never reads through it (it waits in `poll` without a timer).
const OWNER_IO: Duration = Duration::from_secs(10);
/// Concurrent connections the fixture serves; more are closed at accept (a bounded fixture, not a product limit).
const CONNECTIONS: usize = 16;
/// The probe waits this long for its own echo through the fake agent; immediate in a fake, bounded against hangs.
const PROBE_WAIT: Duration = Duration::from_secs(20);
const FIXTURE: &str = "fixture.json";
/// Handoff revision. 1 = A5 (`01d671331`, text operations); 2 adds `revision`, `Targets`, each project's
/// `dispatcher` target, `Media` and the `control` listener. Keys of revision 1 keep their meaning.
const REVISION: u32 = 2;
const WARNING: &str = "NOT production / NOT canonical: disclosed public test keys, isolated simulator fixture only";

fn root() -> PathBuf { PathBuf::from(std::env::var_os("NOVA_D1_SERVE_ROOT").expect("NOVA_D1_SERVE_ROOT: the private fixture folder")) }
fn hex(bytes: &[u8]) -> String { keys::hex(bytes) }

/// Copy ciphertext both ways between the TCP client and the owner's Unix end; either end closing ends both.
pub(crate) fn pipe(tcp: TcpStream, unix: UnixStream) -> io::Result<()> {
    let (tcp2, unix2) = (tcp.try_clone()?, unix.try_clone()?);
    fn copy(mut from: impl Read, mut to: impl Write, end: impl FnOnce()) {
        let mut buffer = [0; 8192];
        while let Ok(n) = from.read(&mut buffer) { if n == 0 || to.write_all(&buffer[..n]).is_err() { break; } }
        end();
    }
    let (a, b) = (tcp.try_clone()?, unix.try_clone()?);
    thread::Builder::new().name("nova-d1-serve-up".into()).spawn(move || copy(tcp2, unix2, move || {
        let _ = b.shutdown(Shutdown::Write); }))?;
    thread::Builder::new().name("nova-d1-serve-down".into()).spawn(move || copy(unix, tcp, move || {
        let _ = a.shutdown(Shutdown::Both); }))?;
    Ok(())
}

/// The handoff document 541 reads: endpoint, pins, binding, grant, targets and the public device test key.
fn fixture(r: &Runtime, port: u16, control: u16) -> serde_json::Value {
    let certs = certs::Certificates::make(certs::Kind::Valid); let declaration = Declaration::valid(&certs.spki);
    let (owner, device, binding) = (keys::public(true), keys::public(false), r.gateway.binding.clone());
    let session = |n: usize| { let t = r.gateway.target(r.sessions[n], r.project_of(n));
        serde_json::json!({"session": t.session, "project": t.project, "incarnation": hex(&t.incarnation)}) };
    let dispatcher = |project: &str| { let t = r.gateway.target(r.dispatcher(project).expect("the project's dispatcher"), project);
        serde_json::json!({"session": t.session, "project": t.project, "incarnation": hex(&t.incarnation)}) };
    serde_json::json!({
        "kind": "nova-d1-simulator-fixture", "revision": REVISION, "production": false, "canonical": false, "warning": WARNING,
        "source": std::env::var("NOVA_D1_SERVE_SOURCE").unwrap_or_default(),
        "endpoint": {"host": "127.0.0.1", "port": port},
        "tls": {"version": "TLS1.3", "alpn": tls::PROFILE, "server_name": tls::NAME, "epoch": tls::EPOCH,
            "exporter_label": String::from_utf8_lossy(adapter::EXPORTER_LABEL), "exporter_length": 32,
            "fixture_clock_unix": 1_800_000_000u64, "ca_der": hex(&certs.ca), "transport_spki_der": hex(&certs.spki),
            "root_public_ed25519": certs::ROOT_PUBLIC,
            "declaration": {"text": String::from_utf8_lossy(&declaration.text), "signature": hex(&declaration.signature)}},
        "owner_key": {"algorithm": format!("{:?}", owner.role.algorithm()), "role": format!("{:?}", owner.role),
            "id": hex(&owner.id()), "public": hex(&owner.public)},
        "device_key": {"algorithm": format!("{:?}", device.role.algorithm()), "role": format!("{:?}", device.role),
            "id": hex(&device.id()), "public": hex(&device.public),
            "private_scalar": format!("{:064x}", 1), "note": "PUBLIC scalar-one P-256 test key; a software Signer only"},
        "application_declaration": {"root_public_ed25519": hex(&keys::authority_public()), "frame": hex(&keys::signed_declaration(1)),
            "digest": hex(&keys::declaration())},
        "binding": {"computer": hex(&binding.computer), "device": hex(&binding.device), "epoch": hex(&binding.epoch)},
        "grant": r.gateway.grant(),
        "framing": {"length_prefix": "u32 big-endian", "max_frame": MAX_FRAME},
        "operations": ["Overview", "Tasks", "Questions", "Entries", "Watch", "Say", "Media", "Targets"],
        "targets": {"domain": "Intent tag 17, ResultBody tag 17", "doc": "docs/phone/b2-d1-serve-r2.md",
            "note": "signed read of a granted project's addressable sessions (dispatcher flag, incarnation); the source of truth"},
        "control": {"host": "127.0.0.1", "port": control, "protocol": "one text line per TCP connection, one JSON line back",
            "commands": {"status": "{ok, live, grant}", "revoke": "the owner revokes this device NOW; terminal for this fixture run"},
            "warning": "fixture fault lever only: not a protocol, absent from any production owner"},
        "media": {"domain": "M1 (Intent tag 16, ResultBody tag 16)", "doc": "docs/phone/b2-media.md",
            "max_chunk": nova_phone::app::media::MAX_CHUNK, "max_blob": crate::phone::serve::media_store::FILE_MAX,
            "max_message": crate::phone::serve::media_store::STAGED_MAX, "lifetime_seconds": crate::phone::serve::media_store::LIFETIME},
        "projects": [{"id": r.project, "sessions": [session(0), session(2), session(3)], "question_session": r.sessions[2],
            "dispatcher": dispatcher(&r.project)},
            {"id": "signed-project-B", "sessions": [session(1)], "dispatcher": dispatcher("signed-project-B")}],
        "refused": {"project": "signed-project-X", "target": session(4)},
        "agent": "fake: every Say is answered «echo: <text>»",
    })
}

fn write_fixture(dir: &Path, value: &serde_json::Value) -> io::Result<()> {
    let temporary = dir.join(".fixture.json.tmp");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(serde_json::to_string_pretty(value).map_err(error)?.as_bytes())?; file.sync_all()?;
    std::fs::rename(temporary, dir.join(FIXTURE))
}

#[test]
#[ignore = "long-running A4 fixture process: scripts/check-phone-d1 --serve"]
fn serve_fixture() {
    let dir = root(); let r = Runtime::start_with(dir.join("owner"), true, None, true);
    let port = std::env::var("NOVA_D1_SERVE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(0);
    let listener = TcpListener::bind(("127.0.0.1", port)).expect("loopback listener");
    let port = listener.local_addr().unwrap().port();
    let lever = TcpListener::bind(("127.0.0.1", 0)).expect("loopback control listener"); let control = lever.local_addr().unwrap().port();
    super::control::listen(r.gateway.clone(), lever).expect("control thread");
    write_fixture(&dir, &fixture(&r, port, control)).expect("fixture.json");
    eprintln!("d1-serve: listening 127.0.0.1:{port}, control 127.0.0.1:{control}; {WARNING}");
    // The runner holds our stdin: when it goes away (exit, signal, crash), so does the fixture. No timer.
    thread::spawn(|| { let _ = io::stdin().read_to_end(&mut vec![]); eprintln!("d1-serve: runner gone, stopping"); std::process::exit(0) });
    let open = Arc::new(AtomicUsize::new(0)); let (_, server) = adapter::configs();
    for tcp in listener.incoming() {
        let Ok(tcp) = tcp else { continue };
        if open.fetch_add(1, Ordering::SeqCst) >= CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst); eprintln!("d1-serve: connection budget, closed"); continue;
        }
        let (owner, copier) = UnixStream::pair().unwrap();
        owner.set_read_timeout(Some(OWNER_IO)).unwrap(); owner.set_write_timeout(Some(OWNER_IO)).unwrap();
        let (gateway, server, open) = (r.gateway.clone(), server.clone(), open.clone());
        if pipe(tcp, copier).is_err() { open.fetch_sub(1, Ordering::SeqCst); continue; }
        thread::spawn(move || {
            let answer = gateway.serve_any(owner, server, Fault::None);
            let said = match &answer {
                Ok(Some(s)) => match &s.document.payload { Payload::Receipt { outcome, .. } => format!("receipt {outcome:?}"),
                    Payload::Result { .. } => "result".into(), Payload::Stream(_) => "watch ended".into(), _ => "other".into() },
                Ok(None) => "watch cancelled".into(), Err(e) => format!("refused: {e}") };
            eprintln!("d1-serve: connection {said}"); open.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

/// One fresh TCP connection to the served fixture, TLS from the JSON's pins only.
struct Remote { port: u16, config: Arc<rustls::ClientConfig> }
impl Remote {
    fn read(dir: &Path) -> (Self, serde_json::Value) {
        let json: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join(FIXTURE)).unwrap()).unwrap();
        assert_eq!((json["production"].as_bool(), json["canonical"].as_bool()), (Some(false), Some(false)));
        let t = &json["tls"]; let certs = certs::Certificates::make(certs::Kind::Valid);
        // The pins a client takes from the handoff are exactly the fixture's, and the declaration verifies under the root.
        assert_eq!(certs::unhex(t["ca_der"].as_str().unwrap()), certs.ca.as_ref());
        assert_eq!(certs::unhex(t["transport_spki_der"].as_str().unwrap()), certs.spki);
        let declaration = Declaration { text: t["declaration"]["text"].as_str().unwrap().as_bytes().to_vec(),
            signature: certs::unhex(t["declaration"]["signature"].as_str().unwrap()) };
        let config = Arc::new(adapter::client_config(&certs, &declaration, t["epoch"].as_str().unwrap()).unwrap());
        (Self { port: json["endpoint"]["port"].as_u64().unwrap() as u16, config }, json)
    }
    fn open(&self) -> io::Result<Tls> {
        let tcp = TcpStream::connect(("127.0.0.1", self.port))?; let (mine, copier) = UnixStream::pair()?;
        mine.set_read_timeout(Some(PROBE_WAIT))?; pipe(tcp, copier)?;
        Tls::open(Channel::client(mine, self.config.clone())?)
    }
}
struct Bytes<'a>(&'a [u8]);
impl Source for Bytes<'_> {
    fn read(&mut self, offset: u64, out: &mut [u8]) -> io::Result<usize> {
        let at = (offset as usize).min(self.0.len()); let n = out.len().min(self.0.len() - at); out[..n].copy_from_slice(&self.0[at..at + n]); Ok(n)
    }
}
struct Collect(Vec<u8>);
impl Sink for Collect { fn write(&mut self, b: &[u8]) -> io::Result<()> { self.0.extend_from_slice(b); Ok(()) } }
fn target_at(value: &serde_json::Value) -> Target {
    Target { session: value["session"].as_u64().unwrap(), project: value["project"].as_str().unwrap().into(),
        incarnation: certs::unhex(value["incarnation"].as_str().unwrap()).try_into().unwrap() }
}

#[test]
#[ignore = "A4 probe: a separate client process against a running serve_fixture"]
fn serve_probe() {
    let (remote, json) = Remote::read(&root());
    let field = |v: &serde_json::Value| certs::unhex(v.as_str().unwrap());
    let binding = Binding { computer: field(&json["binding"]["computer"]).try_into().unwrap(),
        device: field(&json["binding"]["device"]).try_into().unwrap(), epoch: field(&json["binding"]["epoch"]).try_into().unwrap() };
    // As after pairing: the root from the published offer, the working keys only from its signed declaration.
    let declared = &json["application_declaration"];
    let root: [u8; 32] = field(&declared["root_public_ed25519"]).try_into().unwrap();
    let (device, _) = client::Device::pinned(binding, json["grant"].as_u64().unwrap(), &root, &field(&declared["frame"]), None).unwrap();
    assert_eq!(hex(&device.owner().public), json["owner_key"]["public"].as_str().unwrap());
    let device2 = device.clone();
    let mut open = || remote.open().map(|t| Box::new(t) as Box<dyn client::Connection>);
    let page = Page { limit: 8, cursor: None };
    let Ok(Walk::Complete(Items::Projects(projects))) = client::walk(&device, &Keys, &mut Rng, &mut open, Intent::Overview { page: page.clone() })
        else { panic!("Overview") };
    let ids: Vec<_> = projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["signed-project", "signed-project-B"], "only granted projects");
    let project = json["projects"][0]["id"].as_str().unwrap().to_string();
    assert!(matches!(client::walk(&device, &Keys, &mut Rng, &mut open, Intent::Tasks { project: project.clone(), page: page.clone() }),
        Ok(Walk::Complete(Items::Tasks(t))) if t.len() == 3));
    assert!(matches!(client::walk(&device, &Keys, &mut Rng, &mut open, Intent::Questions { project: project.clone(), page: page.clone() }),
        Ok(Walk::Complete(Items::Questions(q))) if q.len() == 1));
    let refused = target_at(&json["refused"]["target"]);
    assert!(client::walk(&device, &Keys, &mut Rng, &mut open, Intent::Entries { target: refused, after: 0, page }).is_err(), "foreign refused");
    // Say, then watch the reply of the fake agent arrive on a signed Timeline.
    let target = target_at(&json["projects"][0]["sessions"][0]); let mut message = [0; 16]; message[..8].copy_from_slice(&std::process::id()
        .to_be_bytes().repeat(2)); let text = format!("probe {}", std::process::id());
    let (_rx, _watcher) = say_watch(&remote, &device, target, message, &text);
    // Revision 2: the signed Targets read names the dispatcher; the handoff's copy must agree with it, and the
    // dispatcher takes a message and answers on its own signed Timeline.
    let asked = Intent::Targets { project: project.clone() };
    let answer = client::call(&device, &Keys, &mut Rng, open().unwrap().as_mut(), &asked).unwrap();
    let Payload::Result { body: ResultBody::Targets { targets, .. }, .. } = answer.document.payload else { panic!("Targets") };
    let lead: Vec<_> = targets.iter().filter(|a| a.dispatcher).map(|a| a.target.clone()).collect();
    assert_eq!(lead, [target_at(&json["projects"][0]["dispatcher"])], "one dispatcher, as the handoff says");
    for n in 0..3 { assert!(targets.iter().any(|a| !a.dispatcher && a.target == target_at(&json["projects"][0]["sessions"][n]))); }
    assert_eq!(targets.len(), 4);
    assert!(client::call(&device, &Keys, &mut Rng, open().unwrap().as_mut(), &Intent::Targets { project: json["refused"]["project"]
        .as_str().unwrap().into() }).is_err(), "foreign project refused");
    let mut to_lead = message; to_lead[15] ^= 0xFF;
    let (lead_rx, lead_watch) = say_watch(&remote, &device, lead[0].clone(), to_lead, &format!("probe dispatcher {}", std::process::id()));
    // M1 across processes: resumable upload, the atomic message with it, verified download of the delivered copy.
    let target = target_at(&json["projects"][0]["sessions"][2]); let bytes: Vec<u8> = (0..300 * 1024).map(|i| (i % 251) as u8).collect();
    let manifest = m::Manifest { name: "probe.bin".into(), kind: m::MediaKind::File, size: bytes.len() as u64, sha256: digest(&bytes) };
    let mut source = Bytes(&bytes); let (mut rng, mut open) = (Rng, || remote.open().map(|t| Box::new(t) as Box<dyn client::Connection>));
    let mut media = Media { device: &device2, signer: &Keys, fresh: &mut rng, open: &mut open };
    let Ok(Uploaded::Complete { blob }) = media.upload(&target, &manifest, &mut source, m::MAX_CHUNK) else { panic!("upload") };
    let mut said = message; said[0] ^= 0xFF;
    assert_eq!(media.say(target.clone(), said, "probe file".into(), vec![blob]).unwrap(), Ok(Outcome::Accepted));
    let mut sink = Collect(vec![]);
    assert_eq!(media.download(&target, &m::FileRef { blob, manifest }, &mut sink, 64 * 1024).unwrap(), Ok(()));
    assert_eq!(sink.0, bytes);
    let mut done = "Overview/Tasks/Questions/refused/Say/dedup/Watch echo/Targets/dispatcher Say+Watch/media upload+SayWith+download".to_string();
    // The revoke lever is terminal for the run, so the probe pulls it only when the runner will not keep serving.
    if std::env::var("NOVA_D1_PROBE_REVOKE").as_deref() == Ok("yes") {
        assert!(lead_watch.try_recv().is_err(), "the dispatcher watch is still live");
        let control = |line: &str| -> serde_json::Value {
            let mut tcp = TcpStream::connect(("127.0.0.1", json["control"]["port"].as_u64().unwrap() as u16)).unwrap();
            tcp.set_read_timeout(Some(PROBE_WAIT)).unwrap(); writeln!(tcp, "{line}").unwrap();
            let mut answer = String::new(); BufReader::new(tcp).read_line(&mut answer).unwrap(); serde_json::from_str(&answer).unwrap()
        };
        assert_eq!(control("status")["live"], true);
        assert_eq!(control("revoke"), serde_json::json!({"ok": true, "live": false, "grant": json["grant"]}));
        let ended = lead_watch.recv_timeout(PROBE_WAIT).expect("the live Watch ends at the revoke");
        assert!(matches!(ended, Ok(Ended::Interrupted(_))), "transport end with no signed terminal: {ended:?}");
        let later = client::call(&device, &Keys, &mut Rng, open().unwrap().as_mut(), &Intent::Overview { page: Page { limit: 8, cursor: None } });
        assert!(matches!(later, Err(client::Error::Transport { .. })), "a revoked device gets no challenge: {later:?}");
        done += "/revoke during Watch (cut, then refused)";
    }
    drop(lead_rx); // Open watches end when the server closes them at process exit; the probe does not wait for that.
    eprintln!("d1-serve-probe: {done} ok");
}

/// Say on `target` (Accepted, and deduplicated on a retry), then a signed Watch until the fake agent's echo of it.
/// The watch stays open: its entries and its end come back on the two receivers.
fn say_watch(remote: &Remote, device: &client::Device, target: Target, message: [u8; 16], text: &str)
    -> (mpsc::Receiver<nova_phone::Entry>, mpsc::Receiver<client::Done<Ended>>) {
    let say = Intent::Say { target: target.clone(), message, text: text.into() };
    for retry in [false, true] {
        let receipt = client::call(device, &Keys, &mut Rng, &mut remote.open().unwrap(), &say).unwrap();
        assert!(matches!(receipt.document.payload, Payload::Receipt { outcome: Outcome::Accepted, .. }), "retry={retry}: {:?}",
            receipt.document.payload);
    }
    let (seen, rx) = mpsc::channel(); let (ended, end) = mpsc::channel(); let (mut conn, device) = (remote.open().unwrap(), device.clone());
    thread::spawn(move || { let _ = ended.send(Timeline::new(target).watch(&device, &Keys, &mut Rng, &mut conn, 512 * 1024,
        &mut |e| { let _ = seen.send(e.clone()); })); });
    let echo = format!("echo: {text}");
    loop {
        let entry = rx.recv_timeout(PROBE_WAIT).expect("the fake agent's echo on the signed Timeline");
        if format!("{:?}", entry.content).contains(&echo) { break; }
    }
    (rx, end)
}
