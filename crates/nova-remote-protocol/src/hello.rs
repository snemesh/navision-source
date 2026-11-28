// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The handshake: the first message of the control channel each way.
//!
//! The client says which protocol versions it speaks, how it proves it may
//! connect and what its screens are; the server answers with the version
//! both will speak, the session the client is attached to and a ticket to
//! come back with after a dropped connection, or refuses and says why.
//!
//! The client gets its first proof over SSH: `nova-remote attach` on the
//! server prints a one-time token and the server certificate's fingerprint
//! (the way mosh starts), so no password crosses the new connection and the
//! certificate needs no authority. A [`Welcome`] then carries a ticket that
//! replaces the token for later reconnects of the same session.

use serde::{Deserialize, Serialize};

/// What `nova-remote attach` prints on the server, one line of JSON, for
/// the client that ran it over SSH: where to connect and how to prove it.
/// The SSH login is the only authentication the person does; the token is
/// good for one connection within a minute or so, and the fingerprint pins
/// the server's self-signed certificate, so nothing can sit in between.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attach {
    /// The UDP port of `nova-remoted` on the host the client reached by SSH.
    pub port: u16,
    /// SHA-256 of the server certificate (DER), lowercase hex.
    pub fingerprint: String,
    /// The one-time token for [`Auth::Token`].
    pub token: String,
    /// The versions the server speaks, oldest and newest.
    pub versions: (u16, u16),
    /// The server's build, shown in the client's list.
    #[serde(default)]
    pub build: String,
}

/// The version of the protocol this build speaks. A change an older peer
/// can read (a new field with a default, a new message it may skip) keeps
/// the number; a change that alters what an existing message means bumps it.
pub const PROTOCOL_VERSION: u16 = 1;

/// The oldest version this build still speaks.
pub const OLDEST_VERSION: u16 = 1;

/// Client → server, first on the control channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    /// The versions the client speaks, oldest and newest.
    pub versions: (u16, u16),
    pub auth: Auth,
    pub client: Peer,
    /// The client's screens, which become the server's outputs.
    #[serde(default)]
    pub screens: Vec<Screen>,
}

impl Hello {
    pub fn new(auth: Auth, client: Peer, screens: Vec<Screen>) -> Self {
        Self { versions: (OLDEST_VERSION, PROTOCOL_VERSION), auth, client, screens }
    }
}

/// How the client proves it may attach.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Auth {
    /// The one-time token `nova-remote attach` printed over SSH.
    Token(String),
    /// The ticket of an earlier [`Welcome`]: the same session, again.
    Ticket(String),
}

/// What a side says about itself, for logs and the server list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    /// "Remote Navision" on the client, "nova-remoted" on the server.
    pub name: String,
    /// The build: a version or a commit.
    pub build: String,
    /// "macos 15.1", "ubuntu 26.04".
    #[serde(default)]
    pub os: String,
    /// The machine's name, shown in the client's list of servers.
    #[serde(default)]
    pub host: String,
    /// A client: the parts of the interface it draws itself
    /// ([`crate::scene::local`]). Nothing for a server or an older client.
    #[serde(default)]
    pub draws: crate::scene::local::Draws,
    /// A client: the sound formats it can play, best first. The server sends
    /// the first format it can produce (for now Pcm16 stereo at 8–192 kHz:
    /// PipeWire resamples to the rate), if the list has one. Nothing: no
    /// sound (a server, an older client).
    #[serde(default)]
    pub hears: Vec<crate::scene::Lenient<crate::audio::Format>>,
    /// A client: what it takes beyond the plain messages.
    #[serde(default)]
    pub takes: Takes,
    /// A server: what it lets the client do beyond the plain input.
    #[serde(default)]
    pub offers: Offers,
    /// A client: the codecs of window pixels it decodes, best first.
    #[serde(default)]
    pub decodes: Vec<crate::scene::Lenient<Codec>>,
    /// The print of the motion code this side was built with ([`MOTION`]).
    /// Nothing from an older build.
    #[serde(default)]
    pub motion: String,
}

/// The print of the motion code the client moves the server's parts with
/// and the server moves them with: a hash, made at build time (build.rs),
/// of the shared crates' code of motion (nova-anim, nova-shell-live and
/// the files of nova-shell-ui that move). A server updated past the
/// client's build has another, so the client would move its parts with
/// other springs than the server's; `PROTOCOL_VERSION` does not change
/// for that.
pub const MOTION: &str = include_str!(concat!(env!("OUT_DIR"), "/motion"));

/// How a peer's motion code compares with this build's ([`Peer::motion_code`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionCode {
    /// Built from the same code of motion.
    Same,
    /// Built from other code: the parts it would move itself move otherwise here.
    Other,
    /// An older build that does not say.
    Unsaid,
}

