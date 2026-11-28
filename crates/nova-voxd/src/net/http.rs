// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A plain HTTP/1.1 client on the speech runtime, for the providers' REST
//! APIs: one request per connection, TLS through rustls with the system's
//! roots, a body by length, in chunks or to the end. [`stream`] hands a
//! 2xx body over as it arrives (speech played while it downloads); [`call`]
//! reads a small answer whole, whatever its status, for the caller to
//! read an error from. Nothing here logs a body: it may hold text the user
//! said or a provider's message.

use super::Fail;
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::mpsc,
    time::timeout,
};

/// How long connecting, and then each read, may take.
const WAIT: Duration = Duration::from_secs(30);
/// The longest response head accepted.
const MAX_HEAD: usize = 16 << 10;
/// The most [`call`] reads of an answer.
const MOST: usize = 8 << 20;
/// The most of a refusal's body kept for the caller to read.
const REFUSAL: usize = 16 << 10;

/// An address: `http(s)://host[:port][/path]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

impl Url {
    pub fn parse(address: &str) -> Result<Url, Fail> {
        let base = address.trim();
        let bad = || Fail::Address(base.to_string());
        let (tls, rest) = match base.split_once("://") {
            Some(("https", rest)) => (true, rest),
            Some(("http", rest)) => (false, rest),
            _ => return Err(bad()),
        };
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        if authority.is_empty() || authority.contains(char::is_whitespace) || authority.contains('@') {
            return Err(bad());
        }
        // An IPv6 host is in brackets; the port follows them or the last colon.
        let (host, port) = match authority.strip_prefix('[') {
            Some(v6) => {
                let (host, after) = v6.split_once(']').ok_or_else(bad)?;
                (host, after.strip_prefix(':'))
            }
            None => match authority.rsplit_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (authority, None),
            },
        };
        let port = match port {
            Some(port) => port.parse().map_err(|_| bad())?,
            None => if tls { 443 } else { 80 },
        };
        if host.is_empty() {
            return Err(bad());
        }
        Ok(Url { tls, host: host.to_string(), port, path: path.trim_end_matches('/').to_string() })
    }

    /// The same server, another path under it.
    pub fn join(&self, path: &str) -> Url {
        Url { path: format!("{}{path}", self.path), ..self.clone() }
    }

    /// The `Host` header: the port only when it is not the scheme's own.
    fn host_header(&self) -> String {
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        match (self.tls, self.port) {
            (true, 443) | (false, 80) => host,
            (_, port) => format!("{host}:{port}"),
        }
    }
}

/// A request: method, where, the key (as `Authorization: Bearer`), what is sent.
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a Url,
    pub key: Option<&'a str>,
    /// The body's type (empty: no body).
    pub content_type: &'a str,
    pub body: &'a [u8],
}

impl<'a> Request<'a> {
    pub fn get(url: &'a Url, key: Option<&'a str>) -> Self {
        Self { method: "GET", url, key, content_type: "", body: b"" }
    }

    pub fn json(url: &'a Url, key: Option<&'a str>, body: &'a str) -> Self {
        Self { method: "POST", url, key, content_type: "application/json", body: body.as_bytes() }
    }

    /// The request, head and body, as it goes on the wire.
    pub fn bytes(&self) -> Vec<u8> {
        let path = if self.url.path.is_empty() { "/" } else { &self.url.path };
        let mut head = format!("{} {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: nova-voxd\r\nAccept: */*\r\nConnection: close\r\n", self.method, self.url.host_header());
        if !self.content_type.is_empty() || !self.body.is_empty() || self.method == "POST" {
            head.push_str(&format!("Content-Type: {}\r\nContent-Length: {}\r\n", if self.content_type.is_empty() { "application/octet-stream" } else { self.content_type }, self.body.len()));
        }
        if let Some(key) = self.key.map(str::trim).filter(|k| !k.is_empty()) {
            head.push_str(&format!("Authorization: Bearer {key}\r\n"));
        }
        head.push_str("\r\n");
        let mut bytes = head.into_bytes();
        bytes.extend_from_slice(self.body);
        bytes
    }
}

