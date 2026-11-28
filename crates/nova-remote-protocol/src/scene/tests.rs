// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::wire;
use nova_anim::RectF;
use nova_paint::{Icon, OrbView};
use nova_theme::Color;
use std::collections::HashMap;

fn pieces(prims: &[Prim]) -> Vec<Piece> {
    prims.iter().map(|p| Piece::of(p, &mut |b| BlobId::of(&b.rgba))).collect()
}

fn known(list: &[Lenient<Piece>]) -> Vec<Piece> {
    list.iter().map(|p| p.known().cloned().expect("all known")).collect()
}

/// `prims` sent whole and read back, pictures from `bitmaps`.
fn round_trip(prims: &[Prim], bitmaps: &[Bitmap]) -> Vec<Prim> {
    let bytes = wire::encode(&Delta::whole(&pieces(prims))).unwrap();
    let mut list = Vec::new();
    wire::decode::<Delta>(&bytes).unwrap().apply(&mut list).unwrap();
    let mut bitmaps: HashMap<BlobId, Bitmap> = bitmaps.iter().map(|b| (BlobId::of(&b.rgba), b.clone())).collect();
    list.iter().filter_map(|p| p.known()?.prim(&mut |r| bitmaps.get_mut(&r.blob).cloned())).collect()
}

