// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The windows, drawn by the client: the server says where each window is
//! at rest and what its frame shows ([`RestWindow`]), and which motions
//! started lately ([`WinStart`]); the client poses each window on its own
//! clock with the compositor's own motion (`nova_shell_live::windows`: a
//! window growing in, a closed one fading out, tiles gliding, a window
//! morphing to a new size, a frame lighting up by focus) and lays the
//! frames out with the shell's own code (`nova_shell_ui::build_windows`).
//! The pixels of each window go where its pose puts them: the client
//! places them itself ([`SurfaceAt`]), in place of the frame's places.

use crate::surface::SurfaceId;
use nova_anim::RectF;
use nova_core::WindowId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowsModel {
    /// The part of the screen the shell is laid out in (logical points of the screen).
    pub zone: RectF,
    /// The windows bottom to top, at rest.
    pub windows: Vec<RestWindow>,
    /// The motions that started lately, oldest first, each by its serial
    /// (they only grow): the client starts those it has not yet. One a
    /// newer server knows and this build does not is left out, not the model.
    #[serde(default, deserialize_with = "known_starts")]
    pub starts: Vec<(u64, WinStart)>,
    /// An agent works: the light runs round the windows that wear it
    /// ([`RestWindow::spark`]), on the client's clock.
    #[serde(default)]
    pub spark: bool,
    /// The screen's desktops, for the client to slide between them.
    #[serde(default)]
    pub desks: Desks,
}

/// The starts of a model this build knows, each by its serial.
fn known_starts<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<(u64, WinStart)>, D::Error> {
    let all: Vec<(u64, ciborium::Value)> = Deserialize::deserialize(d)?;
    Ok(all.into_iter().filter_map(|(n, start)| Some((n, start.deserialized().ok()?))).collect())
}

/// The desktops of a screen: which one [`WindowsModel::windows`] are on,
/// how many there are, and the windows of the others at rest, bottom to
/// top, as their desktop would show them: a switch slides them by on the
/// client ([`WinStart::Desk`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Desks {
    pub shown: usize,
    /// None: an older server, whose desktops slide as frames.
    pub count: usize,
    /// Each other desktop with windows, by its place.
    pub others: Vec<(usize, Vec<RestWindow>)>,
    /// How a switch of these desktops looks (the setting), for a strip
    /// the client's own swipe sends before any [`WinStart::Desk`] told
    /// it; none from an older server.
    #[serde(default)]
    pub look: Option<DeskLook>,
}

/// A window where it rests, as the shell's frame shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RestWindow {
    pub id: WindowId,
    /// Its frame at rest (logical points of the screen).
    pub frame: RectF,
    pub title: String,
    pub app_id: String,
    pub focused: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// NovaOS draws its frame.
    pub decorated: bool,
    /// The app draws the title strip as its toolbar: how tall.
    pub strip: Option<f32>,
    /// It shows through its glass.
    pub clear: bool,
    pub shadow: bool,
    /// Where the pointer reaches it (its frame, or an app's own frame less its shadow).
    pub input: RectF,
    pub dialog: bool,
    /// How a dialog is drawn as it grows in: its size about its middle
    /// and how opaque (1 for a window); the server moves these.
    pub scale: f32,
    pub alpha: f32,
    /// How far a dialog over it dims it.
    pub shade: f32,
    /// Its tabs, if it has them: each window's id and title.
    pub tabs: Vec<(WindowId, String)>,
    /// Where its content starts in its frame, from the frame's corner.
    pub content: (f32, f32),
    /// Its surfaces, bottom to top.
    pub surfaces: Vec<SurfaceAt>,
    /// It wears the light while an agent works (the Помощник's window).
    #[serde(default)]
    pub spark: bool,
    /// A dialog's window, and whether the dialog darkens it: the client
    /// grows the dialog in and dims the window under it itself.
    #[serde(default)]
    pub parent: Option<WindowId>,
    #[serde(default)]
    pub modal: bool,
}

/// A surface of a window, from where the window's content starts, at
/// rest: the window's pose scales it about that.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfaceAt {
    pub surface: SurfaceId,
    pub at: (f32, f32),
    pub size: (f32, f32),
    /// The window's own surface: its corners are cut round to the frame's.
    pub root: bool,
}