/// What the head of a response says.
#[derive(Debug, PartialEq, Eq)]
struct Head {
    status: u16,
    body: Body,
    content_type: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    Length(u64),
    Chunked,
    ToEnd,
}

fn parse_head(head: &[u8]) -> Result<Head, Fail> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let status = lines.next().and_then(|l| l.strip_prefix("HTTP/1.")).and_then(|l| l.get(2..5)).and_then(|s| s.parse().ok()).ok_or(Fail::Broken)?;
    let (mut body, mut content_type) = (Body::ToEnd, String::new());
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { continue };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim().to_ascii_lowercase());
        if name == "transfer-encoding" && value.contains("chunked") {
            body = Body::Chunked;
        } else if name == "content-length" && body != Body::Chunked {
            body = Body::Length(value.parse().map_err(|_| Fail::Broken)?);
        } else if name == "content-type" {
            content_type = value;
        }
    }
    Ok(Head { status, body, content_type })
}

/// `Transfer-Encoding: chunked`, taken apart as it arrives.
#[derive(Debug, Default)]
struct Chunked {
    /// Bytes left of the current chunk's data, then its CRLF.
    left: u64,
    in_data: bool,
    /// A size line or a CRLF still coming.
    line: Vec<u8>,
    done: bool,
}

impl Chunked {
    /// Takes `bytes` in, appending data to `out`; true once the last chunk is read.
    fn feed(&mut self, mut bytes: &[u8], out: &mut Vec<u8>) -> Result<bool, Fail> {
        while !bytes.is_empty() && !self.done {
            if self.in_data {
                let take = (self.left as usize).min(bytes.len());
                out.extend_from_slice(&bytes[..take]);
                bytes = &bytes[take..];
                self.left -= take as u64;
                if self.left == 0 {
                    self.in_data = false;
                    // The CRLF after the data comes as an empty "line".
                    self.line.clear();
                    self.line.push(b'#');
                }
                continue;
            }
            let Some(end) = bytes.iter().position(|&b| b == b'\n') else {
                self.line.extend_from_slice(bytes);
                if self.line.len() > 1024 {
                    return Err(Fail::Broken);
                }
                return Ok(false);
            };
            self.line.extend_from_slice(&bytes[..end]);
            bytes = &bytes[end + 1..];
            let line = std::mem::take(&mut self.line);
            if line.first() == Some(&b'#') {
                continue;
            }
            let text = String::from_utf8_lossy(&line);
            let size = text.trim().split(';').next().unwrap_or("");
            let size = u64::from_str_radix(size.trim(), 16).map_err(|_| Fail::Broken)?;
            if size == 0 {
                self.done = true;
            } else {
                self.left = size;
                self.in_data = true;
            }
        }
        Ok(self.done)
    }
}

/// A whole answer: its status, type and body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Sends `request` and reads the answer whole (at most 8 MB), whatever its status.
pub async fn call(request: &Request<'_>) -> Result<Answer, Fail> {
    let (tx, mut rx) = mpsc::channel(64);
    let bytes = request.bytes();
    let url = request.url.clone();
    let asked = async move { connect(&url, &bytes, Sink::All(tx)).await };
    let read = async {
        let mut body = Vec::new();
        while let Some(chunk) = rx.recv().await {
            body.extend(chunk?);
            if body.len() > MOST {
                return Err(Fail::TooBig);
            }
        }
        Ok(body)
    };
    let (head, body) = tokio::join!(asked, read);
    let (status, content_type) = head?;
    Ok(Answer { status, content_type, body: body? })
}

/// Sends `request` and streams a 2xx body into `tx` as it arrives; another
/// status is [`Fail::Status`] with the start of its body. Ends quietly when
/// nobody listens to `tx` any more.
pub async fn stream(request: &Request<'_>, tx: &mpsc::Sender<Result<Vec<u8>, String>>) -> Result<(), Fail> {
    connect(request.url, &request.bytes(), Sink::Ok(tx.clone())).await.map(drop)
}

