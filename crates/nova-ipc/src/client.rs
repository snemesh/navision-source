// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A blocking client of the control socket, for `nova-ctl` and scripts.

use crate::{to_line, Event, Gesture, Message, Pace, OutputInfo, Request, Screenshot, ShortcutInfo, WindowInfo, WorkspaceInfo};
use std::time::Instant;
use std::{
    collections::VecDeque,
    fmt,
    io::{self, BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};
use crate::wait::{self, REPLY_TIMEOUT};

pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    /// Events that arrived while a reply was awaited.
    events: VecDeque<Event>,
    /// The request whose reply did not come in time: it may still come,
    /// and would be taken for the next one's, so nothing more is asked.
    lost: Option<String>,
}

#[derive(Debug)]
pub enum Error {
    /// The socket cannot be reached, broke, or the reply took too long.
    Io(io::Error),
    /// The compositor refused the request ([`Message::Error`]).
    Refused(String),
    /// A line that is not this protocol, or an answer to something else.
    Protocol(String),
}

/// A refusal that means the compositor is another build than this
/// program: its parser does not know the request's `op`, or wants a field
/// the request no longer has (new fields are `#[serde(default)]`, so only
/// a build from before a field was dropped asks for one). The password
/// request lost its `command` that way: a `nova-askpass` rebuilt while the
/// session still ran the old compositor failed with no word why.
fn older(message: &str) -> bool {
    message.starts_with("bad request: unknown variant") || message.starts_with("bad request: missing field")
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(err) => err.fmt(f),
            Error::Refused(message) if older(message) => {
                write!(f, "NovaOS is running an older build that does not know this request: restart the session to use the new one ({message})")
            }
            Error::Refused(message) => f.write_str(message),
            Error::Protocol(what) => write!(f, "protocol error: {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Error::Io(err)
    }
}

impl Client {
    /// Connect to the compositor this process runs on ([`crate::socket_path`]).
    pub fn connect() -> Result<Client, Error> {
        Self::connect_to(&crate::socket_path())
    }

    pub fn connect_to(path: &Path) -> Result<Client, Error> {
        Self::over(UnixStream::connect(path)?)
    }

    fn over(stream: UnixStream) -> Result<Client, Error> {
        // A request line is small and the compositor reads in its loop:
        // a write that blocks this long is to a hung compositor.
        stream.set_write_timeout(Some(REPLY_TIMEOUT))?;
        Ok(Client { reader: BufReader::new(stream.try_clone()?), writer: stream, events: VecDeque::new(), lost: None })
    }

    /// A handle on this connection for another thread: shutting it down
    /// ends a request that waits here (with an error), and the compositor
    /// sees the client go (an ask of the user's it waits for is withdrawn).
    pub fn handle(&self) -> io::Result<UnixStream> {
        self.writer.try_clone()
    }

    /// Send `req` and wait for its reply, as long as that kind of request
    /// may take ([`wait::reply_limit`]: at once, a while for work done off
    /// the compositor's loop, as long as the user takes for a pick). A
    /// refusal comes back as [`Error::Refused`]; events that arrive first
    /// wait for [`Self::next_event`]. A reply that does not come in time
    /// ends this connection: the error says what and how long.
    pub fn request(&mut self, req: &Request) -> Result<Message, Error> {
        self.request_waiting(req, wait::reply_limit(req))
    }

    /// A request answered with [`Message::Ok`] (anything that changes something).
    pub fn act(&mut self, req: &Request) -> Result<(), Error> {
        match self.request(req)? {
            Message::Ok => Ok(()),
            other => Err(unexpected(other)),
        }
    }

    /// Wi‑Fi, Bluetooth, sound, brightness and batteries, as the control centre shows them.
    pub fn system(&mut self) -> Result<crate::SystemState, Error> {
        self.system_focus().map(|(state, _)| state)
    }

    /// [`Self::system`] and «Не беспокоить» (its kind while it is on).
    pub fn system_focus(&mut self) -> Result<(crate::SystemState, Option<crate::FocusMode>), Error> {
        match self.request(&Request::System)? {
            Message::System { state, focus } => Ok((*state, focus)),
            other => Err(unexpected(other)),
        }
    }

