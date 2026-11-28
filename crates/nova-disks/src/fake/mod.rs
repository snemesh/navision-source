// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A source that touches no disk: the development server's layout in
//! memory, changed by the operations run on it. Tests use it, and so does a
//! headless window (`NOVA_DISKS_FAKE=1`), which also sees long operations
//! run as jobs with progress.

mod apply;
mod bench;
mod image;
mod server;
mod trace;

pub use bench::{FakeDev, FakeOpener, Profile};
pub use server::server;

use crate::model::{mark, Job, ObjectId, Snapshot};
use crate::op::{Op, OpError, Outcome, SelfTestKind};
use crate::source::{DiskSource, OpRunner, Wake};
use apply::State;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// What the fake's source and runners share.
struct Shared {
    state: Mutex<State>,
    wake: Mutex<Option<Wake>>,
    /// How long one step of a simulated job takes; zero runs operations at once.
    step: Duration,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wake(&self) {
        let wake = self.wake.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// The fake source.
pub struct Fake {
    shared: Arc<Shared>,
}

impl Fake {
    /// The server's disks; operations finish at once.
    pub fn new() -> Fake {
        Fake::with(server(), Duration::ZERO)
    }

    /// Long operations run as jobs whose progress moves every `step`.
    pub fn slow(step: Duration) -> Fake {
        Fake::with(server(), step)
    }

    /// Any disks.
    pub fn with(snap: Snapshot, step: Duration) -> Fake {
        Fake { shared: Arc::new(Shared { state: Mutex::new(State::new(snap)), wake: Mutex::new(None), step }) }
    }
}

impl Default for Fake {
    fn default() -> Fake {
        Fake::new()
    }
}

impl DiskSource for Fake {
    fn read(&mut self) -> Result<Snapshot, OpError> {
        Ok(self.shared.state().view())
    }

    fn watch(&mut self, wake: Wake) {
        *self.shared.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake);
    }

    fn runner(&self) -> Box<dyn OpRunner> {
        Box::new(FakeRunner { shared: self.shared.clone() })
    }

    fn bench(&self) -> Arc<dyn crate::bench::DevOpener> {
        // A slow fake shows a run move; a third of its job step per sample.
        Arc::new(FakeOpener { pace: self.shared.step / 3 })
    }

    fn ops(&self) -> Option<Arc<dyn crate::bench::DiskOps>> {
        Some(Arc::new(FakeOps { shared: self.shared.clone() }))
    }
}

/// The fake's disks for a speed test that frees its drive.
struct FakeOps {
    shared: Arc<Shared>,
}

impl crate::bench::DiskOps for FakeOps {
    fn read(&self) -> Result<Snapshot, OpError> {
        Ok(self.shared.state().view())
    }

