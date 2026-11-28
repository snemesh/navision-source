// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's link to the disks service: the latest snapshot, the
//! operations sent and not answered yet, a partition waiting for its new
//! table, and the messages their answers leave. The service runs on its
//! own thread and wakes the window's loop; nothing here waits or polls.

use crate::model::{names, select};
use crate::sheet::Plan;
use crate::toast::Toasts;
use crate::words;
use nova_disks::{DiskSource, Disks, Drive, Event, FormatSpec, ObjectId, Op, OpError, OpId, Outcome, Piece, Snapshot};
use std::sync::{mpsc::Receiver, Arc};
use std::time::Instant;

/// A partition to create once its drive has the new table.
#[derive(Debug)]
struct Then {
    table: OpId,
    /// The table is made: waiting for a snapshot that shows it.
    made: bool,
    drive: ObjectId,
    name: String,
    spec: FormatSpec,
}

pub struct Session {
    disks: Disks,
    events: Receiver<Event>,
    pub snap: Arc<Snapshot>,
    /// Attached images, as drives ([`select::images`]).
    pub images: Vec<Drive>,
    /// The disks cannot be read: why.
    pub unavailable: Option<String>,
    /// A snapshot has come.
    pub read: bool,
    /// Sent and not answered: the operation and what its target is called.
    running: Vec<(OpId, Op, String)>,
    then: Option<Then>,
    /// The partition made over the whole disk after its new table.
    whole: Option<OpId>,
    pub toasts: Toasts,
    /// An image just attached, to choose once it shows.
    pub attached: Option<ObjectId>,
    /// The user's names for drives (`crate::alias` loads and saves them).
    pub aliases: nova_disks::alias::Aliases,
}

impl Session {
    /// Start the service over `source`; `wake` wakes the window's loop.
    pub fn start(source: Box<dyn DiskSource>, wake: impl Fn() + Send + Sync + 'static) -> Session {
        let (disks, events) = Disks::start(source, wake);
        Session { disks, events, snap: Arc::default(), images: Vec::new(), unavailable: None, read: false, running: Vec::new(), then: None, whole: None, toasts: Toasts::default(), attached: None, aliases: Default::default() }
    }

    /// Read the disks again (free space changes without any signal).
    pub fn refresh(&self) {
        self.disks.refresh();
    }

    /// What the volume, drive or job `id` is called in messages.
    fn label(&self, id: &ObjectId) -> String {
        if let Some(d) = self.snap.drive(id).or_else(|| self.snap.drive_by_block(id)) {
            return self.aliases.display(d);
        }
        match self.snap.volume(id) {
            Some(v) if v.partition.is_some() => names::part_name(v),
            Some(v) => names::volume_name(v),
            None => String::new(),
        }
    }

    fn send(&mut self, op: Op) -> OpId {
        let label = self.label(op.target());
        let id = self.disks.run(op.clone());
        self.running.push((id, op, label));
        id
    }

    /// Run what a sheet or a button asked for.
    pub fn run(&mut self, plan: Plan) {
        match plan {
            Plan::Run(op) => {
                self.send(op);
            }
            Plan::Each(ops) => {
                for op in ops {
                    self.send(op);
                }
            }
            Plan::TableThenPartition { drive, kind, erase, name, spec } => {
                let op = Op::CreateTable { drive: drive.clone(), kind, erase };
                let label = self.label(&drive);
                let table = self.disks.run(op.clone());
                self.running.push((table, op, label));
                self.then = Some(Then { table, made: false, drive, name, spec });
            }
        }
    }

    /// Whether an operation of ours is under way on `id`.
    pub fn busy(&self, id: &ObjectId) -> bool {
        self.running.iter().any(|(_, op, _)| op.target() == id) || self.then.as_ref().is_some_and(|t| &t.drive == id)
    }

