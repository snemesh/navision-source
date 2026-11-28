// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A case's local page (`setup.page`), served on 127.0.0.1 while its
//! sample runs: `GET` of any address gives the page, `POST /said/WORD`
//! (what a button of the page sends when pressed) is kept, so a check
//! knows what was pressed in the browser without looking at the screen.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, PoisonError,
    },
    time::Duration,
};

/// How long the server waits for one request's head.
///
/// - Why: a browser sends its request at once; a connection that opens
///   and says nothing (a preconnect) would hold the one thread otherwise.
/// - What it cuts: that connection only.
/// - Who sees it: nobody; the browser opens another.
const READ_LIMIT: Duration = Duration::from_secs(5);

/// The page, served until dropped.
pub struct Page {
    pub address: String,
    said: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    port: u16,
}

impl Page {
    pub fn serve(html: &str) -> Result<Page, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("the case's page: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let (said, stop) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (kept, stopped, html) = (said.clone(), stop.clone(), html.to_string());
        nova_panic::spawn("nova-eval-page", move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                if let Ok(s) = stream {
                    answer(s, &html, &kept);
                }
            }
        })
        .map_err(|e| format!("the case's page: {e}"))?;
        Ok(Page { address: format!("http://127.0.0.1:{port}/"), said, stop, port })
    }

    /// The words the page reported, in order.
    pub fn said(&self) -> Vec<String> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accepting thread so it sees the stop.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn answer(mut s: TcpStream, html: &str, said: &Mutex<Vec<String>>) {
    let _ = s.set_read_timeout(Some(READ_LIMIT));
    let mut reader = BufReader::new(match s.try_clone() {
        Ok(r) => r,
        Err(_) => return,
    });
    let mut head = String::new();
    if reader.read_line(&mut head).is_err() {
        return;
    }
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).map_or(true, |n| n == 0) || line.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                length = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut body = vec![0; length.min(64 * 1024)];
    let _ = reader.read_exact(&mut body);
    let reply = match route(&head) {
        Route::Said(word) => {
            said.lock().unwrap_or_else(PoisonError::into_inner).push(word);
            "HTTP/1.1 204 No Content\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n".to_string()
        }
        Route::Page => {
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close";
            format!("{head}\r\nContent-Length: {}\r\n\r\n{html}", html.len())
        }
        Route::Nothing => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
    };
    let _ = s.write_all(reply.as_bytes());
    let _ = s.shutdown(Shutdown::Both);
}

#[derive(Debug, PartialEq)]
enum Route {
    Page,
    Said(String),
    Nothing,
}

fn route(head: &str) -> Route {
    let mut words = head.split_whitespace();
    let (method, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    match (method, path.strip_prefix("/said/")) {
        ("POST" | "GET", Some(word)) if !word.is_empty() => Route::Said(word.trim_end_matches('/').to_string()),
        ("GET", None) if path != "/favicon.ico" => Route::Page,
        _ => Route::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(page: &Page, request: &str) -> String {
        let mut s = TcpStream::connect(page.address.trim_start_matches("http://").trim_end_matches('/')).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn the_page_is_served_and_what_it_reports_is_kept() {
        let page = Page::serve("<p>Привет</p>").unwrap();
        let got = ask(&page, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(got.starts_with("HTTP/1.1 200") && got.contains("charset=utf-8") && got.ends_with("<p>Привет</p>"), "{got}");
        assert!(ask(&page, "POST /said/hello HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}").starts_with("HTTP/1.1 204"));
        assert!(ask(&page, "GET /favicon.ico HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        assert_eq!(page.said(), ["hello"]);
    }

    #[test]
    fn routes() {
        assert_eq!(route("GET /?q=1 HTTP/1.1"), Route::Page);
        assert_eq!(route("POST /said/bye/ HTTP/1.1"), Route::Said("bye".into()));
        assert_eq!(route("POST /said/ HTTP/1.1"), Route::Nothing);
        assert_eq!(route("PUT / HTTP/1.1"), Route::Nothing);
    }
}