    fn runner(&self) -> Box<dyn OpRunner> {
        Box::new(FakeRunner { shared: self.shared.clone() })
    }
}

struct FakeRunner {
    shared: Arc<Shared>,
}

impl OpRunner for FakeRunner {
    fn run(&mut self, op: &Op, _snap: &Snapshot) -> Result<Outcome, OpError> {
        if let Op::Image(i) = op {
            image::check(&self.shared.state(), i)?;
        }
        if let (Op::SelfTest { drive, test: SelfTestKind::Short | SelfTestKind::Extended }, false) = (op, self.shared.step.is_zero()) {
            return self.self_test(op, drive);
        }
        if let (Some((operation, steps)), false) = (apply::job_of(op), self.shared.step.is_zero()) {
            self.job(op, operation, steps, |_, _| {})?;
        }
        let (result, traced) = {
            let mut state = self.shared.state();
            let before = trace::on().then(|| state.view());
            let result = state.apply(op);
            mark(&mut state.snap);
            let traced = before.map(|b| (trace::step(op, &b, &result), state.snap.clone()));
            (result, traced)
        };
        if let Some((lines, after)) = traced {
            trace::write(&lines, &after);
        }
        self.shared.wake();
        result
    }
}

impl FakeRunner {
    /// A SMART self-test as udisks runs one: the call answers once the
    /// drive has started it, a job follows it, the drive's status says how
    /// far it is and how it ended (cancelling the job aborts it).
    fn self_test(&self, op: &Op, drive: &ObjectId) -> Result<Outcome, OpError> {
        let (operation, steps) = apply::job_of(op).unwrap_or(("ata-smart-selftest", 20));
        {
            let mut state = self.shared.state();
            let d = state.snap.drives.iter_mut().find(|d| &d.id == drive).ok_or_else(|| OpError::NotFound(drive.clone()))?;
            let health = d.health.as_mut().ok_or_else(|| OpError::NotSupported("no SMART".into()))?;
            if health.self_test.status == "inprogress" {
                return Err(OpError::Busy("a self-test is already in progress".into()));
            }
            health.self_test = crate::model::SelfTest { status: "inprogress".into(), remaining: Some(100) };
        }
        self.shared.wake();
        let (runner, op, drive) = (FakeRunner { shared: self.shared.clone() }, op.clone(), drive.clone());
        let status = |state: &mut apply::State, drive: &ObjectId, status: &str, remaining: Option<u8>| {
            if let Some(h) = state.snap.drives.iter_mut().find(|d| &d.id == drive).and_then(|d| d.health.as_mut()) {
                if h.self_test.status == "inprogress" {
                    h.self_test = crate::model::SelfTest { status: status.into(), remaining };
                }
            }
        };
        let job = self.start_job(&op, operation);
        std::thread::spawn(move || {
            let done = runner.follow(&job, steps, |state, k| status(state, &drive, "inprogress", Some((100.0 * (1.0 - k)).round() as u8)));
            status(&mut runner.shared.state(), &drive, if done.is_ok() { "success" } else { "aborted" }, None);
            runner.shared.wake();
        });
        Ok(Outcome::Done)
    }

    /// Shows a job for `op` moving through `steps`, telling `each` how far
    /// it is; `Cancelled` when someone cancels it meanwhile.
    fn job(&self, op: &Op, operation: &str, steps: u32, each: impl Fn(&mut apply::State, f64)) -> Result<(), OpError> {
        let id = self.start_job(op, operation);
        self.follow(&id, steps, each)
    }

    /// A job for `op` shows, at 0%.
    fn start_job(&self, op: &Op, operation: &str) -> ObjectId {
        let id = {
            let mut state = self.shared.state();
            state.serial += 1;
            let id = ObjectId::new(format!("/org/freedesktop/UDisks2/jobs/{}", state.serial));
            let mut job = Job {
                id: id.clone(),
                operation: operation.into(),
                progress: Some(0.0),
                objects: vec![op.target().clone()],
                cancelable: true,
                started: now_us(),
                ..Job::default()
            };
            if let Op::Image(i) = op {
                image::dress(&mut job, i, &state.snap);
            }
            state.snap.jobs.push(job);
            id
        };
        self.shared.wake();
        id
    }

    /// Moves job `id` through `steps`, until done or cancelled.
    fn follow(&self, id: &ObjectId, steps: u32, each: impl Fn(&mut apply::State, f64)) -> Result<(), OpError> {
        for n in 1..=steps {
            std::thread::sleep(self.shared.step);
            let mut state = self.shared.state();
            let Some(job) = state.snap.jobs.iter_mut().find(|j| &j.id == id) else {
                drop(state);
                self.shared.wake();
                return Err(OpError::Cancelled);
            };
            let k = f64::from(n) / f64::from(steps);
            job.progress = Some(k);
            each(&mut state, k);
            drop(state);
            self.shared.wake();
        }
        self.shared.state().snap.jobs.retain(|j| &j.id != id);
        Ok(())
    }
}

fn now_us() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{drive_segments, Piece};
    use crate::model::TableKind;
    use crate::op::{steps, Erase, FormatSpec, Secret};
    use server::block_id;

    /// Runs `op` the way the service does: its steps, one after another.
    fn run(fake: &mut Fake, op: Op) -> Result<Outcome, OpError> {
        let snap = fake.read()?;
        let mut runner = fake.runner();
        let mut last = Outcome::Done;
        for step in steps(&op, &snap)? {
            last = runner.run(&step, &snap)?;
        }
        Ok(last)
    }

    fn wd(snap: &Snapshot) -> &crate::model::Drive {
        snap.drives.iter().find(|d| d.device == "/dev/nvme1n1").unwrap()
    }