#[test]
fn every_kind_of_prim_comes_back_the_same() {
    let bitmap = Bitmap::new(2, 1, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    let prims = vec![
        Prim::Content { window: WindowId(7) },
        Prim::Bitmap { rect: RectF::new(1.0, 2.0, 3.0, 4.0), bitmap: bitmap.clone(), src: Some(RectF::new(0.0, 0.0, 1.0, 1.0)) },
        Prim::Orb { rect: RectF::new(0.0, 0.0, 40.0, 40.0), view: OrbView::default() },
        Prim::Layers(LayerSlot::Top),
        Prim::Opacity(0.5),
        Prim::TextEffect { blur: 9.0 },
        Prim::TextEffect { blur: 0.0 },
        Prim::Clip(None),
        Prim::Icon { rect: RectF::new(0.0, 0.0, 16.0, 16.0), icon: Icon::Battery(40), color: Color::TRANSPARENT },
    ];
    assert_eq!(round_trip(&prims, &[bitmap]), prims);
}

#[test]
fn a_bitmap_that_has_not_arrived_is_left_out_until_it_has() {
    let bitmap = Bitmap::new(1, 1, vec![0; 4]);
    let piece = Piece::of(&Prim::Bitmap { rect: RectF::default(), bitmap, src: None }, &mut |b| BlobId::of(&b.rgba));
    assert_eq!(piece.prim(&mut |_| None), None);
}

#[test]
fn deltas_rebuild_any_list() {
    let p = |i: u32| Piece::Prim(Prim::Opacity(i as f32));
    let cases: [(&[u32], &[u32]); 8] = [
        (&[], &[1, 2]),
        (&[1, 2], &[]),
        (&[1, 2, 3], &[1, 2, 3]),
        (&[1, 2, 3], &[1, 9, 3]),
        (&[1, 2, 3], &[1, 3]),
        (&[1, 3], &[1, 2, 3]),
        (&[1, 1, 1], &[1, 1]),
        (&[5, 1, 2], &[1, 2, 6]),
    ];
    for (old, new) in cases {
        let old: Vec<Piece> = old.iter().copied().map(p).collect();
        let new: Vec<Piece> = new.iter().copied().map(p).collect();
        let delta = diff(&old, &new);
        assert!(delta.front as usize + delta.back as usize <= old.len().min(new.len()));
        let mut list = old.iter().cloned().map(Lenient::Known).collect();
        delta.apply(&mut list).unwrap();
        assert_eq!(known(&list), new, "{old:?} → {new:?}");
    }
}

#[test]
fn a_delta_for_another_list_is_refused() {
    let delta = Delta { front: 2, back: 2, middle: vec![] };
    let mut list = vec![Lenient::Known(Piece::Prim(Prim::Opacity(1.0))); 3];
    assert_eq!(delta.apply(&mut list), Err(Mismatch { front: 2, back: 2, len: 3 }));
    let delta = Delta { front: u32::MAX, back: u32::MAX, middle: vec![] };
    assert!(delta.apply(&mut list).is_err(), "no overflow");
    assert_eq!(list.len(), 3, "left as it was");
}

#[test]
fn a_piece_of_a_newer_kind_keeps_its_place() {
    #[derive(Serialize)]
    enum NewerPrim {
        Opacity(f32),
        Sparkle { amount: f32 },
    }
    #[derive(Serialize)]
    enum NewerPiece {
        Prim(NewerPrim),
    }
    #[derive(Serialize)]
    struct NewerDelta {
        front: u32,
        back: u32,
        middle: Vec<NewerPiece>,
    }
    let middle = vec![
        NewerPiece::Prim(NewerPrim::Opacity(1.0)),
        NewerPiece::Prim(NewerPrim::Sparkle { amount: 2.0 }),
        NewerPiece::Prim(NewerPrim::Opacity(0.5)),
    ];
    let delta: Delta = wire::decode(&wire::encode(&NewerDelta { front: 0, back: 0, middle }).unwrap()).unwrap();
    let o = |a: f32| Lenient::Known(Piece::Prim(Prim::Opacity(a)));
    assert_eq!(delta.middle, [o(1.0), Lenient::Unknown, o(0.5)]);
    // The next frame changes the last piece: the unknown one keeps the count right.
    let mut list = Vec::new();
    delta.apply(&mut list).unwrap();
    Delta { front: 2, back: 0, middle: vec![o(0.25)] }.apply(&mut list).unwrap();
    assert_eq!(list[2], o(0.25));
}

#[test]
fn model_feedback_crosses_the_wire() {
    for msg in [ToServer::Shown { screen: "a".into(), serial: 3 }, ToServer::Resync { screen: "a".into() }] {
        assert_eq!(wire::decode::<ToServer>(&wire::encode(&msg).unwrap()).unwrap(), msg);
    }
}

/// A frame as a side from before frame generations (`epoch`) has it: the
/// same fields, no `epoch`.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct OldFrame {
    screen: String,
    serial: u64,
    size: (f32, f32),
    wall: Option<Wall>,
    prims: Delta,
    #[serde(default)]
    places: Vec<Place>,
    #[serde(default)]
    layers: Vec<LayerPlace>,
    #[serde(default)]
    cursor: Option<Cursor>,
    #[serde(default)]
    dock: Option<local::Dock>,
    #[serde(default)]
    look: Option<Box<local::Look>>,
    #[serde(default)]
    moving: Option<local::Moving>,
    #[serde(default)]
    slots: Vec<local::Slot>,
    #[serde(default)]
    models: Vec<local::Model>,
    #[serde(default)]
    reveal: Option<local::RevealModel>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum OldToClient {
    Frame(OldFrame),
}

fn epoch_frame(epoch: u64) -> Frame {
    let o = |a: f32| Piece::Prim(Prim::Opacity(a));
    Frame {
        screen: "built-in".into(),
        serial: 12,
        epoch,
        size: (1440.0, 900.0),
        wall: None,
        prims: Delta { front: 1, back: 2, middle: vec![Lenient::Known(o(0.5))] },
        places: vec![],
        layers: vec![],
        cursor: Some(Cursor::Named("text".into())),
        dock: None,
        look: None,
        moving: None,
        slots: vec![],
        models: vec![],
        reveal: None,
        agent_pointer: None,
    }
}

#[test]
fn a_frame_keeps_its_epoch_on_the_wire() {
    for epoch in [1, 7, u64::MAX] {
        let msg = ToClient::Frame(epoch_frame(epoch));
        let back = wire::decode::<ToClient>(&wire::encode(&msg).unwrap()).unwrap();
        assert_eq!(back, msg, "epoch {epoch}");
    }
}

#[test]
fn an_old_client_reads_a_frame_with_an_epoch() {
    let bytes = wire::encode(&ToClient::Frame(epoch_frame(9))).unwrap();
    let OldToClient::Frame(old) = wire::decode::<OldToClient>(&bytes).expect("an old client skips the epoch it does not know");
    assert_eq!((old.screen.as_str(), old.serial, old.size), ("built-in", 12, (1440.0, 900.0)));
    assert_eq!(old.prims, epoch_frame(9).prims, "the delta reads as before");
    assert_eq!(old.cursor, Some(Cursor::Named("text".into())));
}

#[test]
fn a_new_client_reads_a_frame_without_an_epoch() {
    let new = epoch_frame(0);
    let old = OldToClient::Frame(OldFrame {
        screen: new.screen.clone(),
        serial: new.serial,
        size: new.size,
        wall: None,
        prims: new.prims.clone(),
        places: vec![],
        layers: vec![],
        cursor: new.cursor.clone(),
        dock: None,
        look: None,
        moving: None,
        slots: vec![],
        models: vec![],
        reveal: None,
    });
    let read = wire::decode::<ToClient>(&wire::encode(&old).unwrap());
    let ToClient::Frame(frame) = read.expect("a frame from an old server, with no epoch, still reads") else { panic!("a frame") };
    assert_eq!(frame.epoch, 0, "no epoch reads as 0: the server does not count generations");
    assert_eq!(frame, new);
}

/// The real shell, laid out by `nova_shell_ui` as a local NovaOS does it.
/// That crate builds only on Linux (it brings the session's own crates),
/// so the Mac's CI checks the wire with the pieces above and the server's
/// Linux CI with the real scene.
#[cfg(target_os = "linux")]
mod shell {
    use super::*;
    use nova_paint::TextStyle;
    use nova_shell_ui::{Measure, ShellInput};
    use nova_theme::{Mode, Theme};

    struct Mono;

    impl Measure for Mono {
        fn text_width(&mut self, text: &str, style: &TextStyle) -> f32 {
            text.chars().count() as f32 * style.size * 0.55
        }
    }

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../../design/tokens.json")).unwrap()
    }

    /// The top bar and the dock of a 1920×1080 screen, as a local NovaOS lays
    /// them out.
    fn shell(theme: &Theme, clock: &str) -> Vec<Prim> {
        let mut input = ShellInput::bare((1920.0, 1080.0), RectF::new(0.0, 0.0, 1920.0, 1080.0), theme, Mode::Light, false);
        input.dock = true;
        input.workspaces = 3;
        input.clock = clock;
        input.date = "вс, 1 нояб.";
        input.layout = "RU";
        nova_shell_ui::build(&input, &mut Mono).prims
    }

    #[test]
    fn the_real_shell_comes_back_the_same() {
        let prims = shell(&theme(), "04:20");
        assert!(prims.len() > 20, "a real bar and dock: {}", prims.len());
        assert_eq!(round_trip(&prims, &[]), prims);
    }

    #[test]
    fn a_frame_sends_only_what_changed() {
        let theme = theme();
        let first = pieces(&shell(&theme, "04:20"));
        let next = pieces(&shell(&theme, "04:21"));
        let delta = diff(&first, &next);
        assert!(delta.middle.len() <= 2, "the clock's text, not the bar: {:?}", delta.middle);
        let whole = wire::encode(&Delta::whole(&next)).unwrap().len();
        let changed = wire::encode(&delta).unwrap().len();
        assert!(changed * 20 < whole, "{changed} bytes of {whole}");

        let mut list: Vec<Lenient<Piece>> = first.iter().cloned().map(Lenient::Known).collect();
        delta.apply(&mut list).unwrap();
        assert_eq!(known(&list), next);
    }


    #[test]
    fn a_whole_shell_frame_is_modest() {
        let theme = theme();
        let frame = ToClient::Frame(Frame {
            screen: "built-in".into(),
            serial: 1,
            epoch: 1,
            size: (1920.0, 1080.0),
            wall: None,
            prims: Delta::whole(&pieces(&shell(&theme, "04:20"))),
            places: vec![],
            layers: vec![],
            cursor: Some(Cursor::Named("default".into())),
            dock: None,
            look: None,
            moving: None,
            slots: vec![],
            models: vec![],
            reveal: None,
            agent_pointer: None,
        });
        let bytes = wire::frame(&frame).unwrap();
        let packed = zstd::encode_all(&bytes[..], 3).unwrap();
        eprintln!("a whole bar-and-dock frame: {} bytes, {} with zstd", bytes.len(), packed.len());
        assert!(bytes.len() < 64 << 10, "{} bytes", bytes.len());
        assert!(packed.len() < 8 << 10, "{} bytes packed", packed.len());
    }
}