/// A motion that started on the server, as the client starts the same
/// (`nova_shell_live::windows::Start`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum WinStart {
    /// The window showed its first content, where someone sees it or not;
    /// `from`, out of its Dock icon: the size it starts at and how far its
    /// middle is off its frame's, x and y (none from an older server).
    Mapped {
        id: WindowId,
        shown: bool,
        #[serde(default)]
        from: Option<(f32, f32, f32)>,
    },
    /// The window went.
    Closed(WindowId),
    /// The window morphs from where it was drawn to its new frame.
    Morph { id: WindowId, from: RectF, to: RectF },
    /// A layout moved windows: each glides from its frame before.
    Relaid { before: Vec<(WindowId, RectF)> },
    /// Tab `to` joined behind `from`, the tab shown: its drop flies.
    TabDrop { from: WindowId, to: WindowId },
    /// The new tab is shown: its terminal drew under its drop.
    TabShown(WindowId),
    /// The screen went from desktop `from` to `to`: its strip heads there,
    /// drawn as `look` draws it.
    Desk { from: usize, to: usize, look: DeskLook },
    /// The screen was asked for a desktop past its end at `at`: its strip
    /// gives `toward_right` (or left) and comes back.
    DeskBump { at: usize, toward_right: bool },
    /// The window went into its Dock icon at `icon` (logical points of the screen).
    Minimized { id: WindowId, icon: RectF },
    /// The window came back out of its Dock icon at `icon`.
    Restored { id: WindowId, icon: RectF },
    /// A new tab's screen opens as a circle: the event by its number and
    /// how long ago it started when sent.
    TabReveal { id: WindowId, event: u32, ago_ms: u32 },
}