    #[test]
    fn partition_the_empty_drive() {
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let drive = wd(&snap).id.clone();
        run(&mut fake, Op::CreateTable { drive: drive.clone(), kind: TableKind::Gpt, erase: Erase::None }).unwrap();
        let snap = fake.read().unwrap();
        let free = drive_segments(wd(&snap)).into_iter().find(|s| s.piece == Piece::Free).unwrap();
        let half = free.size / 2;
        let op = Op::CreatePartition { drive: drive.clone(), offset: free.offset, size: half, kind: String::new(), name: "Games".into(), format: Some(FormatSpec::new("exfat", "GAMES")) };
        let Outcome::Created(id) = run(&mut fake, op).unwrap() else { panic!() };
        assert_eq!(id, block_id("nvme1n1p1"));
        let snap = fake.read().unwrap();
        let v = snap.volume(&id).unwrap();
        assert_eq!(v.content.filesystem(), Some("exfat"));
        assert_eq!(v.label, "GAMES");
        assert_eq!(v.partition.as_ref().unwrap().kind, crate::parttype::MS_BASIC_DATA);
        assert_eq!(v.partition.as_ref().unwrap().name, "Games");
        let segs = drive_segments(wd(&snap));
        assert_eq!(segs.iter().map(|s| s.piece).collect::<Vec<_>>(), [Piece::Part(0), Piece::Free]);
        // Mount, write nothing, unmount, delete.
        let Outcome::Mounted(at) = run(&mut fake, Op::Mount { volume: id.clone() }).unwrap() else { panic!() };
        assert_eq!(at, "/media/nova/GAMES");
        assert_eq!(run(&mut fake, Op::Mount { volume: id.clone() }), Err(OpError::AlreadyMounted));
        run(&mut fake, Op::DeletePartition { volume: id.clone() }).unwrap();
        assert!(fake.read().unwrap().volume(&id).is_none());
    }

    #[test]
    fn refuses_what_udisks_refuses() {
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let sda = snap.drives[1].id.clone();
        let wd_id = wd(&snap).id.clone();
        // No free space on the data disk; no table on the empty one.
        let at = Op::CreatePartition { drive: sda, offset: 1 << 20, size: 1 << 30, kind: String::new(), name: String::new(), format: None };
        assert!(matches!(run(&mut fake, at), Err(OpError::Invalid(_))));
        let at = Op::CreatePartition { drive: wd_id.clone(), offset: 1 << 20, size: 1 << 30, kind: String::new(), name: String::new(), format: None };
        assert!(matches!(run(&mut fake, at), Err(OpError::Invalid(_))));
        assert!(matches!(run(&mut fake, Op::PowerOff { drive: wd_id }), Err(OpError::NotSupported(_))));
        assert!(matches!(run(&mut fake, Op::Unmount { volume: block_id("dm_2d0") }), Err(OpError::Busy(_))));
        assert!(matches!(run(&mut fake, Op::Format { volume: block_id("nvme0n1p2"), spec: FormatSpec::new("ext4", "") }), Err(OpError::Busy(_))));
        // The root filesystem is untouched by all that.
        assert_eq!(fake.read().unwrap().volume(&block_id("dm_2d0")).unwrap().mount_points, ["/"]);
    }

    #[test]
    fn format_unmounts_and_relabels() {
        let mut fake = Fake::new();
        let id = block_id("sda1");
        run(&mut fake, Op::Format { volume: id.clone(), spec: FormatSpec::new("xfs", "Archive") }).unwrap();
        let snap = fake.read().unwrap();
        let v = snap.volume(&id).unwrap();
        assert!(!v.is_mounted());
        assert_eq!((v.content.filesystem(), v.label.as_str()), (Some("xfs"), "Archive"));
        assert_ne!(v.uuid, "4345a394-0000-4000-8000-000000000017");
    }

