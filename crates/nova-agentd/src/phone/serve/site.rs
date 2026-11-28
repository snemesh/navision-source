// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Places v1, a site of the computer (docs/phone/b2-media-places.md): the agent names a site running here
//! (`http://localhost:5173`, `http://demo-fleet.localhost:58100`), and the phone's page asks it through the owner, one
//! request at a time. The owner asks only the site the span names — this computer's loopback, that very port — and only
//! over plain HTTP; what the site answers goes back as it is, but the hop-by-hop headers. A redirect to the same site
//! is followed here (a page in the phone cannot follow one of its own), its cookies carried along.
use super::{links::{self, Reach}, media_store::FILE_MAX, places::Copy};
use nova_phone::app::media::{MediaError, WebBody, WebHeader, MAX_WEB_HEADERS, MAX_WEB_INLINE};
use std::{io::{BufRead, BufReader, Read, Write}, net::{SocketAddr, TcpStream}, path::Path, time::Duration};

/// A site of this computer as a span names it: the host as written (it goes into `Host`, a dev server picks its app by
/// it) and the port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Site { host: String, port: u16 }

/// Connecting to a local site: it is on this computer, so it answers at once or is not running.
const CONNECT: Duration = Duration::from_secs(3);
/// Waiting for the next bytes of an answer: a local dev server may render a page or build a bundle first (tens of
/// seconds at worst); the phone's page waits as long, and a site that says nothing longer is taken as stuck.
const IDLE: Duration = Duration::from_secs(60);
/// A redirect chain of one request, followed at most this far (a login is two or three).
const REDIRECTS: usize = 5;
/// The status line and headers of an answer at most this many bytes: no site of a dev server sends more.
const HEAD_MAX: usize = 64 * 1024;
/// Headers that belong to one connection, never passed on (RFC 9110 §7.6.1), and those the owner sets itself.
const HOP: [&str; 11] = ["connection", "keep-alive", "proxy-connection", "transfer-encoding", "te", "trailer", "upgrade",
    "content-length", "host", "accept-encoding", "proxy-authorization"];

/// The site an address leads to, if it is one of this computer's: `http://` with `localhost`, a name under `.localhost`
/// (RFC 6761: always loopback), `127.0.0.1` or `[::1]`; the port as written or 80.
pub(super) fn site(url: &str) -> Option<Site> {
    let rest = url.strip_prefix("http://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') { return None; }
    let (host, port) = if authority.ends_with(']') || !authority.contains(':') { (authority, 80) } else {
        let (h, p) = authority.rsplit_once(':')?;
        (h, p.parse::<u16>().ok()?)
    };
    let host = host.to_ascii_lowercase();
    let label = |l: &str| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let local = host == "localhost" || host == "127.0.0.1" || host == "[::1]"
        || host.strip_suffix(".localhost").is_some_and(|n| n.split('.').all(label));
    (local && port != 0).then_some(Site { host, port })
}

/// The spans of `text` that are addresses of sites of this computer, each with its site; a span text naming two sites
/// in one entry names none (the phone could not tell which it opens).
pub(super) fn spans(text: &str) -> Vec<(String, Site)> {
    let mut out: Vec<(String, Site)> = Vec::new();
    let mut twice: Vec<String> = Vec::new();
    for (span, url) in nova_markdown::parse(text).url_links() {
        let Some(site) = site(&url) else { continue };
        match out.iter().find(|(t, _)| *t == span) {
            Some((_, s)) if *s != site => twice.push(span),
            Some(_) => {}
            None => out.push((span, site)),
        }
    }
    out.retain(|(t, _)| !twice.contains(t));
    out
}

/// One request of the phone's page.
pub(crate) struct Request<'a> { pub method: &'a str, pub path: &'a str, pub headers: &'a [WebHeader], pub body: &'a [u8] }

/// Asks the site the span `text` of entry `entry` names: the answer's status, headers and body — in the answer when
/// small, else copied into `store` as the capability `blob` of `scope`. `NotFound`: no such span, or the site is not
/// running; `TooLarge`: an answer past `FILE_MAX`.
pub(crate) fn fetch(to: Copy<'_>, journals: &Path, session: u64, reach: Option<&Reach>, (entry, text): (u64, &str), request: Request<'_>)
    -> Result<(u16, Vec<WebHeader>, WebBody), MediaError> {
    if reach.is_none() { return Err(MediaError::NotFound); }
    let (_, words) = links::words(journals, session)?.into_iter().find(|(seq, _)| *seq == entry).ok_or(MediaError::NotFound)?;
    let (_, site) = spans(&words).into_iter().find(|(span, _)| span == text).ok_or(MediaError::NotFound)?;
    let (status, headers, body) = follow(&site, request)?;
    let body = if body.len() <= MAX_WEB_INLINE { WebBody::Inline(body) } else {
        WebBody::Stored(to.store.fetched(to.scope, to.blob, &mut body.as_slice())?)
    };
    Ok((status, headers, body))
}

/// The request, and the redirects to the same site after it, with the cookies they set: the last answer, with every
/// cookie set on the way.
fn follow(site: &Site, request: Request<'_>) -> Result<(u16, Vec<WebHeader>, Vec<u8>), MediaError> {
    let (mut method, mut path, mut body) = (request.method.to_string(), request.path.to_string(), request.body.to_vec());
    let mut headers: Vec<WebHeader> = request.headers.to_vec();
    let mut set: Vec<WebHeader> = Vec::new();
    for _ in 0..=REDIRECTS {
        let (status, mut got, answer) = ask(site, &method, &path, &headers, &body)?;
        let location = got.iter().find(|h| h.name.eq_ignore_ascii_case("location")).map(|h| h.value.clone());
        let next = location.filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308)).and_then(|l| same_site(site, &l));
        let cookies: Vec<WebHeader> = got.iter().filter(|h| h.name.eq_ignore_ascii_case("set-cookie")).cloned().collect();
        let Some(next) = next else {
            got.retain(|h| !h.name.eq_ignore_ascii_case("set-cookie"));
            got.splice(0..0, set.into_iter().chain(cookies));
            return Ok((status, bounded(got), answer));
        };
        carry(&mut headers, &cookies);
        set.extend(cookies);
        if status == 303 || (matches!(status, 301 | 302) && method == "POST") {
            method = "GET".into();
            body.clear();
            headers.retain(|h| !h.name.eq_ignore_ascii_case("content-type"));
        }
        path = next;
    }
    Err(MediaError::NotFound)
}