    /// The programs in the tray, those not shown too.
    pub fn tray(&mut self) -> Result<Vec<crate::TrayInfo>, Error> {
        match self.request(&Request::Tray)? {
            Message::Tray { items } => Ok(items),
            other => Err(unexpected(other)),
        }
    }

    /// Opens the menu of tray icon `id` on screen and returns it.
    pub fn tray_menu(&mut self, id: u64) -> Result<crate::TrayMenu, Error> {
        match self.request(&Request::TrayAction { id, action: crate::TrayAct::Menu })? {
            Message::TrayMenu { menu, .. } => Ok(menu),
            other => Err(unexpected(other)),
        }
    }

    /// The session's music players, and whether the music is on.
    pub fn media(&mut self) -> Result<(Vec<crate::MediaInfo>, bool), Error> {
        match self.request(&Request::Media)? {
            Message::Media { players, on } => Ok((players, on)),
            other => Err(unexpected(other)),
        }
    }

    /// Protocol version and compositor version.
    pub fn version(&mut self) -> Result<(u32, String), Error> {
        match self.request(&Request::Version)? {
            Message::Version { protocol, compositor } => Ok((protocol, compositor)),
            other => Err(unexpected(other)),
        }
    }

    /// Installed graphical apps, by name.
    pub fn apps(&mut self) -> Result<Vec<String>, Error> {
        match self.request(&Request::Apps)? {
            Message::Apps { apps } => Ok(apps),
            other => Err(unexpected(other)),
        }
    }

    /// Every installed app, hidden ones too, with its package.
    pub fn app_list(&mut self) -> Result<Vec<crate::AppInfo>, Error> {
        match self.request(&Request::AppList)? {
            Message::AppList { apps, .. } => Ok(apps),
            other => Err(unexpected(other)),
        }
    }

    /// What the user picks to share in NovaOS's picker: (monitor, window
    /// identifier), one of them. Waits as long as the user takes; a cancel
    /// is [`Error::Refused`].
    pub fn pick(&mut self) -> Result<(Option<String>, Option<String>), Error> {
        match self.request(&Request::Pick)? {
            Message::Picked { output, window } => Ok((output, window)),
            other => Err(unexpected(other)),
        }
    }