    #[test]
    fn mbr_free_space_inside_the_extended_partition_takes_a_logical_one() {
        use crate::model::{Partition, Volume};
        let mut snap = server();
        let d = &mut snap.drives[3];
        d.table = Some(TableKind::Dos);
        let ext = Partition { number: 1, offset: 1 << 20, size: 100 << 30, kind: "0x05".into(), table: d.block.clone(), container: true, ..Partition::default() };
        d.volumes = vec![Volume { id: block_id("nvme1n1p1"), device: "/dev/nvme1n1p1".into(), size: ext.size, partition: Some(ext), ..Volume::default() }];
        let drive = d.id.clone();
        let mut fake = Fake::with(snap, Duration::ZERO);
        let inner = drive_segments(wd(&fake.read().unwrap()))[0].inner.clone();
        let free = inner.iter().find(|s| s.piece == Piece::Free).expect("room inside the extended partition");
        let op = Op::CreatePartition { drive, offset: free.offset, size: 1 << 30, kind: String::new(), name: String::new(), format: Some(FormatSpec::new("ext4", "L")) };
        let Outcome::Created(id) = run(&mut fake, op).unwrap() else { panic!() };
        let snap = fake.read().unwrap();
        let p = snap.volume(&id).unwrap().partition.clone().unwrap();
        assert_eq!((p.number, p.contained), (5, true), "logical, numbered from 5");
        assert!(drive_segments(wd(&snap))[0].inner.iter().any(|s| s.piece == Piece::Part(1)), "it shows inside the extended partition");
    }

    #[test]
    fn a_partitioned_drive_is_formatted_whole() {
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let (sea, block) = (snap.drives[1].id.clone(), snap.drives[1].block.clone());
        // The drive object itself has no Block: udisks refuses, so does the fake.
        let direct = fake.runner().run(&Op::Format { volume: sea.clone(), spec: FormatSpec::new("exfat", "Disk") }, &snap);
        assert!(matches!(direct, Err(OpError::NotSupported(_))), "{direct:?}");
        // The way the window asks («Без разметки»): sda1 unmounted, then sda.
        run(&mut fake, Op::Format { volume: sea, spec: FormatSpec::new("exfat", "Disk") }).unwrap();
        let snap = fake.read().unwrap();
        let d = &snap.drives[1];
        assert_eq!(d.table, None);
        assert_eq!(d.volumes.len(), 1);
        assert_eq!((&d.volumes[0].id, d.volumes[0].content.filesystem(), d.volumes[0].label.as_str()), (&block, Some("exfat"), "Disk"));
    }

    #[test]
    fn luks_round_trip() {
        let mut fake = Fake::new();
        let id = block_id("sdb2");
        let mut spec = FormatSpec::new("ext4", "Vault");
        spec.encrypt = Some(Secret::new("correct horse"));
        run(&mut fake, Op::Format { volume: id.clone(), spec }).unwrap();
        // udisks leaves a new LUKS volume open, its filesystem inside.
        let snap = fake.read().unwrap();
        let clear = snap.volume(&id).unwrap().cleartext().cloned().expect("open after formatting");
        let inside = snap.volume(&clear).unwrap();
        assert_eq!((inside.content.filesystem(), inside.label.as_str(), inside.is_mounted()), (Some("ext4"), "Vault", false));
        // Mounting the LUKS volume mounts its cleartext.
        run(&mut fake, Op::Mount { volume: id.clone() }).unwrap();
        assert_eq!(fake.read().unwrap().volume(&clear).unwrap().mount_points, ["/media/nova/Vault"]);
        // Lock unmounts first.
        run(&mut fake, Op::Lock { volume: id.clone() }).unwrap();
        let snap = fake.read().unwrap();
        assert!(snap.volume(&clear).is_none());
        assert!(snap.volume(&id).unwrap().cleartext().is_none());
        assert_eq!(run(&mut fake, Op::Unlock { volume: id.clone(), passphrase: Secret::new("wrong") }), Err(OpError::WrongPassphrase));
        assert!(matches!(run(&mut fake, Op::Unlock { volume: id.clone(), passphrase: Secret::new("correct horse") }), Ok(Outcome::Unlocked(_))));
        run(&mut fake, Op::Lock { volume: id.clone() }).unwrap();
        run(&mut fake, Op::ChangePassphrase { volume: id.clone(), old: Secret::new("correct horse"), new: Secret::new("battery") }).unwrap();
        assert!(run(&mut fake, Op::Unlock { volume: id, passphrase: Secret::new("battery") }).is_ok());
    }