impl Peer {
    /// How this peer's motion code compares with this build's.
    pub fn motion_code(&self) -> MotionCode {
        match self.motion.as_str() {
            "" => MotionCode::Unsaid,
            m if m == MOTION => MotionCode::Same,
            _ => MotionCode::Other,
        }
    }

    /// What the server leaves to this client to draw and move itself: all
    /// it asks for, unless it was built from other motion code than this
    /// build — then only what does not move ([`Draws::motionless`]), and
    /// the server moves the rest itself and sends it in frames.
    pub fn draws_to_leave(&self) -> crate::scene::local::Draws {
        match self.motion_code() {
            MotionCode::Other => self.draws.motionless(),
            MotionCode::Same | MotionCode::Unsaid => self.draws,
        }
    }
}

/// What a client takes beyond the plain messages (in `Peer.takes`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Takes {
    /// zstd with a history (`Packed`) on the scene's streams.
    pub packed: bool,
    /// Joins a big blob sent in pieces (`Blob::Part`); the server sends
    /// parts only to a client that says so.
    pub parts: bool,
}

/// What a server lets the client do beyond the plain input (in `Peer.offers`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offers {
    /// The client's own strip of desktops: `Input::Desk` on release.
    pub desk_input: bool,
}

/// A codec of window pixels the client decodes (in `Peer.decodes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    Jpeg,
    /// `Tile::H264`: a region as an H.264 stream.
    H264,
}

/// One screen of the client, in its own logical points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Screen {
    /// Stable across reconnects of this client, so that windows go back to
    /// the screen they were on.
    pub id: String,
    pub width: u32,
    pub height: u32,
    /// Pixels per point (2 on a Retina display).
    pub scale: f64,
    /// Refresh rate in millihertz; 0 if unknown.
    #[serde(default)]
    pub refresh_mhz: u32,
    #[serde(default)]
    pub primary: bool,
}

/// Server → client: the session is attached.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// The version both sides speak from here on.
    pub version: u16,
    /// The session the client sees: the same one on every reconnect, with
    /// its windows and agents still running.
    pub session: String,
    /// Replaces the token on the next connection of this session.
    pub ticket: String,
    pub server: Peer,
}

/// Server → client instead of [`Welcome`]; the server closes the
/// connection after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    /// No version both speak: the server's oldest and newest.
    Version(u16, u16),
    /// The token was used, expired or never issued; the ticket is unknown.
    Auth,
    /// Something else, in words for the person.
    Other(String),
}

/// What a server answers a [`Hello`] with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)] // one answer per connection: a box would only move the welcome to the heap
pub enum Answer {
    Welcome(Welcome),
    Refused(Refusal),
}