/// How desktops look on their way from one to the next (Settings →
/// «Смена стола», `nova_shell_live::desks::Look`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeskLook {
    Slide,
    Depth,
    Overview,
    Melt,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::local::{Draws, Model, Part};
    use crate::wire;

    #[test]
    fn the_windows_go_as_their_model() {
        let window = RestWindow {
            id: WindowId(3),
            frame: RectF::new(100.0, 80.0, 800.0, 600.0),
            title: "Терминал".into(),
            app_id: "foot".into(),
            focused: true,
            maximized: false,
            fullscreen: false,
            decorated: true,
            strip: None,
            clear: false,
            shadow: true,
            input: RectF::new(100.0, 80.0, 800.0, 600.0),
            dialog: false,
            scale: 1.0,
            alpha: 1.0,
            shade: 0.0,
            tabs: vec![],
            content: (0.0, 44.0),
            surfaces: vec![SurfaceAt { surface: SurfaceId(3), at: (0.0, 0.0), size: (800.0, 556.0), root: true }],
            spark: true,
            parent: None,
            modal: false,
        };
        let starts = vec![(7, WinStart::Mapped { id: WindowId(3), shown: true, from: Some((0.1, -20.0, 300.0)) }), (8, WinStart::Relaid { before: vec![(WindowId(3), window.frame)] })];
        let starts = [starts, vec![(9, WinStart::Desk { from: 0, to: 1, look: DeskLook::Depth })]].concat();
        let desks = Desks { shown: 1, count: 3, others: vec![(0, vec![window.clone()])], look: None };
        let model = Model::Windows(Box::new(WindowsModel { zone: RectF::new(0.0, 32.0, 1280.0, 768.0), windows: vec![window], starts, spark: true, desks }));
        assert_eq!(model.part(), Part::Windows);
        assert_eq!(wire::decode::<Model>(&wire::encode(&model).unwrap()).unwrap(), model);
        assert!(Draws::ALL.asks(Part::Windows) && !Draws::default().asks(Part::Windows));
    }

    #[test]
    fn a_start_this_build_does_not_know_is_left_out_not_the_model() {
        use ciborium::Value;
        let model = WindowsModel { zone: RectF::new(0.0, 0.0, 800.0, 600.0), windows: vec![], starts: vec![(5, WinStart::Closed(WindowId(2)))], spark: false, desks: Desks::default() };
        let mut value = Value::serialized(&model).unwrap();
        let Value::Map(fields) = &mut value else { panic!("a map") };
        let (_, Value::Array(starts)) = fields.iter_mut().find(|(k, _)| k.as_text() == Some("starts")).unwrap() else { panic!("an array") };
        let future = Value::Map(vec![(Value::Text("Later".into()), Value::Integer(1.into()))]);
        starts.insert(0, Value::Array(vec![Value::Integer(4.into()), future]));
        let back: WindowsModel = wire::decode(&wire::encode(&value).unwrap()).unwrap();
        assert_eq!(back.starts, vec![(5, WinStart::Closed(WindowId(2)))]);
    }

    // T15: the starts of part B (a window minimized into its Dock icon and
    // back, a new tab's screen opening as a circle). Looked at on the wire,
    // so that these tests build before and after the variants are added.

    use ciborium::Value;

    /// The starts of part B as the wire has them: times as the event's
    /// number and how long ago it started when sent, no moment of the
    /// server's clock.
    #[derive(Debug, Serialize)]
    enum StartB {
        Minimized { id: WindowId, icon: RectF },
        Restored { id: WindowId, icon: RectF },
        TabReveal { id: WindowId, event: u32, ago_ms: u32 },
    }

    fn starts_b() -> Vec<StartB> {
        let icon = RectF::new(600.0, 740.0, 48.0, 48.0);
        vec![
            StartB::Minimized { id: WindowId(2), icon },
            StartB::Restored { id: WindowId(2), icon },
            StartB::TabReveal { id: WindowId(3), event: 7, ago_ms: 16 },
        ]
    }

    /// `WinStart` as it was before T15: what an older client reads.
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum WinStartBefore {
        Mapped {
            id: WindowId,
            shown: bool,
            #[serde(default)]
            from: Option<(f32, f32, f32)>,
        },
        Closed(WindowId),
        Morph { id: WindowId, from: RectF, to: RectF },
        Relaid { before: Vec<(WindowId, RectF)> },
        TabDrop { from: WindowId, to: WindowId },
        TabShown(WindowId),
        Desk { from: usize, to: usize, look: DeskLook },
        DeskBump { at: usize, toward_right: bool },
    }

    #[test]
    fn the_new_starts_cross_the_wire_in_a_model() {
        let starts = vec![(9, WinStart::Closed(WindowId(4)))];
        let model = WindowsModel { zone: RectF::new(0.0, 0.0, 800.0, 600.0), windows: vec![], starts, spark: false, desks: Desks::default() };
        let mut value = Value::serialized(&model).unwrap();
        let Value::Map(fields) = &mut value else { panic!("a map") };
        let (_, Value::Array(starts)) = fields.iter_mut().find(|(k, _)| k.as_text() == Some("starts")).unwrap() else { panic!("an array") };
        let sent: Vec<Value> = starts_b().iter().map(|s| Value::serialized(s).unwrap()).collect();
        for (n, start) in sent.iter().enumerate() {
            starts.insert(n, Value::Array(vec![Value::Integer((n as u64 + 6).into()), start.clone()]));
        }
        let back: WindowsModel = wire::decode(&wire::encode(&value).unwrap()).unwrap();
        let serials: Vec<u64> = back.starts.iter().map(|(n, _)| *n).collect();
        assert_eq!(serials, [6, 7, 8, 9], "WinStart::{{Minimized, Restored, TabReveal}} read, none left out: {:?}", back.starts);
        for ((_, start), want) in back.starts.iter().zip(&sent) {
            assert_eq!(&Value::serialized(start).unwrap(), want, "goes on as it came: {start:?}");
        }
    }

    #[test]
    fn an_older_client_cannot_read_the_new_starts_and_reads_the_old_ones_as_before() {
        // An older client's `known_starts` leaves out what its WinStart
        // cannot read: the model still reads, the window goes and comes as
        // before. That holds only while the old starts keep their shape.
        for start in starts_b() {
            let bytes = wire::encode(&start).unwrap();
            assert!(wire::decode::<WinStartBefore>(&bytes).is_err(), "{start:?} is new to an older client");
        }
        let r = RectF::new(1.0, 2.0, 3.0, 4.0);
        let old = [
            WinStart::Mapped { id: WindowId(1), shown: true, from: Some((0.1, 2.0, 3.0)) },
            WinStart::Closed(WindowId(1)),
            WinStart::Morph { id: WindowId(1), from: r, to: r },
            WinStart::Relaid { before: vec![(WindowId(1), r)] },
            WinStart::TabDrop { from: WindowId(1), to: WindowId(2) },
            WinStart::TabShown(WindowId(2)),
            WinStart::Desk { from: 0, to: 1, look: DeskLook::Melt },
            WinStart::DeskBump { at: 2, toward_right: true },
        ];
        for start in old {
            let bytes = wire::encode(&start).unwrap();
            let read: WinStartBefore = wire::decode(&bytes).unwrap_or_else(|e| panic!("an older client reads {start:?}: {e}"));
            assert_eq!(wire::encode(&read).unwrap(), bytes, "{start:?} keeps its shape");
        }
    }

    // T32b: the screen's desktops say how a switch of theirs looks, so
    // that the client's strip takes the look's spring and pose from the
    // session's first swipe, before any `WinStart::Desk` told it. Looked
    // at on the wire, so that these tests build before and after the
    // field is added.

    /// A model on desktop 1 of 4 as the wire has it, its `Desks` saying
    /// `look` (none: as a server before T32b sends it).
    fn desks_saying(look: Option<DeskLook>) -> Value {
        let desks = Desks { shown: 1, count: 4, ..Default::default() };
        let model = WindowsModel { zone: RectF::new(0.0, 32.0, 1280.0, 768.0), windows: vec![], starts: vec![], spark: false, desks };
        let mut value = Value::serialized(&model).unwrap();
        if let Some(look) = look {
            let Value::Map(fields) = &mut value else { panic!("a map") };
            let (_, Value::Map(desks)) = fields.iter_mut().find(|(k, _)| k.as_text() == Some("desks")).unwrap() else { panic!("the desks, a map") };
            // In place of the field's own (none), once there is one.
            desks.retain(|(k, _)| k.as_text() != Some("look"));
            desks.push((Value::Text("look".into()), Value::serialized(&look).unwrap()));
        }
        value
    }

    /// The `look` of the `Desks` in `value`, if they say one.
    fn look_in(value: &Value) -> Option<Value> {
        let Value::Map(fields) = value else { panic!("a map") };
        let (_, Value::Map(desks)) = fields.iter().find(|(k, _)| k.as_text() == Some("desks"))? else { panic!("the desks, a map") };
        desks.iter().find(|(k, _)| k.as_text() == Some("look")).map(|(_, v)| v.clone()).filter(|v| !v.is_null())
    }

    #[test]
    fn t32b_the_desktops_carry_the_look_of_their_switch() {
        for look in [DeskLook::Slide, DeskLook::Depth, DeskLook::Overview, DeskLook::Melt] {
            let sent = desks_saying(Some(look));
            let back: WindowsModel = wire::decode(&wire::encode(&sent).unwrap()).unwrap();
            assert_eq!((back.desks.shown, back.desks.count), (1, 4));
            let again = Value::serialized(&back).unwrap();
            assert_eq!(look_in(&again), Some(Value::serialized(&look).unwrap()), "the desks keep the look {look:?} across the wire: {:?}", back.desks);
        }
    }

    /// The desks as they were before T32b: what an older client reads.
    #[derive(Debug, Deserialize)]
    struct DesksBefore {
        shown: usize,
        count: usize,
        others: Vec<(usize, Vec<RestWindow>)>,
    }

    #[test]
    fn t32b_old_and_new_desks_read_each_other() {
        // A server before T32b: its desks read, with the same desktops.
        let back: WindowsModel = wire::decode(&wire::encode(&desks_saying(None)).unwrap()).unwrap();
        assert_eq!((back.desks.shown, back.desks.count, back.desks.others.len()), (1, 4, 0));
        // An older client reads the new desks, the look left out.
        let Value::Map(fields) = desks_saying(Some(DeskLook::Overview)) else { panic!("a map") };
        let (_, desks) = fields.into_iter().find(|(k, _)| k.as_text() == Some("desks")).unwrap();
        let old: DesksBefore = wire::decode(&wire::encode(&desks).unwrap()).unwrap_or_else(|e| panic!("an older client reads the desks: {e}"));
        assert_eq!((old.shown, old.count, old.others.len()), (1, 4, 0));
    }
}