    #[test]
    fn mounts_where_fstab_says_and_shrinks_no_lower_than_the_data() {
        let mut fake = Fake::new();
        let id = block_id("sda1");
        let used = fake.read().unwrap().volume(&id).unwrap().usage.unwrap().used();
        run(&mut fake, Op::Unmount { volume: id.clone() }).unwrap();
        // /srv/storage is in /etc/fstab: udisks mounts it there again.
        assert_eq!(run(&mut fake, Op::Mount { volume: id.clone() }), Ok(Outcome::Mounted("/srv/storage".into())));
        assert_eq!(fake.read().unwrap().volume(&id).unwrap().usage.unwrap().used(), used, "the data is still there");
        // resize2fs refuses to go below the data (the window keeps a margin).
        let below = (used / 2) / (1 << 20) * (1 << 20);
        assert!(matches!(run(&mut fake, Op::ResizePartition { volume: id.clone(), size: below }), Err(OpError::Failed(m)) if m.contains("smaller than minimum")));
        // Formatting tears the fstab line down: then it goes to /media.
        run(&mut fake, Op::Format { volume: id.clone(), spec: FormatSpec::new("ext4", "Fresh") }).unwrap();
        assert_eq!(run(&mut fake, Op::Mount { volume: id }), Ok(Outcome::Mounted("/media/nova/Fresh".into())));
    }

    #[test]
    fn only_a_volume_in_fstab_is_formatted_with_tear_down() {
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let (storage, efi) = (block_id("sda1"), block_id("sdb1"));
        assert!(snap.volume(&storage).unwrap().configured && !snap.volume(&efi).unwrap().configured);
        let planned = |id: &ObjectId, snap: &Snapshot| crate::udisks::planned(&Op::Format { volume: id.clone(), spec: FormatSpec::new("ext4", "") }, snap).join(" ");
        assert!(planned(&storage, &snap).contains("tear-down=true"), "its fstab line goes");
        assert!(!planned(&efi, &snap).contains("tear-down"), "no admin password for a volume nothing names");
        run(&mut fake, Op::Format { volume: storage.clone(), spec: FormatSpec::new("ext4", "") }).unwrap();
        assert!(!fake.read().unwrap().volume(&storage).unwrap().configured, "torn down");
    }

    #[test]
    fn a_card_reader_powers_off_with_its_other_slot_and_refuses_while_it_is_used() {
        let mut snap = server();
        snap.drives[2].sibling = "usb-reader".into();
        snap.drives[2].can_power_off = true;
        let card = snap.drives[2].clone();
        let mut other = card.clone();
        other.id = ObjectId::new("/org/freedesktop/UDisks2/drives/Reader_SD");
        other.block = block_id("sdz");
        for v in &mut other.volumes {
            v.id = ObjectId::new(format!("{}z", v.id));
        }
        other.volumes[0].mount_points = vec!["/media/nova/SD".into()];
        snap.drives.push(other.clone());
        let mut fake = Fake::with(snap, Duration::ZERO);
        let off = Op::PowerOff { drive: card.id.clone() };
        // Straight to udisks, the used sibling refuses it.
        let s = fake.read().unwrap();
        assert!(matches!(fake.runner().run(&off, &s), Err(OpError::Busy(m)) if m.contains("same device")));
        // The steps free the sibling first; both drives go.
        run(&mut fake, off).unwrap();
        let s = fake.read().unwrap();
        assert!(s.drive(&card.id).is_none() && s.drive(&other.id).is_none());
    }

    #[test]
    fn a_self_test_answers_once_started_and_its_job_follows_it() {
        let mut fake = Fake::slow(Duration::from_millis(2));
        let nvme = fake.read().unwrap().drives[0].id.clone();
        let snap = fake.read().unwrap();
        let short = Op::SelfTest { drive: nvme.clone(), test: SelfTestKind::Short };
        assert_eq!(fake.runner().run(&short, &snap), Ok(Outcome::Done), "answers at once");
        let health = |f: &mut Fake| f.read().unwrap().drives[0].health.clone().unwrap().self_test;
        assert_eq!(health(&mut fake).status, "inprogress");
        assert!(matches!(fake.runner().run(&short, &snap), Err(OpError::Busy(_))), "one at a time");
        let t0 = std::time::Instant::now();
        while health(&mut fake).status == "inprogress" && t0.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(health(&mut fake).status, "success");
        assert!(fake.read().unwrap().jobs.is_empty());
        // Aborted: the job goes, the drive says so.
        fake.runner().run(&short, &snap).unwrap();
        fake.runner().run(&Op::SelfTest { drive: nvme, test: SelfTestKind::Abort }, &snap).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(health(&mut fake).status, "aborted");
        assert!(fake.read().unwrap().jobs.is_empty());
    }