/// T15: what a screen's frame carries of part B (the wallpaper's change,
/// the agent's pointer) and the model stream packed with zstd. Looked at
/// on the wire (`ciborium::Value`), so that these build before and after
/// the fields and the variant are added.
mod b_wire {
    use super::*;
    use ciborium::Value;
    use nova_theme::WallStyle;

    fn field(value: &Value, key: &str) -> Option<Value> {
        let Value::Map(fields) = value else { panic!("a map: {value:?}") };
        fields.iter().find(|(k, _)| k.as_text() == Some(key)).map(|(_, v)| v.clone())
    }

    /// Absent, or the default an older sender means.
    fn none_or(value: Option<Value>, default: Value) -> bool {
        value.is_none_or(|v| v == default)
    }

    fn satin(base: u32) -> WallpaperLook {
        WallpaperLook::new(WallStyle::Satin, Color::hex(base), &[Color::hex(0x202040); 3], true)
    }

    /// `Wall` as it was before T15.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct WallBefore {
        look: WallpaperLook,
        phase: f32,
        #[serde(default)]
        dust: bool,
        #[serde(default)]
        time: f32,
        #[serde(default)]
        runs: Runs,
    }

    /// `Wall` of a build that tells a wallpaper's change.
    #[derive(Serialize)]
    struct WallWithChange {
        #[serde(flatten)]
        wall: WallBefore,
        change: u64,
        before: Option<WallpaperLook>,
    }

    fn wall_before() -> WallBefore {
        WallBefore { look: satin(0x101020), phase: 1.5, dust: true, time: 10.0, runs: Runs { twinkle: true, drift: false } }
    }

    #[test]
    fn the_wall_tells_its_change_and_the_look_before_it() {
        let old_look = satin(0x302010);
        let bytes = wire::encode(&WallWithChange { wall: wall_before(), change: 7, before: Some(old_look) }).unwrap();
        let wall: Wall = wire::decode(&bytes).expect("a wall with its change reads");
        let back = Value::serialized(&wall).unwrap();
        assert_eq!(field(&back, "change"), Some(Value::Integer(7.into())), "Wall.change: u64, one more per change");
        assert_eq!(field(&back, "before"), Some(Value::serialized(&old_look).unwrap()), "Wall.before: Option<WallpaperLook>, what it dissolves from");
        let old: WallBefore = wire::decode(&bytes).expect("an older client skips the change");
        assert_eq!(old, wall_before());
        let from_old: Wall = wire::decode(&wire::encode(&wall_before()).unwrap()).expect("a wall of an older server reads");
        let back = Value::serialized(&from_old).unwrap();
        assert!(none_or(field(&back, "change"), Value::Integer(0.into())), "no change told: {:?}", field(&back, "change"));
        assert!(none_or(field(&back, "before"), Value::Null), "nothing to dissolve from: {:?}", field(&back, "before"));
        assert_eq!(wire::decode::<WallBefore>(&wire::encode(&from_old).unwrap()).unwrap(), wall_before(), "the same wall");
    }

    // T51: the change's time goes with it (motion time), so a client that
    // comes in the middle of a dissolve goes on from where the server is.

    /// `Wall` of a build that tells how long ago its change began.
    #[derive(Serialize)]
    struct WallWithAgo {
        #[serde(flatten)]
        wall: WallBefore,
        change: u64,
        before: Option<WallpaperLook>,
        ago_ms: u32,
    }

    #[test]
    fn the_wall_tells_how_long_ago_its_change_began() {
        let bytes = wire::encode(&WallWithAgo { wall: wall_before(), change: 3, before: Some(satin(0x302010)), ago_ms: 120 }).unwrap();
        let wall: Wall = wire::decode(&bytes).expect("a wall with its change's time reads");
        let back = Value::serialized(&wall).unwrap();
        assert_eq!(field(&back, "ago_ms"), Some(Value::Integer(120.into())), "Wall.ago_ms: u32, how long ago the change began when sent");
        assert_eq!(wire::decode::<WallBefore>(&bytes).expect("an older client skips it"), wall_before());
        let from_old: Wall = wire::decode(&wire::encode(&wall_before()).unwrap()).expect("a wall of an older server reads");
        let back = Value::serialized(&from_old).unwrap();
        assert!(none_or(field(&back, "ago_ms"), Value::Integer(0.into())), "no time told: {:?}", field(&back, "ago_ms"));
    }

    /// The least of a frame, as every build sends it.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct FrameLeast {
        screen: String,
        serial: u64,
        size: (f32, f32),
        wall: Option<Wall>,
        prims: Delta,
    }

    /// The agent's pointer on the wire: where it is, the event by its
    /// number, how long ago it began and how long it has left when sent.
    #[derive(Clone, Debug, Serialize)]
    struct AgentPointerB {
        pos: (f32, f32),
        event: u32,
        ago_ms: u32,
        left_ms: u32,
    }

    #[derive(Serialize)]
    struct FrameWithPointer {
        #[serde(flatten)]
        least: FrameLeast,
        agent_pointer: Option<AgentPointerB>,
    }

    fn least() -> FrameLeast {
        FrameLeast { screen: "built-in".into(), serial: 3, size: (1280.0, 800.0), wall: None, prims: Delta { front: 0, back: 0, middle: vec![] } }
    }

    #[test]
    fn a_frame_carries_the_agents_pointer() {
        let pointer = AgentPointerB { pos: (640.5, 400.0), event: 12, ago_ms: 0, left_ms: 1_000 };
        let bytes = wire::encode(&FrameWithPointer { least: least(), agent_pointer: Some(pointer.clone()) }).unwrap();
        let frame: Frame = wire::decode(&bytes).expect("a frame with the agent's pointer reads");
        assert_eq!(
            field(&Value::serialized(&frame).unwrap(), "agent_pointer"),
            Some(Value::serialized(&pointer).unwrap()),
            "Frame.agent_pointer: Option<AgentPointer {{ pos: (f32, f32), event: u32, ago_ms: u32, left_ms: u32 }}>"
        );
        let old: FrameLeast = wire::decode(&bytes).expect("an older client skips the pointer");
        assert_eq!(old, least());
        let from_old: Frame = wire::decode(&wire::encode(&least()).unwrap()).expect("a frame of an older server reads");
        let pointer = field(&Value::serialized(&from_old).unwrap(), "agent_pointer");
        assert!(matches!(pointer, None | Some(Value::Null)), "an older server's frame has no agent's pointer: {pointer:?}");
    }

    /// The model stream packed (`takes.packed`): one message of zstd bytes.
    #[derive(Serialize)]
    enum Packed {
        Packed(#[serde(with = "serde_bytes")] Vec<u8>),
    }

    #[test]
    fn a_packed_model_message_goes_as_a_byte_string() {
        // What zstd made of a frame: bytes, whatever they are.
        let packed: Vec<u8> = (0..1000_u32).map(|i| (i * 7 % 251) as u8).collect();
        let bytes = wire::encode(&Packed::Packed(packed.clone())).unwrap();
        let msg: ToClient = wire::decode(&bytes).expect("this build has scene::ToClient::Packed(bytes)");
        assert_eq!(wire::encode(&msg).unwrap(), bytes, "goes on as it came, a byte string");
        assert!(bytes.len() < packed.len() + 16, "bytes are not an array of numbers: {} for {}", bytes.len(), packed.len());
        // Not a lenient list: a client of the build before it cannot read
        // the message at all, so the server packs only for `takes.packed`.
        assert!(wire::decode::<OldToClient>(&bytes).is_err(), "an older client cannot read Packed");
        let frame = ToClient::Frame(wire::decode(&wire::encode(&least()).unwrap()).unwrap());
        assert!(wire::decode::<OldToClient>(&wire::encode(&frame).unwrap()).is_ok(), "and reads a frame as before");
    }
}