/// Where a body goes: every body (with its status), or a 2xx one only.
enum Sink {
    All(mpsc::Sender<Result<Vec<u8>, Fail>>),
    Ok(mpsc::Sender<Result<Vec<u8>, String>>),
}

impl Sink {
    /// False when nobody listens any more.
    async fn send(&self, bytes: Vec<u8>) -> bool {
        match self {
            Sink::All(tx) => tx.send(Ok(bytes)).await.is_ok(),
            Sink::Ok(tx) => tx.send(Ok(bytes)).await.is_ok(),
        }
    }
}

/// Connects to `url`, sends `request` and hands the body over; returns the
/// status and the body's type.
async fn connect(url: &Url, request: &[u8], sink: Sink) -> Result<(u16, String), Fail> {
    let tcp = timeout(WAIT, TcpStream::connect((url.host.as_str(), url.port))).await.map_err(|_| Fail::NoLink)?.map_err(|_| Fail::NoLink)?;
    let _ = tcp.set_nodelay(true);
    if url.tls {
        let name = rustls::pki_types::ServerName::try_from(url.host.clone()).map_err(|_| Fail::NoLink)?;
        let tls = timeout(WAIT, tokio_rustls::TlsConnector::from(tls_config()).connect(name, tcp)).await.map_err(|_| Fail::NoLink)?.map_err(|_| Fail::Tls)?;
        exchange(tls, request, sink).await
    } else {
        exchange(tcp, request, sink).await
    }
}

fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: std::sync::OnceLock<Arc<rustls::ClientConfig>> = std::sync::OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let _ = rustls::crypto::ring::default_provider().install_default();
            let mut roots = rustls::RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(cert);
            }
            Arc::new(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
        })
        .clone()
}