    #[test]
    fn smart_not_read_yet_is_read_on_request() {
        use crate::model::Smart;
        let mut fake = Fake::new();
        let snap = fake.read().unwrap();
        let (sea, mac) = (snap.drives[1].id.clone(), snap.drives[2].id.clone());
        assert_eq!((snap.drives[1].smart, snap.drives[1].health.is_none()), (Smart::NotRead, true));
        run(&mut fake, Op::SmartUpdate { drive: sea, wake: true }).unwrap();
        let d = fake.read().unwrap().drives[1].clone();
        assert_eq!((d.smart, d.health.and_then(|h| h.temperature_c)), (Smart::Read, Some(36.0)));
        // udisks's answer for SmartSupported false.
        assert_eq!(snap.drives[2].smart, Smart::Unsupported);
        assert!(matches!(run(&mut fake, Op::SmartUpdate { drive: mac, wake: true }), Err(OpError::NotSupported(_))));
    }

    #[test]
    fn a_drive_in_use_is_not_powered_off() {
        let mut snap = server();
        snap.drives[1].can_power_off = true;
        let sea = snap.drives[1].id.clone();
        let mut fake = Fake::with(snap.clone(), Duration::ZERO);
        assert!(matches!(fake.runner().run(&Op::PowerOff { drive: sea.clone() }, &snap), Err(OpError::Busy(_))), "sda1 is mounted");
        run(&mut fake, Op::PowerOff { drive: sea }).unwrap();
        assert_eq!(fake.read().unwrap().drives.len(), 3, "after the steps unmounted it");
    }

    #[test]
    fn resize_and_rename() {
        let mut fake = Fake::new();
        let id = block_id("sdb1");
        let size = fake.read().unwrap().volume(&id).unwrap().size;
        // sdb2 follows right after: no room to grow, room to shrink.
        assert!(matches!(run(&mut fake, Op::ResizePartition { volume: id.clone(), size: size * 2 }), Err(OpError::Invalid(_))));
        run(&mut fake, Op::ResizePartition { volume: id.clone(), size: size / 2 }).unwrap();
        run(&mut fake, Op::SetPartitionName { volume: id.clone(), name: "ESP".into() }).unwrap();
        run(&mut fake, Op::SetLabel { volume: id.clone(), label: "BOOT".into() }).unwrap();
        let snap = fake.read().unwrap();
        let v = snap.volume(&id).unwrap();
        assert_eq!((v.size, v.label.as_str(), v.partition.as_ref().unwrap().name.as_str()), (size / 2, "BOOT", "ESP"));
        assert_eq!(run(&mut fake, Op::Check { volume: id }), Ok(Outcome::Checked { clean: true }));
    }

    #[test]
    fn slow_jobs_show_progress_and_cancel() {
        let mut fake = Fake::slow(Duration::from_millis(5));
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let w = wakes.clone();
        fake.watch(Arc::new(move || {
            w.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            true
        }));
        let snap = fake.read().unwrap();
        let mut runner = fake.runner();
        let op = Op::Check { volume: block_id("sdb2") };
        let handle = std::thread::spawn(move || runner.run(&op, &snap));
        // Wait for the job to show, then cancel it.
        let job = loop {
            if let Some(j) = fake.read().unwrap().jobs.first().cloned() {
                break j;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(job.operation, "filesystem-check");
        assert_eq!(job.objects, [block_id("sdb2")]);
        let snap = fake.read().unwrap();
        fake.runner().run(&Op::CancelJob { job: job.id }, &snap).unwrap();
        assert_eq!(handle.join().unwrap(), Err(OpError::Cancelled));
        assert!(fake.read().unwrap().jobs.is_empty());
        assert!(wakes.load(std::sync::atomic::Ordering::Relaxed) >= 2);
    }
}