/// The newest version both sides speak, or what the server speaks if
/// there is none: the server checks this before it looks at the proof.
pub fn agree(client: (u16, u16), server: (u16, u16)) -> Result<u16, Refusal> {
    let newest = client.1.min(server.1);
    let oldest = client.0.max(server.0);
    if client.0 > client.1 || newest < oldest {
        return Err(Refusal::Version(server.0, server.1));
    }
    Ok(newest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire;

    #[test]
    fn the_newest_common_version_is_chosen() {
        assert_eq!(agree((1, 3), (2, 5)), Ok(3));
        assert_eq!(agree((1, 1), (1, 1)), Ok(1));
        assert_eq!(agree((4, 6), (1, 3)), Err(Refusal::Version(1, 3)));
        assert_eq!(agree((1, 2), (3, 4)), Err(Refusal::Version(3, 4)));
        assert_eq!(agree((3, 1), (1, 4)), Err(Refusal::Version(1, 4)), "a reversed range is refused");
    }

    #[test]
    fn this_build_agrees_with_itself() {
        let hello = Hello::new(Auth::Token("t".into()), Peer::default(), vec![]);
        assert_eq!(agree(hello.versions, (OLDEST_VERSION, PROTOCOL_VERSION)), Ok(PROTOCOL_VERSION));
    }

    #[test]
    fn a_hello_and_its_answer_cross_the_wire() {
        let hello = Hello::new(
            Auth::Token("one-time".into()),
            Peer { name: "Remote Navision".into(), build: "0.1.0".into(), os: "macos 15.1".into(), host: "mac".into(), ..Peer::default() },
            vec![Screen { id: "built-in".into(), width: 1512, height: 982, scale: 2.0, refresh_mhz: 120_000, primary: true }],
        );
        let back: Hello = wire::decode(&wire::encode(&hello).unwrap()).unwrap();
        assert_eq!(back, hello);
        let answer = Answer::Welcome(Welcome {
            version: 1,
            session: "s1".into(),
            ticket: "tk".into(),
            server: Peer { name: "nova-remoted".into(), ..Peer::default() },
        });
        let back: Answer = wire::decode(&wire::encode(&answer).unwrap()).unwrap();
        assert_eq!(back, answer);
    }

    #[test]
    fn attach_is_one_line_of_json() {
        let attach = Attach { port: 60001, fingerprint: "ab".repeat(32), token: "t".into(), versions: (1, 1), build: "0.1.0".into() };
        let line = serde_json::to_string(&attach).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(serde_json::from_str::<Attach>(&line).unwrap(), attach);
        let old: Attach = serde_json::from_str(r#"{"port":1,"fingerprint":"f","token":"t","versions":[1,1]}"#).unwrap();
        assert_eq!(old.build, "");
    }

    #[test]
    fn a_hello_without_screens_still_reads() {
        #[derive(Serialize)]
        struct Bare {
            versions: (u16, u16),
            auth: Auth,
            client: Peer,
        }
        let bare = Bare { versions: (1, 1), auth: Auth::Ticket("x".into()), client: Peer::default() };
        let hello: Hello = wire::decode(&wire::encode(&bare).unwrap()).unwrap();
        assert!(hello.screens.is_empty());
    }

    /// `Peer` as it was before sound: what an older build reads and sends.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct OldPeer {
        name: String,
        build: String,
        #[serde(default)]
        os: String,
        #[serde(default)]
        host: String,
        #[serde(default)]
        draws: crate::scene::local::Draws,
    }

    fn mac() -> Peer {
        Peer {
            name: "Remote Navision".into(),
            build: "0.2.0".into(),
            os: "macos 15.1".into(),
            host: "mac".into(),
            draws: crate::scene::local::Draws { dock: true, ..Default::default() },
            hears: vec![crate::scene::Lenient::Known(crate::audio::PCM)],
            ..Peer::default()
        }
    }

    #[test]
    fn a_hello_from_a_client_without_sound_reads_with_nothing_heard() {
        #[derive(Serialize)]
        struct Bare {
            versions: (u16, u16),
            auth: Auth,
            client: OldPeer,
        }
        let old = OldPeer {
            name: "Remote Navision".into(),
            build: "0.1.0".into(),
            os: "macos 15.1".into(),
            host: "mac".into(),
            draws: crate::scene::local::Draws { bar: true, ..Default::default() },
        };
        let bare = Bare { versions: (1, 1), auth: Auth::Token("t".into()), client: old };
        let hello: Hello = wire::decode(&wire::encode(&bare).unwrap()).unwrap();
        assert!(hello.client.hears.is_empty());
        assert_eq!(hello.client.name, "Remote Navision");
        assert_eq!(hello.client.build, "0.1.0");
        assert_eq!(hello.client.os, "macos 15.1");
        assert_eq!(hello.client.host, "mac");
        assert!(hello.client.draws.bar);
        assert_eq!(hello.auth, Auth::Token("t".into()));
    }

    #[test]
    fn a_peer_that_hears_crosses_the_wire() {
        let hello = Hello::new(Auth::Ticket("tk".into()), mac(), vec![]);
        let back: Hello = wire::decode(&wire::encode(&hello).unwrap()).unwrap();
        assert_eq!(back, hello);
        assert_eq!(back.client.hears, [crate::scene::Lenient::Known(crate::audio::PCM)]);
        assert!(Peer::default().hears.is_empty(), "a server and an older client hear nothing");
    }

    #[test]
    fn an_older_build_reads_a_peer_that_hears() {
        let new = mac();
        let old: OldPeer = wire::decode(&wire::encode(&new).unwrap()).unwrap();
        assert_eq!(
            old,
            OldPeer { name: new.name, build: new.build, os: new.os, host: new.host, draws: new.draws }
        );
    }

    #[test]
    fn an_older_build_reads_a_hello_that_hears() {
        #[derive(Debug, Deserialize)]
        struct OldHello {
            versions: (u16, u16),
            auth: Auth,
            client: OldPeer,
            #[serde(default)]
            screens: Vec<Screen>,
        }
        let hello = Hello::new(Auth::Token("t".into()), mac(), vec![]);
        let old: OldHello = wire::decode(&wire::encode(&hello).unwrap()).unwrap();
        assert_eq!(old.versions, hello.versions);
        assert_eq!(old.auth, hello.auth);
        assert_eq!(old.client.name, "Remote Navision");
        assert!(old.screens.is_empty());
    }

    #[test]
    fn a_format_this_build_does_not_know_is_unknown_and_the_peer_still_reads() {
        // A later build that also hears Opus, which this one does not know.
        #[derive(Serialize)]
        enum LaterFormat {
            Opus { rate: u32, channels: u8, bitrate: u32 },
            Pcm16 { rate: u32, channels: u8 },
        }
        #[derive(Serialize)]
        struct LaterPeer {
            name: String,
            build: String,
            os: String,
            host: String,
            hears: Vec<LaterFormat>,
        }
        #[derive(Serialize)]
        struct LaterHello {
            versions: (u16, u16),
            auth: Auth,
            client: LaterPeer,
        }
        let later = LaterHello {
            versions: (1, 1),
            auth: Auth::Token("t".into()),
            client: LaterPeer {
                name: "Remote Navision".into(),
                build: "0.9.0".into(),
                os: "macos 16".into(),
                host: "mac".into(),
                hears: vec![
                    LaterFormat::Opus { rate: 48_000, channels: 2, bitrate: 128_000 },
                    LaterFormat::Pcm16 { rate: 48_000, channels: 2 },
                ],
            },
        };
        let hello: Hello = wire::decode(&wire::encode(&later).unwrap()).unwrap();
        assert_eq!(
            hello.client.hears,
            [crate::scene::Lenient::Unknown, crate::scene::Lenient::Known(crate::audio::PCM)]
        );
        assert_eq!(hello.client.name, "Remote Navision");
        assert_eq!(hello.client.build, "0.9.0");
        assert_eq!(hello.client.os, "macos 16");
        assert_eq!(hello.client.host, "mac");
    }

    #[test]
    fn hears_crosses_the_wire_in_the_clients_order() {
        // The wire only carries the list; which format is sent is the
        // server's choice (`sound::pick` in nova-remoted), not checked here.
        let mut peer = mac();
        let cd = crate::audio::Format::Pcm16 { rate: 44_100, channels: 2 };
        let six = crate::audio::Format::Pcm16 { rate: 44_100, channels: 6 };
        peer.hears = vec![
            crate::scene::Lenient::Known(cd),
            crate::scene::Lenient::Known(crate::audio::PCM),
            crate::scene::Lenient::Known(six),
        ];
        let back: Peer = wire::decode(&wire::encode(&peer).unwrap()).unwrap();
        assert_eq!(back.hears, peer.hears, "every format, in the client's order");
    }

    // T9: what each side says it can beyond the parts it draws
    // (`Peer.takes`, `Peer.offers`, `Peer.decodes`), across builds. The
    // fields are looked at on the wire (`ciborium::Value`), so that these
    // tests are the same before and after they are added.

    use crate::scene::local::{Draws, HintKinds};
    use crate::scene::Lenient;
    use nova_paint::hint::HintKind;
    use serde::de::DeserializeOwned;

    /// `Draws` of a build before the apps' scenes (part of it).
    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct DrawsBeforeApps {
        dock: bool,
        bar: bool,
        windows: bool,
    }

    /// `Peer` of a build before these capabilities.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct PeerBeforeApps {
        name: String,
        build: String,
        #[serde(default)]
        os: String,
        #[serde(default)]
        host: String,
        #[serde(default)]
        draws: DrawsBeforeApps,
        #[serde(default)]
        hears: Vec<Lenient<crate::audio::Format>>,
    }

    /// `Peer` of a build with them.
    #[derive(Debug, Serialize)]
    struct PeerWithApps {
        name: String,
        build: String,
        os: String,
        host: String,
        draws: Draws,
        hears: Vec<Lenient<crate::audio::Format>>,
        takes: Takes,
        offers: Offers,
        decodes: Vec<Lenient<Codec>>,
    }

    #[derive(Serialize, Deserialize)]
    struct HelloOf<P> {
        versions: (u16, u16),
        auth: Auth,
        client: P,
        #[serde(default)]
        screens: Vec<Screen>,
    }

    #[derive(Serialize, Deserialize)]
    struct WelcomeOf<P> {
        version: u16,
        session: String,
        ticket: String,
        server: P,
    }

    fn old_mac() -> PeerBeforeApps {
        PeerBeforeApps {
            name: "Remote Navision".into(),
            build: "0.2.0".into(),
            os: "macos 15.1".into(),
            host: "mac".into(),
            draws: DrawsBeforeApps { dock: true, bar: true, windows: true },
            hears: vec![Lenient::Known(crate::audio::PCM)],
        }
    }

    fn new_mac(draws: Draws, takes: Takes, decodes: Vec<Lenient<Codec>>) -> PeerWithApps {
        PeerWithApps {
            name: "Remote Navision".into(),
            build: "0.3.0".into(),
            os: "macos 15.1".into(),
            host: "mac".into(),
            draws,
            hears: vec![Lenient::Known(crate::audio::PCM)],
            takes,
            offers: Offers::default(),
            decodes,
        }
    }

    fn old_server() -> PeerBeforeApps {
        PeerBeforeApps { name: "nova-remoted".into(), build: "0.2.0".into(), os: "ubuntu 26.04".into(), host: "nova".into(), draws: DrawsBeforeApps::default(), hears: vec![] }
    }

    fn new_server(offers: Offers) -> PeerWithApps {
        PeerWithApps {
            name: "nova-remoted".into(),
            build: "0.3.0".into(),
            os: "ubuntu 26.04".into(),
            host: "nova".into(),
            draws: Draws::default(),
            hears: vec![],
            takes: Takes::default(),
            offers,
            decodes: vec![],
        }
    }

    /// Bytes of one build read by another.
    fn across<T: DeserializeOwned>(msg: &impl Serialize) -> T {
        wire::decode(&wire::encode(msg).unwrap()).expect("the other build reads it")
    }

    /// A field of `peer` as this build would send it on, read as `T`;
    /// `None` if it does not send that field at all.
    fn sent<T: DeserializeOwned>(peer: &Peer, name: &str) -> Option<T> {
        let value = ciborium::Value::serialized(peer).unwrap();
        let ciborium::Value::Map(fields) = value else { panic!("a peer is a map: {value:?}") };
        fields.into_iter().find(|(k, _)| k.as_text() == Some(name)).map(|(_, v)| v.deserialized().unwrap_or_else(|e| panic!("{name}: {e}")))
    }

    /// What this build makes of `peer`'s capabilities.
    fn capabilities(peer: &Peer) -> (Option<Takes>, Option<Offers>, Option<Vec<Lenient<Codec>>>) {
        (sent(peer, "takes"), sent(peer, "offers"), sent(peer, "decodes"))
    }

    #[test]
    fn new_peer_reads_old() {
        let peer: Peer = across(&old_mac());
        assert_eq!((peer.name.as_str(), peer.build.as_str(), peer.host.as_str()), ("Remote Navision", "0.2.0", "mac"));
        assert!(peer.draws.dock && peer.draws.bar && peer.draws.windows);
        assert!(!peer.draws.apps && !peer.draws.layers && peer.draws.hints == HintKinds::NONE, "{:?}", peer.draws);
        assert_eq!(peer.hears, [Lenient::Known(crate::audio::PCM)]);
        assert_eq!(
            capabilities(&peer),
            (Some(Takes { packed: false, ..Takes::default() }), Some(Offers { desk_input: false }), Some(vec![])),
            "an older client takes nothing packed, is offered nothing, decodes no codec"
        );
        let peer: Peer = across(&old_server());
        assert_eq!(capabilities(&peer).1, Some(Offers { desk_input: false }), "an older server offers no desk input");
    }

    #[test]
    fn old_peer_reads_new() {
        let draws = Draws { dock: true, bar: true, windows: true, apps: true, layers: true, hints: HintKinds::NONE.with(HintKind::Press), ..Draws::default() };
        let new = new_mac(draws, Takes { packed: true, ..Takes::default() }, vec![Lenient::Known(Codec::Jpeg)]);
        let old: PeerBeforeApps = across(&new);
        assert_eq!(old, old_mac_as_0_3(), "an older server reads a newer client and skips what it does not know");
        let old: PeerBeforeApps = across(&new_server(Offers { desk_input: true }));
        assert_eq!(old.name, "nova-remoted", "an older client reads a newer server");
    }

    fn old_mac_as_0_3() -> PeerBeforeApps {
        PeerBeforeApps { build: "0.3.0".into(), ..old_mac() }
    }

    #[test]
    fn the_new_capabilities_cross_the_wire() {
        let draws = Draws { apps: true, layers: true, hints: HintKinds::NONE.with(HintKind::Scroll).with(HintKind::Turn), ..Draws::default() };
        let peer: Peer = across(&new_mac(draws, Takes { packed: true, ..Takes::default() }, vec![Lenient::Known(Codec::Jpeg)]));
        assert!(peer.draws.apps && peer.draws.layers, "{:?}", peer.draws);
        assert!(peer.draws.hints.has(HintKind::Scroll) && peer.draws.hints.has(HintKind::Turn), "{:?}", peer.draws.hints);
        assert!(!peer.draws.hints.has(HintKind::Press), "{:?}", peer.draws.hints);
        assert_eq!(capabilities(&peer), (Some(Takes { packed: true, ..Takes::default() }), Some(Offers { desk_input: false }), Some(vec![Lenient::Known(Codec::Jpeg)])));
        let server: Peer = across(&new_server(Offers { desk_input: true }));
        assert_eq!(capabilities(&server).1, Some(Offers { desk_input: true }));
    }

    #[test]
    fn a_codec_this_build_does_not_know_is_unknown_and_the_peer_still_reads() {
        #[derive(Serialize)]
        enum LaterCodec {
            Av1 { profile: u8 },
            Jpeg,
        }
        #[derive(Serialize)]
        struct LaterPeer {
            name: String,
            build: String,
            decodes: Vec<LaterCodec>,
        }
        let later = LaterPeer { name: "Remote Navision".into(), build: "0.9.0".into(), decodes: vec![LaterCodec::Av1 { profile: 0 }, LaterCodec::Jpeg] };
        let peer: Peer = across(&later);
        assert_eq!(peer.build, "0.9.0");
        assert_eq!(capabilities(&peer).2, Some(vec![Lenient::Unknown, Lenient::Known(Codec::Jpeg)]));
    }

    /// Every client (older; newer asking for nothing, for some, for all)
    /// with every server (older, newer): the handshake reads both ways and
    /// each side sees of the other exactly what it said.
    #[test]
    fn handshakes_of_old_and_new_builds_with_every_flag() {
        let auth = Auth::Token("t".into());
        const ALL_KINDS: [HintKind; 5] = [HintKind::Press, HintKind::Segment, HintKind::Scroll, HintKind::Turn, HintKind::Wave];
        let set = |kinds: &[HintKind]| kinds.iter().fold(HintKinds::NONE, |s, k| s.with(*k));
        let some_kinds = [HintKind::Press, HintKind::Scroll];
        // Every client, older or newer, asks for the parts an older server knows (dock, bar).
        let base = Draws { dock: true, bar: true, ..Draws::default() };
        let some = Draws { apps: true, hints: set(&some_kinds), ..base };
        let all = Draws { apps: true, layers: true, hints: set(&ALL_KINDS), ..base };
        type Says = (Draws, Takes, Vec<Lenient<Codec>>, &'static [HintKind]);
        let clients: [(&str, Option<Says>); 4] = [
            ("older client", None),
            ("newer client, nothing", Some((base, Takes::default(), vec![], &[]))),
            ("newer client, some", Some((some, Takes::default(), vec![Lenient::Known(Codec::Jpeg)], &[HintKind::Press, HintKind::Scroll]))),
            ("newer client, all", Some((all, Takes { packed: true, ..Takes::default() }, vec![Lenient::Known(Codec::Jpeg)], &ALL_KINDS))),
        ];
        for (who, client) in &clients {
            for server_is_new in [false, true] {
                let at = format!("{who} × {} server", if server_is_new { "newer" } else { "older" });
                // The client's hello, as the server reads it.
                let hello_bytes = match client {
                    None => wire::encode(&HelloOf { versions: (1, 1), auth: auth.clone(), client: old_mac(), screens: vec![] }).unwrap(),
                    Some((draws, takes, decodes, _)) => {
                        wire::encode(&HelloOf { versions: (1, 1), auth: auth.clone(), client: new_mac(*draws, *takes, decodes.clone()), screens: vec![] }).unwrap()
                    }
                };
                if server_is_new {
                    let hello: Hello = wire::decode(&hello_bytes).unwrap_or_else(|e| panic!("{at}: {e}"));
                    let (draws, takes, decodes, kinds) = client.clone().unwrap_or((Draws::default(), Takes::default(), vec![], &[]));
                    let seen = hello.client.draws;
                    assert_eq!((seen.apps, seen.layers), (draws.apps, draws.layers), "{at}");
                    for kind in ALL_KINDS {
                        assert_eq!(seen.hints.has(kind), kinds.contains(&kind), "{at}: {kind:?}");
                    }
                    assert_eq!(capabilities(&hello.client), (Some(takes), Some(Offers::default()), Some(decodes)), "{at}");
                } else {
                    let hello: HelloOf<PeerBeforeApps> = wire::decode(&hello_bytes).unwrap_or_else(|e| panic!("{at}: {e}"));
                    assert_eq!(hello.client.name, "Remote Navision", "{at}");
                    assert!(hello.client.draws.dock && hello.client.draws.bar, "{at}: the parts it knows");
                }
                // The server's welcome, as the client reads it.
                let welcome_bytes = if server_is_new {
                    wire::encode(&WelcomeOf { version: 1, session: "s".into(), ticket: "tk".into(), server: new_server(Offers { desk_input: true }) }).unwrap()
                } else {
                    wire::encode(&WelcomeOf { version: 1, session: "s".into(), ticket: "tk".into(), server: old_server() }).unwrap()
                };
                match client {
                    None => {
                        let welcome: WelcomeOf<PeerBeforeApps> = wire::decode(&welcome_bytes).unwrap_or_else(|e| panic!("{at}: {e}"));
                        assert_eq!(welcome.server.name, "nova-remoted", "{at}");
                    }
                    Some(_) => {
                        let welcome: Welcome = wire::decode(&welcome_bytes).unwrap_or_else(|e| panic!("{at}: {e}"));
                        assert_eq!(capabilities(&welcome.server).1, Some(Offers { desk_input: server_is_new }), "{at}: desk input only from a newer server");
                    }
                }
            }
        }
    }

    // T15b: a capability of its own for the parts of a blob too big for
    // one message (`crate::blob::Blob::Part`): a server sends parts only
    // to a client that says it joins them. Looked at on the wire, so that
    // these tests build before the field is added.

    use ciborium::Value;

    /// `Takes` of a build with the capability, as it goes on the wire.
    #[derive(Debug, Default, Serialize)]
    struct TakesWithParts {
        packed: bool,
        parts: bool,
    }

    /// `Takes` of the build before it: what an older server reads.
    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct TakesBefore {
        packed: bool,
    }

    /// `Peer` of a client that says what it takes, and nothing else of note.
    #[derive(Debug, Serialize)]
    struct PeerTaking {
        name: String,
        build: String,
        takes: TakesWithParts,
    }

    /// `key` of a map on the wire; `None` when it is not there.
    fn key_of(value: &Value, key: &str) -> Option<Value> {
        let Value::Map(fields) = value else { panic!("a map: {value:?}") };
        fields.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v.clone())
    }

    /// `takes` as this build sends it on: `(packed, parts)` as the wire has them.
    fn takes_on_the_wire(takes: &Takes) -> (Option<Value>, Option<Value>) {
        let value = Value::serialized(takes).unwrap();
        (key_of(&value, "packed"), key_of(&value, "parts"))
    }

    #[test]
    fn t15b_takes_has_a_capability_of_its_own_for_the_parts_of_a_blob() {
        for (packed, parts) in [(false, true), (true, true), (true, false), (false, false)] {
            let takes: Takes = across(&TakesWithParts { packed, parts });
            assert_eq!(
                takes_on_the_wire(&takes),
                (Some(Value::Bool(packed)), Some(Value::Bool(parts))),
                "Takes {{ packed: {packed}, parts: {parts} }}: Takes.parts (\"I join Blob::Part\") is its own flag, apart from packed, and goes on as it came"
            );
        }
        // In a hello: the server sees it among what the client takes.
        let peer: Peer = across(&PeerTaking { name: "Remote Navision".into(), build: "0.4.0".into(), takes: TakesWithParts { packed: false, parts: true } });
        let takes = sent::<Value>(&peer, "takes").expect("a peer sends what it takes");
        assert_eq!(key_of(&takes, "parts"), Some(Value::Bool(true)), "a client that joins parts says so in Peer.takes: {takes:?}");
        assert_eq!(key_of(&takes, "packed"), Some(Value::Bool(false)), "and it does not say it takes Packed: {takes:?}");
    }

    #[test]
    fn t15b_takes_of_the_build_before_and_of_this_one_read_each_other() {
        // A client of the build before: it joins no part.
        let new: Takes = across(&TakesBefore { packed: true });
        assert_eq!(takes_on_the_wire(&new), (Some(Value::Bool(true)), Some(Value::Bool(false))), "an older client takes packed and joins no part");
        let peer: Peer = across(&old_mac());
        assert_eq!(peer.takes, Takes::default(), "an older client says nothing of what it takes");
        assert_eq!(takes_on_the_wire(&peer.takes).1, Some(Value::Bool(false)), "and so joins no part");
        // A server of the build before: it skips the new flag.
        let old: TakesBefore = across(&TakesWithParts { packed: true, parts: true });
        assert_eq!(old, TakesBefore { packed: true }, "an older server sees what it knows and skips the rest");
        let old: PeerBeforeApps = across(&PeerTaking { name: "Remote Navision".into(), build: "0.4.0".into(), takes: TakesWithParts { packed: true, parts: true } });
        assert_eq!(old.name, "Remote Navision", "an older server reads a hello that joins parts");
        let old: TakesBefore = across(&Takes::default());
        assert_eq!(old, TakesBefore::default(), "an older server reads this build's Takes");
    }

    #[test]
    fn t15b_this_client_does_not_say_it_joins_the_parts_of_a_blob() {
        // The default Peer joins no parts: a client says it does on its
        // own (Remote Navision's hello is nova-remote-app `net::peer()`,
        // which joins them in `Bitmaps::part`), so that a client built on
        // the default is never sent a big blob in parts it cannot join.
        let (_, parts) = takes_on_the_wire(&Peer::default().takes);
        assert_eq!(parts, Some(Value::Bool(false)), "Takes.parts is on the wire and off in this build's hello: {parts:?}");
        assert_eq!(takes_on_the_wire(&Takes::default()).1, Some(Value::Bool(false)), "Takes::default() joins no part");
    }

    // Audit 06, item 14: the motion code each side was built with
    // (`Peer.motion`, `MOTION`). The same tree on both sides agrees; a
    // server updated past the Mac's build differs; an older peer says
    // nothing, which is neither.

    #[test]
    fn the_motion_print_is_a_hash_of_the_motion_code() {
        assert_eq!(MOTION.len(), 16, "16 hex digits: {MOTION:?}");
        assert!(MOTION.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "lowercase hex: {MOTION:?}");
        assert!(Peer::default().motion.is_empty(), "a Peer says no motion code unless its side sets it");
    }

    #[test]
    fn a_peer_built_from_the_same_motion_code_agrees() {
        let peer = Peer { motion: MOTION.into(), ..mac() };
        assert_eq!(peer.motion_code(), MotionCode::Same);
        let back: Peer = wire::decode(&wire::encode(&peer).unwrap()).unwrap();
        assert_eq!(back.motion, MOTION, "the print crosses the wire");
        assert_eq!(back.motion_code(), MotionCode::Same);
    }

    #[test]
    fn a_peer_built_from_other_motion_code_differs() {
        let peer = Peer { motion: "0123456789abcdef".into(), ..mac() };
        assert_ne!(peer.motion, MOTION);
        assert_eq!(peer.motion_code(), MotionCode::Other);
    }

    #[test]
    fn a_peer_of_an_older_build_says_nothing_of_its_motion_code() {
        // `OldPeer` has no `motion`: what a client before this one sends.
        let old = OldPeer { name: "Remote Navision".into(), build: "0.1.0".into(), os: "macos".into(), host: "mac".into(), draws: Draws::default() };
        let peer: Peer = wire::decode(&wire::encode(&old).unwrap()).unwrap();
        assert_eq!(peer.motion, "");
        assert_eq!(peer.motion_code(), MotionCode::Unsaid);
        // And an older build reads a peer that says it.
        let new = Peer { motion: MOTION.into(), ..mac() };
        let read: OldPeer = wire::decode(&wire::encode(&new).unwrap()).unwrap();
        assert_eq!(read.name, new.name);
    }

    #[test]
    fn the_same_motion_code_keeps_all_the_client_asks_for() {
        let peer = Peer { motion: MOTION.into(), draws: Draws::ALL, ..mac() };
        assert_eq!(peer.draws_to_leave(), Draws::ALL);
    }

    #[test]
    fn other_motion_code_leaves_the_client_only_what_does_not_move() {
        let peer = Peer { motion: "0123456789abcdef".into(), draws: Draws::ALL, ..mac() };
        let left = peer.draws_to_leave();
        assert_eq!(left, Draws::ALL.motionless(), "the server moves every part itself and sends it in frames");
        assert_eq!(left, Draws { apps: true, layers: true, drag: true, ..Draws::default() }, "what the client may still do itself: {left:?}");
        // Not more than the client asked for.
        let few = Peer { draws: Draws { dock: true, apps: true, ..Draws::default() }, ..peer };
        assert_eq!(few.draws_to_leave(), Draws { apps: true, ..Draws::default() });
    }

    #[test]
    fn a_client_that_says_no_motion_code_keeps_all_it_asks_for() {
        // Not to break a Mac not updated yet: the server only logs it.
        let peer = Peer { motion: String::new(), draws: Draws::ALL, ..mac() };
        assert_eq!(peer.motion_code(), MotionCode::Unsaid);
        assert_eq!(peer.draws_to_leave(), Draws::ALL);
    }

    // ---- У3a ----
    //
    // `Codec::H264`: the Mac says `decodes: [H264, Jpeg]`, best first. A
    // server before У3 knows only `Jpeg`; it reads the list as
    // `[Unknown, Jpeg]` and sends JPEG, and the handshake still reads.

    /// `Codec` of a build before У3.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum CodecBeforeH264 {
        Jpeg,
    }

    /// `Peer` of a build before У3 (the part that matters here).
    #[derive(Debug, Serialize, Deserialize)]
    struct PeerBeforeH264 {
        name: String,
        build: String,
        #[serde(default)]
        decodes: Vec<crate::scene::Lenient<CodecBeforeH264>>,
    }

    #[test]
    fn server_before_h264_reads_decodes_lenient() {
        use crate::scene::Lenient;
        let new = Peer { decodes: vec![Lenient::Known(Codec::H264), Lenient::Known(Codec::Jpeg)], ..mac() };
        let old: PeerBeforeH264 = wire::decode(&wire::encode(&new).unwrap()).expect("a server before У3 reads a client that decodes H.264");
        assert_eq!(old.name, "Remote Navision");
        assert_eq!(old.decodes, [Lenient::Unknown, Lenient::Known(CodecBeforeH264::Jpeg)], "H.264 is unknown to it, JPEG still known: it sends JPEG");

        // This build reads both, in the client's order.
        let back: Peer = wire::decode(&wire::encode(&new).unwrap()).unwrap();
        assert_eq!(back.decodes, [Lenient::Known(Codec::H264), Lenient::Known(Codec::Jpeg)]);
        // And a client that decodes only H.264 still reads to an older server, as nothing it knows.
        let only = Peer { decodes: vec![Lenient::Known(Codec::H264)], ..mac() };
        let old: PeerBeforeH264 = wire::decode(&wire::encode(&only).unwrap()).unwrap();
        assert_eq!(old.decodes, [Lenient::Unknown]);
    }
}