/// One request and its response over `stream`.
async fn exchange<S>(mut stream: S, request: &[u8], sink: Sink) -> Result<(u16, String), Fail>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    stream.write_all(request).await.map_err(|_| Fail::Lost)?;
    stream.flush().await.map_err(|_| Fail::Lost)?;
    let mut buffer = vec![0u8; 16 << 10];
    let mut head = Vec::new();
    let split = loop {
        let n = timeout(WAIT, stream.read(&mut buffer)).await.map_err(|_| Fail::Silent)?.map_err(|_| Fail::Lost)?;
        if n == 0 {
            return Err(Fail::Lost);
        }
        head.extend_from_slice(&buffer[..n]);
        if let Some(at) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if head.len() > MAX_HEAD {
            return Err(Fail::Broken);
        }
    };
    let rest = head.split_off(split + 4);
    let Head { status, body: kind, content_type } = parse_head(&head[..split])?;
    let refused = !(200..300).contains(&status);
    let mut chunked = Chunked::default();
    let mut left = match kind {
        Body::Length(n) => Some(n),
        _ => None,
    };
    let mut pass = |bytes: &[u8]| -> Result<(Vec<u8>, bool), Fail> {
        match kind {
            Body::Chunked => {
                let mut out = Vec::new();
                let done = chunked.feed(bytes, &mut out)?;
                Ok((out, done))
            }
            Body::Length(_) => {
                let n = left.unwrap_or(0).min(bytes.len() as u64);
                left = left.map(|l| l - n);
                Ok((bytes[..n as usize].to_vec(), left == Some(0)))
            }
            Body::ToEnd => Ok((bytes.to_vec(), false)),
        }
    };
    // A refusal's body is the provider's words: kept whole (bounded) for
    // the caller, never logged.
    let mut refusal = Vec::new();
    let (first, mut done) = pass(&rest)?;
    let deliver = |bytes: Vec<u8>, refusal: &mut Vec<u8>| -> Option<Vec<u8>> {
        if refused && matches!(sink, Sink::Ok(_)) {
            let room = REFUSAL.saturating_sub(refusal.len());
            refusal.extend_from_slice(&bytes[..bytes.len().min(room)]);
            None
        } else {
            Some(bytes)
        }
    };
    if !first.is_empty() {
        if let Some(bytes) = deliver(first, &mut refusal) {
            if !sink.send(bytes).await {
                return Ok((status, content_type));
            }
        }
    }
    while !done {
        let n = timeout(WAIT, stream.read(&mut buffer)).await.map_err(|_| Fail::Silent)?.map_err(|_| Fail::Lost)?;
        if n == 0 {
            if kind == Body::ToEnd {
                break;
            }
            return Err(Fail::Lost);
        }
        let (bytes, end) = pass(&buffer[..n])?;
        done = end;
        if bytes.is_empty() {
            continue;
        }
        if let Some(bytes) = deliver(bytes, &mut refusal) {
            if !sink.send(bytes).await {
                // Nobody listens any more: the speech was hushed.
                return Ok((status, content_type));
            }
        } else if refusal.len() >= REFUSAL {
            break;
        }
    }
    if refused && matches!(sink, Sink::Ok(_)) {
        tracing::warn!(status, "speech: the provider refused");
        return Err(Fail::Status(status, refusal));
    }
    Ok((status, content_type))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, Read, Write};

    #[test]
    fn addresses_are_taken_apart() {
        let url = Url::parse("https://api.openai.com/v1").unwrap();
        assert_eq!(url, Url { tls: true, host: "api.openai.com".into(), port: 443, path: "/v1".into() });
        assert_eq!((url.host_header(), url.join("/audio/speech").path), ("api.openai.com".to_string(), "/v1/audio/speech".to_string()));
        let local = Url::parse(" http://localhost:8880/v1/ ").unwrap();
        assert_eq!((local.port, local.path.as_str(), local.host_header().as_str()), (8880, "/v1", "localhost:8880"));
        let v6 = Url::parse("http://[::1]:5002/v1").unwrap();
        assert_eq!((v6.host.as_str(), v6.port, v6.host_header().as_str()), ("::1", 5002, "[::1]:5002"));
        for bad in ["", "localhost:8880", "ftp://x", "http://", "http://a b", "http://h:port"] {
            assert!(Url::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn requests_carry_the_key_only_when_there_is_one() {
        let url = Url::parse("http://localhost:8880/v1/audio/speech").unwrap();
        let with = String::from_utf8(Request::json(&url, Some(" sk-1\n"), "{}").bytes()).unwrap();
        assert!(with.starts_with("POST /v1/audio/speech HTTP/1.1\r\nHost: localhost:8880\r\n"), "{with}");
        assert!(with.contains("Authorization: Bearer sk-1\r\n") && with.contains("Content-Length: 2\r\n") && with.ends_with("\r\n\r\n{}"));
        let get = String::from_utf8(Request::get(&url, None).bytes()).unwrap();
        assert!(!get.contains("Authorization") && !get.contains("Content-Length"), "{get}");
        let delete = Request { method: "DELETE", url: &url, key: Some("k"), content_type: "", body: b"" };
        assert!(String::from_utf8(delete.bytes()).unwrap().starts_with("DELETE /v1/audio/speech HTTP/1.1"));
    }

    #[test]
    fn heads_and_chunks_are_read() {
        assert_eq!(parse_head(b"HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nTransfer-Encoding: chunked"), Ok(Head { status: 200, body: Body::Chunked, content_type: "audio/wav".into() }));
        assert_eq!(parse_head(b"HTTP/1.0 401 Unauthorized\r\ncontent-length: 12"), Ok(Head { status: 401, body: Body::Length(12), content_type: String::new() }));
        assert!(parse_head(b"SSH-2.0-OpenSSH").is_err());
        let stream = b"4\r\nWiki\r\n6;ext=1\r\npedia \r\nE\r\nin \r\n\r\nchunks.\r\n0\r\n\r\n";
        let mut whole = Vec::new();
        assert_eq!(Chunked::default().feed(stream, &mut whole), Ok(true));
        assert_eq!(whole, b"Wikipedia in \r\n\r\nchunks.");
        let mut bytewise = Vec::new();
        let mut c = Chunked::default();
        let ends: Vec<bool> = stream.iter().map(|b| c.feed(&[*b], &mut bytewise).unwrap()).collect();
        assert_eq!(bytewise, whole);
        assert_eq!(ends.iter().filter(|e| **e).count(), 3, "done from the last chunk on");
        assert!(Chunked::default().feed(b"zz\r\n", &mut Vec::new()).is_err());
    }

    /// A one-shot HTTP server on a thread: reads one request, writes
    /// `answer` in pieces; returns its base address and (head, body) read.
    pub(crate) fn server(answer: Vec<Vec<u8>>) -> (String, std::thread::JoinHandle<(String, Vec<u8>)>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let mut stream = stream;
            for piece in answer {
                stream.write_all(&piece).unwrap();
                stream.flush().unwrap();
                std::thread::sleep(Duration::from_millis(5));
            }
            (head, body)
        });
        (addr, handle)
    }

    /// `body` as a chunked answer with `status`, in pieces of `piece` bytes.
    pub(crate) fn chunked(status: &str, content_type: &str, body: &[u8], piece: usize) -> Vec<Vec<u8>> {
        let mut answer = vec![format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nTransfer-Encoding: chunked\r\n\r\n").into_bytes()];
        for p in body.chunks(piece) {
            answer.push(format!("{:x}\r\n", p.len()).into_bytes().into_iter().chain(p.iter().copied()).chain(*b"\r\n").collect());
        }
        answer.push(b"0\r\n\r\n".to_vec());
        answer
    }

    /// `body` by length with `status`.
    pub(crate) fn whole(status: &str, content_type: &str, body: &[u8]) -> Vec<Vec<u8>> {
        let mut head = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n", body.len()).into_bytes();
        head.extend_from_slice(body);
        vec![head]
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    #[test]
    fn a_body_streams_in_and_a_refusal_keeps_its_words_for_the_caller() {
        let body: Vec<u8> = (0..900u32).map(|i| i as u8).collect();
        let (base, done) = server(chunked("200 OK", "audio/pcm", &body, 97));
        let url = Url::parse(&format!("{base}/v1/audio/speech")).unwrap();
        let (tx, mut rx) = mpsc::channel(64);
        let rt = runtime();
        rt.block_on(stream(&Request::json(&url, Some("k"), "{\"a\":1}"), &tx)).unwrap();
        drop(tx);
        let mut got = Vec::new();
        while let Some(chunk) = rx.blocking_recv() {
            got.extend(chunk.unwrap());
        }
        assert_eq!(got, body);
        let (head, sent) = done.join().unwrap();
        assert!(head.contains("Authorization: Bearer k") && sent == b"{\"a\":1}", "{head}");

        let (base, _) = server(whole("429 Too Many Requests", "application/json", br#"{"error":{"type":"insufficient_quota"}}"#));
        let url = Url::parse(&base).unwrap();
        let (tx, _rx) = mpsc::channel(64);
        match rt.block_on(stream(&Request::get(&url, None), &tx)) {
            Err(Fail::Status(429, words)) => assert!(String::from_utf8_lossy(&words).contains("insufficient_quota")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_small_answer_is_read_whole_whatever_its_status() {
        let rt = runtime();
        let (base, done) = server(vec![b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 12\r\n\r\n{\"models\":".to_vec(), b"1}".to_vec()]);
        let url = Url::parse(&format!("{base}/v1/tts-models")).unwrap();
        let answer = rt.block_on(call(&Request::get(&url, Some("k-1")))).unwrap();
        assert_eq!((answer.status, answer.content_type.as_str(), answer.body.as_slice()), (200, "application/json", &b"{\"models\":1}"[..]));
        let (head, _) = done.join().unwrap();
        assert!(head.starts_with("GET /v1/tts-models HTTP/1.1") && head.contains("Authorization: Bearer k-1"), "{head}");
        let (base, _) = server(whole("402 Payment Required", "text/plain", b"no"));
        let answer = rt.block_on(call(&Request::get(&Url::parse(&base).unwrap(), None))).unwrap();
        assert_eq!((answer.status, answer.ok(), answer.body.as_slice()), (402, false, &b"no"[..]));
        // Nobody listens on port 1.
        assert_eq!(rt.block_on(call(&Request::get(&Url::parse("http://127.0.0.1:1/").unwrap(), None))), Err(Fail::NoLink));
    }
}
