// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::phone::serve::media_store::MediaStore;
use std::{net::TcpListener, sync::mpsc, thread};

#[test]
fn only_plain_http_to_this_computer_is_a_site() {
    let at = |host: &str, port| Some(Site { host: host.into(), port });
    assert_eq!(site("http://localhost:5173/login"), at("localhost", 5173));
    assert_eq!(site("http://Demo-Fleet.LOCALHOST:58100"), at("demo-fleet.localhost", 58100));
    assert_eq!(site("http://127.0.0.1"), at("127.0.0.1", 80));
    assert_eq!(site("http://[::1]:8080/x"), at("[::1]", 8080));
    assert_eq!(site("http://[::1]"), at("[::1]", 80));
    for not in ["https://localhost:5173", "http://nova.dev", "http://localhost.evil.com", "http://user@localhost:1", "http://localhost:0",
        "http://.localhost", "http://a..localhost", "http://192.0.2.36:58100", "ftp://localhost"] {
        assert_eq!(site(not), None, "{not}");
    }
}

#[test]
fn a_span_naming_two_sites_in_one_entry_names_none() {
    let got: Vec<String> = spans("[фронт](http://localhost:1) и [фронт](http://localhost:2), а ещё http://localhost:3").into_iter().map(|(t, _)| t).collect();
    assert_eq!(got, ["http://localhost:3"]);
}

/// A site on a port of its own that answers each connection with the next of `answers` and tells what it was asked.
fn serve(answers: Vec<Vec<u8>>) -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || for answer in answers {
        let (mut s, _) = listener.accept().unwrap();
        let mut asked = Vec::new();
        let mut buf = [0; 4096];
        while !asked.windows(4).any(|w| w == b"\r\n\r\n") { let n = s.read(&mut buf).unwrap(); if n == 0 { break; } asked.extend_from_slice(&buf[..n]); }
        let _ = tx.send(String::from_utf8_lossy(&asked).into_owned());
        s.write_all(&answer).unwrap();
    });
    (port, rx)
}

fn request<'a>(method: &'a str, path: &'a str, headers: &'a [WebHeader]) -> Request<'a> { Request { method, path, headers, body: b"" } }