/// The path a redirect leads to, if it stays on `site`: `/p`, or `http://host:port/p` of the same site.
fn same_site(site: &Site, location: &str) -> Option<String> {
    if location.starts_with('/') && !location.starts_with("//") { return Some(location.to_string()); }
    let to = self::site(location)?;
    if to != *site { return None; }
    let rest = location.strip_prefix("http://")?;
    let at = rest.find(['/', '?']).unwrap_or(rest.len());
    let path = &rest[at..];
    Some(if path.starts_with('/') { path.to_string() } else { format!("/{path}") })
}

/// The `Cookie` header of the request with the cookies `set` adds or replaces, as a browser would send them next.
fn carry(headers: &mut Vec<WebHeader>, set: &[WebHeader]) {
    let mut jar: Vec<(String, String)> = headers.iter().filter(|h| h.name.eq_ignore_ascii_case("cookie"))
        .flat_map(|h| h.value.split(';').filter_map(|p| p.trim().split_once('=').map(|(n, v)| (n.to_string(), v.to_string()))).collect::<Vec<_>>())
        .collect();
    for c in set {
        let Some((name, value)) = c.value.split(';').next().and_then(|p| p.trim().split_once('=')) else { continue };
        jar.retain(|(n, _)| n != name);
        jar.push((name.to_string(), value.to_string()));
    }
    headers.retain(|h| !h.name.eq_ignore_ascii_case("cookie"));
    if !jar.is_empty() { headers.push(WebHeader { name: "Cookie".into(), value: jar.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; ") }); }
}

/// Headers within the contract's bound: the first ones that fit.
fn bounded(headers: Vec<WebHeader>) -> Vec<WebHeader> {
    let mut used = 0;
    headers.into_iter().filter(|h| { used += h.name.len() + h.value.len(); used <= MAX_WEB_HEADERS }).collect()
}

/// One HTTP/1.1 exchange with the site on a connection of its own (closed after it).
fn ask(site: &Site, method: &str, path: &str, headers: &[WebHeader], body: &[u8]) -> Result<(u16, Vec<WebHeader>, Vec<u8>), MediaError> {
    let ip = if site.host == "[::1]" { "::1".parse().map_err(|_| MediaError::NotFound)? } else { std::net::IpAddr::from([127, 0, 0, 1]) };
    let mut stream = TcpStream::connect_timeout(&SocketAddr::new(ip, site.port), CONNECT).map_err(|_| MediaError::NotFound)?;
    stream.set_read_timeout(Some(IDLE)).and_then(|()| stream.set_write_timeout(Some(IDLE))).map_err(|_| MediaError::NotFound)?;
    let host = if site.port == 80 { site.host.clone() } else { format!("{}:{}", site.host, site.port) };
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nAccept-Encoding: identity\r\n");
    for h in headers.iter().filter(|h| !HOP.contains(&h.name.to_ascii_lowercase().as_str())) {
        head.push_str(&format!("{}: {}\r\n", h.name, h.value));
    }
    if !body.is_empty() || matches!(method, "POST" | "PUT" | "PATCH") { head.push_str(&format!("Content-Length: {}\r\n", body.len())); }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body)).map_err(|_| MediaError::NotFound)?;
    read(BufReader::new(stream), method == "HEAD")
}

/// An HTTP/1.1 answer: its status line, headers and body (by `Content-Length`, chunked, or to the end).
fn read(mut r: impl BufRead, head_only: bool) -> Result<(u16, Vec<WebHeader>, Vec<u8>), MediaError> {
    let broken = |_| MediaError::NotFound;
    let mut line = String::new();
    let used = std::cell::Cell::new(0usize);
    let next = |r: &mut dyn BufRead, line: &mut String| -> Result<(), MediaError> {
        line.clear();
        used.set(used.get() + r.take((HEAD_MAX - used.get().min(HEAD_MAX)) as u64).read_line(line).map_err(broken)?);
        if used.get() >= HEAD_MAX || !line.ends_with('\n') { return Err(MediaError::NotFound); }
        Ok(())
    };
    // A 1xx answer (`100 Continue`) is followed by the real one.
    let status = loop {
        next(&mut r, &mut line)?;
        let status: u16 = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).filter(|s| (100..=599).contains(s)).ok_or(MediaError::NotFound)?;
        if !(100..200).contains(&status) { break status; }
        loop { next(&mut r, &mut line)?; if line.trim_end().is_empty() { break; } }
    };
    let mut headers = Vec::new();
    let (mut length, mut chunked) = (None, false);
    loop {
        next(&mut r, &mut line)?;
        let l = line.trim_end_matches(['\r', '\n']);
        if l.is_empty() { break; }
        let Some((name, value)) = l.split_once(':') else { continue };
        let (name, value) = (name.trim(), value.trim());
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse::<u64>().ok(),
            "transfer-encoding" => chunked = value.to_ascii_lowercase().contains("chunked"),
            n if HOP.contains(&n) => {}
            _ => if !value.chars().any(|c| c.is_control() && c != '\t') && !name.is_empty() {
                headers.push(WebHeader { name: name.to_string(), value: value.to_string() });
            },
        }
    }
    if head_only || status == 204 || status == 304 { return Ok((status, headers, Vec::new())); }
    let mut body = Vec::new();
    if chunked {
        loop {
            // `HEAD_MAX` bounds the head; of a chunked body it bounds each chunk's own line, not all of them together:
            // a page streamed in many small chunks is far below `FILE_MAX`, which bounds the body.
            used.set(0);
            next(&mut r, &mut line)?;
            let size = u64::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16).map_err(|_| MediaError::NotFound)?;
            if size == 0 { break; }
            if body.len() as u64 + size > FILE_MAX { return Err(MediaError::TooLarge); }
            (&mut r).take(size).read_to_end(&mut body).map_err(broken)?;
            next(&mut r, &mut line)?;
        }
    } else {
        if length.is_some_and(|l| l > FILE_MAX) { return Err(MediaError::TooLarge); }
        (&mut r).take(length.unwrap_or(FILE_MAX + 1)).read_to_end(&mut body).map_err(broken)?;
        if body.len() as u64 > FILE_MAX { return Err(MediaError::TooLarge); }
        if length.is_some_and(|l| body.len() as u64 != l) { return Err(MediaError::NotFound); }
    }
    Ok((status, headers, body))
}

#[cfg(test)]
#[path = "site_tests.rs"]
mod tests;