    /// Send `req` and wait for its reply as long as `timeout` (forever
    /// with `None`).
    fn request_waiting(&mut self, req: &Request, timeout: Option<Duration>) -> Result<Message, Error> {
        if let Some(op) = &self.lost {
            return Err(wait::lost(op).into());
        }
        if let Err(e) = self.writer.write_all(&to_line(req)) {
            // Part of the line may be on the wire: the next request would be glued to it.
            self.lost = Some(wait::op(req));
            return Err(e.into());
        }
        // The limit is of the whole wait: events that keep coming between
        // do not start it again, or a lost reply would be waited for as
        // long as the compositor has something to tell.
        let until = timeout.map(|t| Instant::now() + t);
        loop {
            let left = until.map(|u| u.saturating_duration_since(Instant::now()));
            let read = match left {
                // Nothing left to wait: a zero timeout would mean «for ever» to the socket.
                Some(left) if left.is_zero() => Err(Error::Io(io::ErrorKind::TimedOut.into())),
                left => self.reader.get_ref().set_read_timeout(left).map_err(Error::from).and_then(|()| self.read()),
            };
            match read {
                Ok(None) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the compositor closed the connection").into()),
                Ok(Some(Message::Event { event })) => self.events.push_back(event),
                Ok(Some(Message::Error { message })) => return Err(Error::Refused(message)),
                Ok(Some(reply)) => return Ok(reply),
                Err(Error::Io(e)) if wait::timed_out(&e) => {
                    let op = wait::op(req);
                    let err = wait::no_reply(&op, timeout.unwrap_or_default());
                    self.lost = Some(op);
                    return Err(err.into());
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Do `gesture` with the agent's hands ([`Request::Gesture`]) and wait
    /// until it is done, however long the typing takes: the user can stop
    /// it any time. → (completed, why it stopped early, pointer).
    pub fn gesture(&mut self, gesture: Gesture, pace: Pace, profile: Option<String>, seed: Option<u64>) -> Result<GestureOutcome, Error> {
        match self.request(&Request::Gesture { gesture, pace, profile, seed })? {
            Message::Gesture { completed, interrupted, pointer } => Ok(GestureOutcome { completed, interrupted, pointer }),
            other => Err(unexpected(other)),
        }
    }

    /// The current desktop frame of the focused window after its geometry has been drawn.
    /// During a rolling update, a compositor predating this request has only
    /// the old window settle; it is asked only if the caller raised the window.
    pub fn wait_window_ready(&mut self, id: u64, raised: bool, timeout_ms: u64) -> Result<crate::Frame, Error> {
        match self.request(&Request::WaitWindowReady { id, timeout_ms }) {
            Ok(Message::WindowReady { id: ready, frame }) if ready == id => Ok(frame),
            Ok(other) => Err(unexpected(other)),
            Err(Error::Refused(why)) if why.starts_with("bad request: unknown variant `wait_window_ready`,") => {
                if raised {
                    // These were the legacy focus wait's quiet period and soft deadline.
                    let (settled, _, changing) = self.wait_window_settled(id, 120, timeout_ms.min(1500))?;
                    if !settled && !changing.as_ref().is_some_and(|why| why.ends_with(" kept drawing")) {
                        return Err(Error::Refused(changing.unwrap_or_else(|| format!("window {id} did not settle"))));
                    }
                }
                self.windows()?.into_iter().find(|w| w.id == id && w.focused && w.drawn && !w.minimized)
                    .map(|w| w.frame).ok_or_else(|| Error::Refused(format!("window {id} is no longer visible and focused")))
            }
            Err(err) => Err(err),
        }
    }

    /// [`Request::WaitSettled`] → (settled, milliseconds waited).
    pub fn wait_settled(&mut self, quiet_ms: u64, timeout_ms: u64) -> Result<(bool, u64), Error> {
        self.wait_settled_why(quiet_ms, timeout_ms).map(|(settled, waited, _)| (settled, waited))
    }

    /// [`Self::wait_settled`], and what still changed when it did not settle.
    pub fn wait_settled_why(&mut self, quiet_ms: u64, timeout_ms: u64) -> Result<(bool, u64, Option<String>), Error> {
        self.wait_settled_of(quiet_ms, timeout_ms, false)
    }

    /// [`Self::wait_settled_why`]; `own`: only the compositor's own changes count ([`Request::WaitSettled`]).
    pub fn wait_settled_of(&mut self, quiet_ms: u64, timeout_ms: u64, own: bool) -> Result<(bool, u64, Option<String>), Error> {
        self.wait_settled_req(Request::WaitSettled { quiet_ms, timeout_ms, own, window: None, area: None, min_px: None })
    }

    /// [`Self::wait_settled_why`] of one window only ([`Request::WaitSettled`]).
    pub fn wait_window_settled(&mut self, window: u64, quiet_ms: u64, timeout_ms: u64) -> Result<(bool, u64, Option<String>), Error> {
        self.wait_settled_req(Request::WaitSettled { quiet_ms, timeout_ms, own: false, window: Some(window), area: None, min_px: None })
    }

    /// [`Self::wait_settled_why`] of the changes inside `area` only, and
    /// of windows' frames that redrew at least `min_px` logical pixels²
    /// ([`Request::WaitSettled`]).
    pub fn wait_area_settled(&mut self, area: Option<crate::Frame>, min_px: u32, quiet_ms: u64, timeout_ms: u64) -> Result<(bool, u64, Option<String>), Error> {
        self.wait_settled_req(Request::WaitSettled { quiet_ms, timeout_ms, own: false, window: None, area, min_px: Some(min_px) })
    }

    fn wait_settled_req(&mut self, req: Request) -> Result<(bool, u64, Option<String>), Error> {
        match self.request(&req)? {
            Message::Settled { settled, waited_ms, changing } => Ok((settled, waited_ms, changing)),
            other => Err(unexpected(other)),
        }
    }

    /// Where the pointer is: (x, y, output).
    pub fn pointer_position(&mut self) -> Result<(f64, f64, String), Error> {
        match self.request(&Request::PointerPosition)? {
            Message::PointerPosition { x, y, output } => Ok((x, y, output)),
            other => Err(unexpected(other)),
        }
    }

    /// Start recording ([`Request::Record`]: `req` must be one) → its id.
    /// Unless the request detaches it, the recording ends when this client
    /// is dropped.
    pub fn record(&mut self, req: &Request) -> Result<u64, Error> {
        match self.request(req)? {
            Message::Recording { id } => Ok(id),
            other => Err(unexpected(other)),
        }
    }

    /// End recording `id` and wait until its frames are written.
    pub fn stop_recording(&mut self, id: u64) -> Result<crate::Recorded, Error> {
        match self.request(&Request::StopRecording { id })? {
            Message::Recorded(recorded) => Ok(recorded),
            other => Err(unexpected(other)),
        }
    }

    /// Read text aloud ([`Request::Speak`]: `req` must be one) → the
    /// speech's id; its events come to a subscribed client.
    pub fn speak(&mut self, req: &Request) -> Result<u64, Error> {
        match self.request(req)? {
            Message::Speech { utterance } => Ok(utterance),
            other => Err(unexpected(other)),
        }
    }

    /// The voices of the engine in use → (engine, chosen voice, voices).
    pub fn voices(&mut self) -> Result<(String, String, Vec<crate::VoiceInfo>), Error> {
        match self.request(&Request::Voices)? {
            Message::Voices { engine, current, voices, .. } => Ok((engine, current, voices)),
            other => Err(unexpected(other)),
        }
    }

    /// «Стол агента» ([`Request::AgentDesk`]): how it is after `action`.
    pub fn agent_desk(&mut self, action: crate::DeskAction, size: Option<(u32, u32)>) -> Result<crate::DeskInfo, Error> {
        match self.request(&Request::AgentDesk { action, width: size.map(|s| s.0), height: size.map(|s| s.1) })? {
            Message::AgentDesk(info) => Ok(info),
            other => Err(unexpected(other)),
        }
    }

    /// Frame statistics on, off (`Some`), or only asked; `whole`: on in one
    /// period until off ([`Request::Profile`]).
    pub fn profile(&mut self, on: Option<bool>, whole: bool) -> Result<ProfileState, Error> {
        match self.request(&Request::Profile { on, whole })? {
            Message::Profile { on, last, quality } => Ok(ProfileState { on, last, quality }),
            other => Err(unexpected(other)),
        }
    }

    /// [`Request::Restart`]: what a pending restart waits for, after `act`.
    pub fn restart(&mut self, act: crate::RestartAct) -> Result<crate::RestartInfo, Error> {
        match self.request(&Request::Restart { act })? {
            Message::Restart(info) => Ok(info),
            other => Err(unexpected(other)),
        }
    }

    pub fn windows(&mut self) -> Result<Vec<WindowInfo>, Error> {
        match self.request(&Request::Windows)? {
            Message::Windows { windows } => Ok(windows),
            other => Err(unexpected(other)),
        }
    }

    pub fn workspaces(&mut self) -> Result<Vec<WorkspaceInfo>, Error> {
        match self.request(&Request::Workspaces)? {
            Message::Workspaces { workspaces } => Ok(workspaces),
            other => Err(unexpected(other)),
        }
    }

    /// What a press on the chrome would do, place by place ([`Request::ShellHits`]).
    pub fn shell_hits(&mut self) -> Result<Vec<crate::ShellHit>, Error> {
        match self.request(&Request::ShellHits)? {
            Message::ShellHits { hits } => Ok(hits),
            other => Err(unexpected(other)),
        }
    }

    pub fn outputs(&mut self) -> Result<Vec<OutputInfo>, Error> {
        match self.request(&Request::Outputs)? {
            Message::Outputs { outputs } => Ok(outputs),
            other => Err(unexpected(other)),
        }
    }

    pub fn shortcuts(&mut self) -> Result<Vec<ShortcutInfo>, Error> {
        match self.request(&Request::Shortcuts)? {
            Message::Shortcuts { shortcuts } => Ok(shortcuts),
            other => Err(unexpected(other)),
        }
    }

    /// What the user captured in NovaOS's picker ([`Request::PickShot`]):
    /// waits as long as the user takes; a cancel is [`Error::Refused`].
    pub fn pick_shot(&mut self, req: &Request) -> Result<Screenshot, Error> {
        match self.request(req)? {
            Message::Screenshot(shot) => Ok(shot),
            other => Err(unexpected(other)),
        }
    }

    /// [`Request::Screenshot`] or [`Request::Scanout`]: `req` must be one.
    pub fn screenshot(&mut self, req: &Request) -> Result<Screenshot, Error> {
        match self.request(req)? {
            Message::Screenshot(shot) => Ok(shot),
            other => Err(unexpected(other)),
        }
    }

    /// The next event after [`Request::Subscribe`], waiting as long as it
    /// takes; `None` once the compositor is gone.
    pub fn next_event(&mut self) -> Result<Option<Event>, Error> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Some(event));
        }
        self.event_timeout(None)?;
        match self.read()? {
            None => Ok(None),
            Some(Message::Event { event }) => Ok(Some(event)),
            Some(other) => Err(unexpected(other)),
        }
    }

    /// [`Self::next_event`], waiting at most `limit`: `None` when nothing
    /// came by then or the compositor is gone. A wait cut short may leave
    /// half a line read, so a client that got `None` is not read again.
    pub fn next_event_within(&mut self, limit: Duration) -> Result<Option<Event>, Error> {
        if let Some(event) = self.events.pop_front() {
            return Ok(Some(event));
        }
        // A zero timeout is refused: the shortest wait instead.
        self.event_timeout(Some(limit.max(Duration::from_millis(1))))?;
        match self.read() {
            Ok(None) => Ok(None),
            Ok(Some(Message::Event { event })) => Ok(Some(event)),
            Ok(Some(other)) => Err(unexpected(other)),
            Err(Error::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn event_timeout(&self, limit: Option<Duration>) -> io::Result<()> {
        let stream = self.reader.get_ref();
        match stream.set_read_timeout(limit) {
            // Darwin rejects SO_RCVTIMEO once the peer has closed. Drain any buffered final
            // event and let read_line report EOF, just as for a Linux socket.
            Err(err) if err.kind() == io::ErrorKind::InvalidInput && stream.peer_addr().is_err() => Ok(()),
            result => result,
        }
    }

    fn read(&mut self) -> Result<Option<Message>, Error> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        serde_json::from_str(&line).map(Some).map_err(|err| Error::Protocol(format!("{err}: {}", line.trim_end())))
    }
}

/// How a [`Client::gesture`] ended.
#[derive(Debug, Clone, PartialEq)]
pub struct GestureOutcome {
    pub completed: bool,
    /// Why it stopped early: `the user took over`, the screen locked…
    pub interrupted: Option<String>,
    /// Where the pointer is now.
    pub pointer: (f64, f64),
}

fn unexpected(msg: Message) -> Error {
    Error::Protocol(format!("unexpected reply {msg:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frame;

    /// A compositor that answers each request line with the next of `script`.
    fn serve(script: Vec<Vec<Message>>) -> (Client, std::thread::JoinHandle<Vec<Request>>) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut reader = BufReader::new(theirs.try_clone().unwrap());
            let mut theirs = theirs;
            let mut seen = Vec::new();
            for lines in script {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                seen.push(serde_json::from_str(&line).unwrap());
                for msg in lines {
                    theirs.write_all(&to_line(&msg)).unwrap();
                }
            }
            seen
        });
        (Client::over(ours).unwrap(), server)
    }

    fn window(id: u64) -> WindowInfo {
        WindowInfo {
            id,
            title: "t".into(),
            app_id: "a".into(),
            workspace: 1,
            frame: Frame { x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
            focused: false,
            maximized: false,
            fullscreen: false,
            minimized: false,
            builtin: false,
            output: String::new(),
            content: None,
            surface: None,
            pid: None,
            over_tiles: false,
            tabs: Vec::new(),
            drawn: true,
        }
    }

    #[test]
    fn only_an_older_compositor_uses_the_window_quiet_wait_for_aim() {
        let mut target = window(7);
        target.focused = true;
        let unsupported = Message::Error { message: "bad request: unknown variant `wait_window_ready`, expected one of `version`".into() };
        let still_drawing = Message::Settled { settled: false, waited_ms: 1500, changing: Some("Chromium kept drawing".into()) };
        let visible = Message::Windows { windows: vec![target.clone()] };
        let (mut client, server) = serve(vec![vec![unsupported.clone()], vec![still_drawing], vec![visible.clone()], vec![unsupported.clone()], vec![visible]]);
        assert_eq!(client.wait_window_ready(7, true, 10_000).unwrap(), target.frame);
        assert_eq!(client.wait_window_ready(7, false, 1500).unwrap(), target.frame);
        assert!(matches!(server.join().unwrap().as_slice(), [
            Request::WaitWindowReady { .. }, Request::WaitSettled { window: Some(7), quiet_ms: 120, timeout_ms: 1500, .. }, Request::Windows, Request::WaitWindowReady { .. }, Request::Windows
        ]));

        let (mut client, server) = serve(vec![vec![Message::Error { message: "window 7 did not finish presenting its current input geometry".into() }],
            vec![Message::WindowReady { id: 2, frame: target.frame }], vec![unsupported],
            vec![Message::Settled { settled: false, waited_ms: 1500, changing: Some("Chromium has not answered its configure".into()) }]]);
        assert!(matches!(client.wait_window_ready(7, true, 1500), Err(Error::Refused(_))));
        assert!(matches!(client.wait_window_ready(7, true, 1500), Err(Error::Protocol(_))));
        assert!(matches!(client.wait_window_ready(7, true, 1500), Err(Error::Refused(_))));
        assert_eq!(server.join().unwrap().len(), 4);
    }

    #[test]
    fn replies_come_in_order_and_events_wait() {
        let (mut client, server) = serve(vec![
            vec![Message::Ok],
            vec![Message::Event { event: Event::WorkspaceSwitched { workspace: 2 } }, Message::Windows { windows: vec![window(4)] }],
            vec![Message::Error { message: "no window 9".into() }],
            vec![Message::Event { event: Event::WindowClosed { id: 4 } }],
        ]);
        client.act(&Request::Subscribe).unwrap();
        assert_eq!(client.windows().unwrap(), vec![window(4)]);
        match client.act(&Request::Focus { id: 9 }) {
            Err(Error::Refused(message)) => assert_eq!(message, "no window 9"),
            other => panic!("{other:?}"),
        }
        // The event that came before the windows reply is not lost.
        assert_eq!(client.next_event().unwrap(), Some(Event::WorkspaceSwitched { workspace: 2 }));
        client.writer.write_all(&to_line(&Request::Windows)).unwrap();
        assert_eq!(client.next_event().unwrap(), Some(Event::WindowClosed { id: 4 }));
        let seen = server.join().unwrap();
        assert_eq!(seen, vec![Request::Subscribe, Request::Windows, Request::Focus { id: 9 }, Request::Windows]);
        assert_eq!(client.next_event().unwrap(), None, "the compositor is gone");
    }

    #[test]
    fn events_can_be_waited_for_a_while() {
        let (mut client, server) = serve(vec![vec![Message::Ok, Message::Event { event: Event::WindowClosed { id: 4 } }], vec![]]);
        client.act(&Request::Subscribe).unwrap();
        assert_eq!(client.next_event_within(Duration::from_secs(5)).unwrap(), Some(Event::WindowClosed { id: 4 }));
        let begun = std::time::Instant::now();
        // The server waits for a second request that never comes: silence.
        assert_eq!(client.next_event_within(Duration::from_millis(50)).unwrap(), None);
        assert!(begun.elapsed() < Duration::from_secs(2), "the wait ends at its limit");
        drop(client);
        server.join().unwrap();
    }

    #[test]
    fn hands_wait_for_their_replies() {
        let (mut client, server) = serve(vec![
            vec![Message::Gesture { completed: false, interrupted: Some("the user took over".into()), pointer: (5.0, 6.0) }],
            vec![Message::Settled { settled: true, waited_ms: 420, changing: None }],
            vec![Message::PointerPosition { x: 5.0, y: 6.0, output: "HDMI-A-1".into() }],
        ]);
        let g = Gesture::Keys { combo: "ctrl+s".into() };
        let out = client.gesture(g.clone(), Pace::Fast, None, Some(3)).unwrap();
        assert_eq!(out, GestureOutcome { completed: false, interrupted: Some("the user took over".into()), pointer: (5.0, 6.0) });
        assert_eq!(client.wait_settled(400, 1000).unwrap(), (true, 420));
        assert_eq!(client.pointer_position().unwrap(), (5.0, 6.0, "HDMI-A-1".into()));
        let seen = server.join().unwrap();
        assert_eq!(seen[0], Request::Gesture { gesture: g, pace: Pace::Fast, profile: None, seed: Some(3) });
        assert_eq!(seen[1], Request::WaitSettled { quiet_ms: 400, timeout_ms: 1000, own: false, window: None, area: None, min_px: None });
    }

    #[test]
    fn a_reply_that_does_not_come_in_time_ends_the_connection_and_says_so() {
        // The server reads the request and never answers it.
        let (mut client, server) = serve(vec![vec![], vec![]]);
        let begun = std::time::Instant::now();
        let err = client.request_waiting(&Request::Windows, Some(Duration::from_millis(50))).unwrap_err().to_string();
        assert!(begun.elapsed() < Duration::from_secs(2), "the wait ends at its limit");
        assert!(err.contains("NovaOS did not answer «windows»") && err.contains("connect again"), "{err}");
        // A late reply would be taken for the next request's: none is sent.
        let err = client.windows().unwrap_err().to_string();
        assert!(err.contains("lost the reply to «windows»"), "{err}");
        drop(client);
        assert_eq!(server.join().unwrap(), vec![Request::Windows], "nothing more was written");
    }

    /// Events that keep coming do not hide a reply that was lost: the limit
    /// is of the whole wait, not of each silence between two lines.
    #[test]
    fn events_that_keep_coming_do_not_keep_a_lost_reply_waited_for() {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        // A compositor that takes the request, never answers it and tells of something every 20 ms.
        let server = std::thread::spawn(move || {
            let mut theirs = theirs;
            let event = to_line(&Message::Event { event: Event::WindowClosed { id: 4 } });
            while stopped.recv_timeout(Duration::from_millis(20)).is_err() {
                if theirs.write_all(&event).is_err() {
                    break;
                }
            }
        });
        let mut client = Client::over(ours).unwrap();
        let begun = std::time::Instant::now();
        let err = client.request_waiting(&Request::Windows, Some(Duration::from_millis(200))).unwrap_err().to_string();
        let _ = stop.send(());
        server.join().unwrap();
        assert!(err.contains("NovaOS did not answer «windows»"), "{err}");
        assert!(begun.elapsed() < Duration::from_secs(5), "the wait ends at its limit");
        assert!(client.next_event().unwrap().is_some(), "what it told meanwhile is kept");
    }

    /// A request that could not be written whole leaves half a line on the
    /// wire: the next request would be glued to it, so none is sent.
    #[test]
    fn a_request_written_half_ends_the_connection() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let mut client = Client::over(ours).unwrap();
        client.writer.set_write_timeout(Some(Duration::from_millis(50))).unwrap();
        // Nobody reads: a line larger than the socket's buffer stops half way.
        let huge = Request::Spawn { command: "x".repeat(8 << 20) };
        assert!(matches!(client.request_waiting(&huge, Some(Duration::from_secs(5))), Err(Error::Io(_))));
        let err = client.windows().unwrap_err().to_string();
        assert!(err.contains("connect again"), "{err}");
    }

    #[test]
    fn a_wrong_answer_is_a_protocol_error() {
        let (mut client, _server) = serve(vec![vec![Message::Ok]]);
        assert!(matches!(client.windows(), Err(Error::Protocol(_))));
        assert!(matches!(client.windows(), Err(Error::Io(_))), "and then the compositor is gone");
    }
}

#[cfg(test)]
mod older_tests {
    use super::*;

    #[test]
    fn an_older_compositor_is_named_as_such() {
        let old = Error::Refused("bad request: unknown variant `speak`, expected one of `version` at line 1 column 13".into());
        assert!(old.to_string().starts_with("NovaOS is running an older build"));
        let old = Error::Refused("bad request: missing field `command` at line 1 column 40".into());
        assert!(old.to_string().starts_with("NovaOS is running an older build"), "a dropped field: {old}");
        assert_eq!(Error::Refused("no such window".into()).to_string(), "no such window");
    }
}

/// [`Client::profile`]'s answer: the frame statistics on, and their last line.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileState {
    pub on: bool,
    pub last: Option<String>,
    /// The look's level the frames chose; `None` from older builds.
    pub quality: Option<String>,
}