    /// Take in what the service said. Returns whether anything changed.
    pub fn pump(&mut self, now: Instant) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            changed = true;
            match event {
                Event::Snapshot(snap) => {
                    self.images = select::images(&snap);
                    self.snap = snap;
                    self.read = true;
                    self.unavailable = None;
                    self.partition_next();
                }
                Event::Step { .. } => {}
                Event::Done { id, outcome } => self.done(id, outcome, now),
                Event::Failed { id, error } => self.failed(id, &error, now),
                Event::Unavailable(error) => {
                    self.unavailable = Some(words::error(&error));
                    self.read = true;
                }
            }
        }
        changed
    }

    fn take(&mut self, id: OpId) -> Option<(Op, String)> {
        let at = self.running.iter().position(|(i, ..)| *i == id)?;
        let (_, op, label) = self.running.remove(at);
        Some((op, label))
    }

    fn done(&mut self, id: OpId, outcome: Outcome, now: Instant) {
        let Some((op, label)) = self.take(id) else { return };
        if let Some(t) = self.then.as_mut().filter(|t| t.table == id) {
            t.made = true;
            self.partition_next();
            return;
        }
        if let (Op::Image(nova_disks::ImageOp::Attach { .. }), Outcome::Created(id)) = (&op, &outcome) {
            self.attached = Some(id.clone());
        }
        let text = match (&op, &outcome) {
            (Op::Mount { .. }, Outcome::Mounted(at)) => format!("«{label}» смонтирован в {at}"),
            (Op::Mount { .. }, _) => format!("«{label}» смонтирован"),
            (Op::Unmount { .. }, _) => format!("«{label}» отмонтирован"),
            (Op::Format { spec, .. }, _) => format!("Готово: «{}», {}{}", spec.label, words::fs_name(&spec.fs), if spec.encrypt.is_some() { ", зашифрован" } else { "" }),
            (Op::CreatePartition { name, .. }, _) if self.whole.take() == Some(id) => format!("Готово: «{name}» на весь диск. Смонтируйте его."),
            (Op::CreatePartition { name, .. }, _) => format!("Готово: раздел «{name}» создан. Смонтируйте его."),
            (Op::ResizePartition { size, .. }, _) => format!("Размер «{label}» — {}", nova_words::size(*size)),
            (_, Outcome::Checked { clean: true }) => format!("«{label}»: ошибок не найдено"),
            (_, Outcome::Checked { clean: false }) => format!("«{label}»: есть ошибки — проверьте с «Исправлять найденное»"),
            (_, Outcome::Repaired { .. }) => format!("«{label}» исправлен"),
            (Op::SelfTest { .. }, _) => "Короткий самотест идёт, около 2 минут".into(),
            (Op::SmartUpdate { .. }, _) => format!("SMART «{label}» считан"),
            (Op::PowerOff { .. }, _) => format!("Питание «{label}» выключено"),
            (Op::Eject { .. }, _) => format!("«{label}» можно отключать"),
            (Op::CancelJob { .. }, _) => "Отменено".into(),
            (Op::Image(i), o) => crate::image_words::done(i, o, &label),
            _ => "Готово".into(),
        };
        self.toasts.say(text, now);
    }

    fn failed(&mut self, id: OpId, error: &OpError, now: Instant) {
        let op = self.take(id);
        if self.then.as_ref().is_some_and(|t| t.table == id) {
            self.then = None;
        }
        let text = match op {
            Some((Op::Image(i), _)) => crate::image_words::failed(&i, error),
            _ => words::error(error),
        };
        self.toasts.fail(text, now);
    }

    /// The table is made and shows: one partition over its free space.
    fn partition_next(&mut self) {
        let Some(t) = self.then.as_ref().filter(|t| t.made) else { return };
        let Some(d) = self.snap.drive(&t.drive).filter(|d| d.table.is_some()) else { return };
        let free = select::pieces(d).into_iter().filter(|s| s.piece == Piece::Free).max_by_key(|s| s.size);
        let Some(free) = free else { return };
        let Some(t) = self.then.take() else { return };
        self.whole = Some(self.send(Op::CreatePartition { drive: t.drive, offset: free.offset, size: free.size, kind: String::new(), name: t.name, format: Some(t.spec) }));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nova_disks::{fake::Fake, Content, Erase, TableKind};
    use std::time::Duration;

    /// How long a test waits for the fake server. It answers in
    /// milliseconds; the limit is only there so a test that never settles
    /// fails instead of hanging, and a loaded CI runner can be slow by
    /// seconds.
    pub(crate) const PATIENCE: Duration = Duration::from_secs(60);

    /// A session over the fake server, its events taken in until `until`
    /// holds; it fails after [`PATIENCE`].
    fn settle(s: &mut Session, until: impl Fn(&Session) -> bool) {
        let t0 = Instant::now();
        while !until(s) {
            assert!(t0.elapsed() < PATIENCE, "the fake server did not settle in {PATIENCE:?}");
            s.pump(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn session() -> Session {
        let mut s = Session::start(Box::new(Fake::new()), || {});
        settle(&mut s, |s| s.read);
        s
    }

    #[test]
    fn the_whole_empty_disk_is_partitioned_in_two_steps() {
        let mut s = session();
        let wd = s.snap.drives[3].id.clone();
        let spec = FormatSpec::new("ext4", "Данные");
        s.run(Plan::TableThenPartition { drive: wd.clone(), kind: TableKind::Gpt, erase: Erase::None, name: "Данные".into(), spec });
        assert!(s.busy(&wd));
        settle(&mut s, |s| s.snap.drive(&wd).is_some_and(|d| d.partitions().count() == 1) && !s.busy(&wd));
        let d = s.snap.drive(&wd).unwrap();
        assert_eq!(d.table, Some(TableKind::Gpt));
        assert!(matches!(&d.volumes[0].content, Content::Filesystem { kind, .. } if kind == "ext4"));
        assert_eq!(d.volumes[0].label, "Данные");
        assert!(s.toasts.last().unwrap().text.contains("на весь диск"));
    }

    #[test]
    fn a_partition_in_free_space_is_not_called_the_whole_disk() {
        let mut s = session();
        let wd = s.snap.drives[3].id.clone();
        s.run(Plan::TableThenPartition { drive: wd.clone(), kind: TableKind::Gpt, erase: Erase::None, name: "Половина".into(), spec: FormatSpec::new("ext4", "Половина") });
        settle(&mut s, |s| s.snap.drive(&wd).is_some_and(|d| d.partitions().count() == 1) && !s.busy(&wd));
        let part = s.snap.drive(&wd).unwrap().volumes[0].id.clone();
        // Shrink it to make room, then a partition in that room.
        let half = s.snap.volume(&part).unwrap().size / 2 / (1 << 20) * (1 << 20);
        s.run(Plan::Run(Op::ResizePartition { volume: part.clone(), size: half }));
        settle(&mut s, |s| !s.busy(&part));
        let d = s.snap.drive(&wd).unwrap().clone();
        let free = select::pieces(&d).into_iter().find(|p| p.piece == Piece::Free).expect("room after shrinking");
        s.run(Plan::Run(Op::CreatePartition { drive: wd.clone(), offset: free.offset, size: free.size, kind: String::new(), name: "Ещё".into(), format: Some(FormatSpec::new("exfat", "Ещё")) }));
        settle(&mut s, |s| !s.busy(&wd));
        let t = s.toasts.last().unwrap();
        assert_eq!(t.text, "Готово: раздел «Ещё» создан. Смонтируйте его.");
    }

    #[test]
    fn answers_leave_messages() {
        let mut s = session();
        let data = s.snap.drives[1].volumes[0].id.clone();
        s.run(Plan::Run(Op::Unmount { volume: data.clone() }));
        settle(&mut s, |s| !s.busy(&data));
        assert_eq!(s.toasts.last().unwrap().text, "«ServerData» отмонтирован");
        let root = s.snap.others[0].id.clone();
        s.run(Plan::Run(Op::Unmount { volume: root.clone() }));
        settle(&mut s, |s| !s.busy(&root));
        let t = s.toasts.last().unwrap();
        assert!(t.failed && t.text.starts_with("Том занят"), "{}", t.text);
    }
}