#[test]
fn the_site_is_asked_with_its_own_host_and_hop_by_hop_headers_stay_behind() {
    let (port, asked) = serve(vec![b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: 5\r\n\r\nhello".to_vec()]);
    let site = Site { host: "demo-fleet.localhost".into(), port };
    let sent = [WebHeader { name: "Accept".into(), value: "text/html".into() }, WebHeader { name: "Host".into(), value: "evil".into() }];
    let (status, headers, body) = follow(&site, request("GET", "/login?next=%2F", &sent)).unwrap();
    assert_eq!((status, body.as_slice()), (200, &b"hello"[..]));
    assert_eq!(headers, [WebHeader { name: "Content-Type".into(), value: "text/html".into() }], "hop-by-hop and length are the owner's");
    let asked = asked.recv().unwrap();
    assert!(asked.starts_with("GET /login?next=%2F HTTP/1.1\r\n") && asked.contains(&format!("Host: demo-fleet.localhost:{port}\r\n")), "{asked}");
    assert!(asked.contains("Accept: text/html") && !asked.contains("evil"), "{asked}");
}

#[test]
fn a_login_redirect_on_the_same_site_is_followed_with_its_cookie() {
    let (port, asked) = serve(vec![
        b"HTTP/1.1 302 Found\r\nLocation: /home\r\nSet-Cookie: sid=42; Path=/; HttpOnly\r\nContent-Length: 0\r\n\r\n".to_vec(),
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nhom\r\n1\r\ne\r\n0\r\n\r\n".to_vec(),
    ]);
    let site = Site { host: "localhost".into(), port };
    let r = Request { method: "POST", path: "/login", headers: &[WebHeader { name: "Content-Type".into(), value: "application/json".into() }], body: b"{}" };
    let (status, headers, body) = follow(&site, r).unwrap();
    assert_eq!((status, body.as_slice()), (200, &b"home"[..]), "chunked read whole");
    assert_eq!(headers, [WebHeader { name: "Set-Cookie".into(), value: "sid=42; Path=/; HttpOnly".into() }], "the cookie set on the way reaches the page");
    let (first, second) = (asked.recv().unwrap(), asked.recv().unwrap());
    assert!(first.starts_with("POST /login ") && first.contains("Content-Length: 2"), "{first}");
    assert!(second.starts_with("GET /home ") && second.contains("Cookie: sid=42") && !second.contains("application/json"), "{second}");
}

#[test]
fn a_redirect_elsewhere_is_the_answer_and_a_site_not_running_is_not_found() {
    let (port, _asked) = serve(vec![b"HTTP/1.1 302 Found\r\nLocation: https://accounts.example/x\r\nContent-Length: 0\r\n\r\n".to_vec()]);
    let (status, headers, _) = follow(&Site { host: "localhost".into(), port }, request("GET", "/", &[])).unwrap();
    assert_eq!((status, headers[0].value.as_str()), (302, "https://accounts.example/x"), "not followed: the page decides");
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert_eq!(follow(&Site { host: "localhost".into(), port: closed }, request("GET", "/", &[])), Err(MediaError::NotFound));
}

#[test]
fn fetch_asks_only_the_site_the_span_names_and_stores_a_large_answer() {
    let root = std::env::temp_dir().join(format!("nova-phone-site-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, journals) = (root.join("home"), root.join("journals"));
    std::fs::create_dir_all(home.join("p")).unwrap();
    std::fs::create_dir_all(&journals).unwrap();
    let store = MediaStore::open(root.join("media"), true).unwrap();
    let big = vec![b'x'; MAX_WEB_INLINE + 1];
    let mut answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", big.len()).into_bytes();
    answer.extend_from_slice(&big);
    let (port, _asked) = serve(vec![answer]);
    let event = serde_json::json!({"type": "text", "data": {"id": "m", "delta": format!("Открывай http://localhost:{port}")}});
    let line = serde_json::json!({"seq": 5, "at": 0, "item": {"type": "agent", "event": event}}).to_string();
    std::fs::write(journals.join("7.jsonl"), line).unwrap();
    let reach = Reach::new(&home.join("p").to_string_lossy(), &[], &home).unwrap();
    let span = format!("http://localhost:{port}");
    let got = fetch(Copy { store: &store, scope: [7; 32], blob: [3; 32] }, &journals, 7, Some(&reach), (5, &span), request("GET", "/app.js", &[])).unwrap();
    assert!(matches!(got, (200, _, WebBody::Stored(ref f)) if f.manifest.size == big.len() as u64), "a large answer is a capability");
    let other = format!("http://localhost:{}", port.wrapping_add(1));
    let to = |blob| Copy { store: &store, scope: [7; 32], blob };
    assert_eq!(fetch(to([4; 32]), &journals, 7, Some(&reach), (5, &other), request("GET", "/", &[])).err(), Some(MediaError::NotFound),
        "a port the agent did not name");
    assert_eq!(fetch(to([5; 32]), &journals, 7, None, (5, &span), request("GET", "/", &[])).err(), Some(MediaError::NotFound),
        "a session on another host has no sites here");
    let _ = std::fs::remove_dir_all(&root);
}

/// A chunked answer of many small chunks (a streamed page): its head is tiny and its body far below `FILE_MAX`.
#[test]
fn a_chunked_body_of_many_small_chunks_is_read_whole() {
    let mut answer = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: text/html\r\n\r\n".to_vec();
    for _ in 0..20_000 { answer.extend_from_slice(b"1\r\nx\r\n"); }
    answer.extend_from_slice(b"0\r\n\r\n");
    let got = read(std::io::BufReader::new(answer.as_slice()), false);
    assert!(matches!(&got, Ok((200, _, body)) if body.len() == 20_000), "{:?}", got.as_ref().map(|(s, _, b)| (*s, b.len())));
    // One chunk's own line is still bounded.
    let mut long = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1;".to_vec();
    long.extend(std::iter::repeat_n(b'x', 70_000));
    long.extend_from_slice(b"\r\nx\r\n0\r\n\r\n");
    assert!(read(std::io::BufReader::new(long.as_slice()), false).is_err());
}
