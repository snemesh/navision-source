// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The image operations step by step, over an [`Opener`] that hands out
//! the device descriptors (udisks2 in the adapter, plain files in tests):
//! checks first, then the copy with its job, the partial file removed when
//! it does not finish, the target rescanned after a restore.

use super::copy::{copy, CopyError, Dense, Flow, SparseFile};
use super::place;
use crate::jobs::Tracker;
use crate::model::{ObjectId, Snapshot};
use crate::op::{ImageError, ImageOp, OpError, Outcome};
use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// What a backend does for disk images: descriptors of whole block devices
/// (the polkit agent may ask for a password first) and loop devices.
pub trait Opener {
    /// A read-only descriptor of `block` (udisks `Block.OpenForBackup`).
    fn open_for_backup(&mut self, block: &ObjectId) -> Result<File, OpError>;
    /// A writable descriptor of `block` (udisks `Block.OpenForRestore`).
    fn open_for_restore(&mut self, block: &ObjectId) -> Result<File, OpError>;
    /// Asks the system to read `block` again (its new partitions).
    fn rescan(&mut self, block: &ObjectId) -> Result<(), OpError>;
    /// A loop device over `file`; returns its object.
    fn loop_setup(&mut self, file: File, read_only: bool) -> Result<ObjectId, OpError>;
}

/// Runs `op` (not a detach: that is a plain call of the backend).
pub fn run(o: &mut dyn Opener, op: &ImageOp, snap: &Snapshot, job: &Tracker) -> Result<Outcome, OpError> {
    match op {
        ImageOp::Create { source, file } => create(o, snap, source, Path::new(file), job),
        ImageOp::Restore { target, file } => restore(o, snap, target, Path::new(file), job),
        ImageOp::Attach { file, read_only } => attach(o, Path::new(file), *read_only),
        ImageOp::Detach { .. } => Err(OpError::Invalid("a detach is a call of the backend".into())),
    }
}

fn file_error(e: io::Error, path: &Path) -> OpError {
    let p = path.display().to_string();
    match e.kind() {
        io::ErrorKind::NotFound => OpError::Image(ImageError::Missing(p)),
        io::ErrorKind::AlreadyExists => OpError::Image(ImageError::Exists(p)),
        io::ErrorKind::PermissionDenied => OpError::NotAuthorized(format!("{p}: {e}")),
        _ if e.raw_os_error() == Some(libc::ENOSPC) => OpError::Image(ImageError::NoSpace),
        _ => OpError::Failed(format!("{p}: {e}")),
    }
}

/// The copy's end as an operation's.
fn copy_error(e: CopyError, file: &Path) -> OpError {
    match e {
        CopyError::Stopped => OpError::Cancelled,
        CopyError::Read(e) => OpError::Failed(format!("reading: {e}")),
        CopyError::Write(e) => file_error(e, file),
    }
}

/// A file being written: removed when dropped unless kept.
struct Partial {
    path: PathBuf,
    keep: bool,
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// The size of an open device or file: where its end is.
fn size_of(f: &mut File) -> io::Result<u64> {
    let end = f.seek(SeekFrom::End(0))?;
    f.seek(SeekFrom::Start(0))?;
    Ok(end)
}

fn create(o: &mut dyn Opener, snap: &Snapshot, source: &ObjectId, path: &Path, job: &Tracker) -> Result<Outcome, OpError> {
    let (block, size) = place::block_of(snap, source).ok_or_else(|| OpError::NotFound(source.clone()))?;
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).ok_or_else(|| OpError::Invalid(format!("{} names no folder", path.display())))?;
    if !dir.exists() {
        // Only the last folder is made (~/Образы), never a whole tree.
        std::fs::create_dir(dir).map_err(|e| file_error(e, dir))?;
    }
    let real = dir.canonicalize().map_err(|e| file_error(e, dir))?;
    if place::on_source(snap, source, &real) {
        return Err(OpError::Image(ImageError::OnSource));
    }
    let out = OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| file_error(e, path))?;
    let mut partial = Partial { path: path.to_path_buf(), keep: false };
    let mut dev = o.open_for_backup(&block)?;
    let total = size_of(&mut dev).ok().filter(|n| *n > 0).unwrap_or(size);
    let mut objects = vec![source.clone()];
    if &block != source {
        objects.push(block);
    }
    let mut progress = job.start("image-create", objects, total);
    let done = copy(&mut dev, &mut SparseFile(out), total, &mut |n| if progress.update(n) { Flow::Go } else { Flow::Stop }).map_err(|e| copy_error(e, path))?;
    if done.bytes < total {
        return Err(OpError::Image(ImageError::Short { copied: done.bytes, expected: total }));
    }
    partial.keep = true;
    Ok(Outcome::Done)
}

fn restore(o: &mut dyn Opener, snap: &Snapshot, target: &ObjectId, path: &Path, job: &Tracker) -> Result<Outcome, OpError> {
    let (block, room) = place::block_of(snap, target).ok_or_else(|| OpError::NotFound(target.clone()))?;
    // A named pipe must reach the file-type check without waiting for a writer.
    let mut image = File::options().read(true).custom_flags(libc::O_NONBLOCK).open(path).map_err(|e| file_error(e, path))?;
    let meta = image.metadata().map_err(|e| file_error(e, path))?;
    if !meta.is_file() {
        return Err(OpError::Image(ImageError::NotFile(path.display().to_string())));
    }
    let len = meta.len();
    if len > room {
        return Err(OpError::Image(ImageError::TooBig { image: len, room }));
    }
    let dev = o.open_for_restore(&block)?;
    let mut objects = vec![target.clone()];
    if &block != target {
        objects.push(block.clone());
    }
    let result = {
        let mut progress = job.start("image-restore", objects, len);
        copy(&mut image, &mut Dense::device(dev), len, &mut |n| if progress.update(n) { Flow::Go } else { Flow::Stop }).map_err(|e| copy_error(e, path))
    };
    // Whatever was written, the system should see it as it is now.
    let rescan = o.rescan(&block);
    match result {
        Ok(done) if done.bytes < len => Err(OpError::Image(ImageError::Short { copied: done.bytes, expected: len })),
        Ok(_) => rescan.map(|_| Outcome::Done),
        Err(e) => Err(OpError::Image(ImageError::Interrupted(Box::new(e)))),
    }
}

fn attach(o: &mut dyn Opener, path: &Path, read_only: bool) -> Result<Outcome, OpError> {
    let file = OpenOptions::new().read(true).write(!read_only).custom_flags(libc::O_NONBLOCK).open(path).map_err(|e| file_error(e, path))?;
    let meta = file.metadata().map_err(|e| file_error(e, path))?;
    if !meta.is_file() {
        return Err(OpError::Image(ImageError::NotFile(path.display().to_string())));
    }
    o.loop_setup(file, read_only).map(Outcome::Created)
}

#[cfg(test)]
mod tests {
    use super::super::copy::tests::{pattern, Temp};
    use super::*;
    use crate::fake;
    use crate::model::{Drive, Usage, Volume};
    use std::sync::{mpsc, Arc};

    /// Devices are plain files; what was asked is written down.
    #[derive(Default)]
    struct Files {
        devices: std::collections::HashMap<ObjectId, PathBuf>,
        /// Backups read this pipe instead, when set.
        pipe: Option<File>,
        asked: Vec<String>,
    }

    impl Opener for Files {
        fn open_for_backup(&mut self, block: &ObjectId) -> Result<File, OpError> {
            self.asked.push(format!("backup {block}"));
            if let Some(p) = self.pipe.take() {
                return Ok(p);
            }
            File::open(&self.devices[block]).map_err(|e| OpError::Failed(e.to_string()))
        }
        fn open_for_restore(&mut self, block: &ObjectId) -> Result<File, OpError> {
            self.asked.push(format!("restore {block}"));
            OpenOptions::new().write(true).open(&self.devices[block]).map_err(|e| OpError::Failed(e.to_string()))
        }
        fn rescan(&mut self, block: &ObjectId) -> Result<(), OpError> {
            self.asked.push(format!("rescan {block}"));
            Ok(())
        }
        fn loop_setup(&mut self, file: File, read_only: bool) -> Result<ObjectId, OpError> {
            self.asked.push(format!("loop ro={read_only} file={}", file.metadata().is_ok()));
            Ok(ObjectId::new("loop7"))
        }
    }

    /// A snapshot with one drive `usb` whose disk is a file of `size` bytes,
    /// and the folder of `home` on a mounted volume of another drive.
    fn machine(size: u64, home: &Path) -> Snapshot {
        let disk = Drive { id: ObjectId::new("usb"), block: ObjectId::new("usb-block"), size, device: "/dev/sdz".into(), ..Drive::default() };
        let stick = Volume { id: ObjectId::new("usb1"), size, ..Volume::default() };
        let mut disk = disk;
        disk.volumes.push(stick);
        let root = Volume { id: ObjectId::new("root"), mount_points: vec![home.display().to_string()], usage: Some(Usage { total: 1 << 40, available: 1 << 39, free: 1 << 39 }), ..Volume::default() };
        Snapshot { drives: vec![disk], others: vec![root], ..Snapshot::default() }
    }

    fn tracked() -> (Tracker, mpsc::Receiver<crate::jobs::Update>) {
        let (tx, rx) = mpsc::channel();
        (Tracker::new(1, Arc::new(move |u| drop(tx.send(u)))), rx)
    }

    #[test]
    fn an_image_is_made_sparse_and_written_back() {
        let data = pattern();
        let dev = Temp::new("sdz");
        std::fs::write(&dev.0, &data).unwrap();
        let dir = dev.0.parent().unwrap().canonicalize().unwrap();
        let snap = machine(data.len() as u64, &dir);
        let mut o = Files::default();
        o.devices.insert(ObjectId::new("usb-block"), dev.0.clone());
        let img = dir.join("Образы").join("stick.img");
        let (job, rx) = tracked();
        let op = ImageOp::Create { source: ObjectId::new("usb"), file: img.display().to_string() };
        assert_eq!(run(&mut o, &op, &snap, &job), Ok(Outcome::Done));
        assert_eq!(std::fs::read(&img).unwrap(), data, "the missing ~/Образы was made");
        let started = rx.try_iter().find_map(|u| if let crate::jobs::Update::Start(j, _) = u { Some(j) } else { None }).unwrap();
        assert_eq!((started.operation.as_str(), started.objects.len(), started.bytes), ("image-create", 2, Some(data.len() as u64)));
        // The same file again: refused, nothing overwritten.
        assert_eq!(run(&mut o, &op, &snap, &job), Err(OpError::Image(ImageError::Exists(img.display().to_string()))));
        // Wipe the stick and write the image back.
        std::fs::write(&dev.0, vec![0xEE; data.len()]).unwrap();
        let back = ImageOp::Restore { target: ObjectId::new("usb"), file: img.display().to_string() };
        assert_eq!(run(&mut o, &back, &snap, &job), Ok(Outcome::Done));
        assert_eq!(std::fs::read(&dev.0).unwrap(), data, "zeros written over the old bytes too");
        assert_eq!(o.asked, ["backup usb-block", "restore usb-block", "rescan usb-block"]);
    }

    #[test]
    fn a_smaller_image_leaves_the_rest_a_bigger_one_is_refused() {
        let dev = Temp::new("sdz");
        std::fs::write(&dev.0, vec![9u8; 4096 * 3]).unwrap();
        let dir = dev.0.parent().unwrap().canonicalize().unwrap();
        let snap = machine(4096 * 3, &dir);
        let mut o = Files::default();
        o.devices.insert(ObjectId::new("usb1"), dev.0.clone());
        let small = dir.join("small.img");
        std::fs::write(&small, vec![1u8; 4096]).unwrap();
        let op = ImageOp::Restore { target: ObjectId::new("usb1"), file: small.display().to_string() };
        run(&mut o, &op, &snap, &Tracker::none()).unwrap();
        let now = std::fs::read(&dev.0).unwrap();
        assert!(now[..4096].iter().all(|&b| b == 1) && now[4096..].iter().all(|&b| b == 9));
        let big = dir.join("big.img");
        std::fs::write(&big, vec![1u8; 4096 * 4]).unwrap();
        let op = ImageOp::Restore { target: ObjectId::new("usb1"), file: big.display().to_string() };
        assert_eq!(run(&mut o, &op, &snap, &Tracker::none()), Err(OpError::Image(ImageError::TooBig { image: 4096 * 4, room: 4096 * 3 })));
        let gone = ImageOp::Restore { target: ObjectId::new("usb1"), file: dir.join("nope.img").display().to_string() };
        assert!(matches!(run(&mut o, &gone, &snap, &Tracker::none()), Err(OpError::Image(ImageError::Missing(_)))));
        let folder = ImageOp::Restore { target: ObjectId::new("usb1"), file: dir.display().to_string() };
        assert!(matches!(run(&mut o, &folder, &snap, &Tracker::none()), Err(OpError::Image(ImageError::NotFile(_)))));
        assert_eq!(o.asked, ["restore usb1", "rescan usb1"], "refusals open nothing");
    }

    #[test]
    fn a_cancelled_image_leaves_no_file() {
        use std::io::Write;
        let block = super::super::copy::BLOCK;
        let dev = Temp::new("sdz");
        let dir = dev.0.parent().unwrap().canonicalize().unwrap();
        let snap = machine(block as u64 * 3, &dir);
        // The device is a pipe: the copy waits for each block we write.
        let (reader, mut writer) = std::io::pipe().unwrap();
        let mut o = Files { pipe: Some(File::from(std::os::fd::OwnedFd::from(reader))), ..Files::default() };
        let img = dir.join("half.img");
        let (job, rx) = tracked();
        let op = ImageOp::Create { source: ObjectId::new("usb"), file: img.display().to_string() };
        let handle = std::thread::spawn(move || run(&mut o, &op, &snap, &job));
        let mut local = crate::jobs::Local::default();
        local.apply(rx.recv().unwrap());
        // Stop it the way CancelJob does, then let the first block through.
        assert!(local.cancel(&ObjectId::new("nova-disks/jobs/1")));
        // It may have stopped before reading at all: then the pipe is closed.
        let _ = writer.write_all(&vec![5u8; block]);
        assert_eq!(handle.join().unwrap(), Err(OpError::Cancelled));
        assert!(!img.exists(), "the partial image is removed");
    }

    #[test]
    fn the_image_never_goes_on_its_own_source() {
        let s = fake::server();
        let mut o = Files::default();
        let op = ImageOp::Create { source: s.drives[1].id.clone(), file: "/srv/storage/sea.img".into() };
        // /srv/storage does not exist here, so the check needs a real folder:
        // use the root, which the fake mounts on the system LV.
        assert!(run(&mut o, &op, &s, &Tracker::none()).is_err());
        let sys = ImageOp::Create { source: s.drives[0].id.clone(), file: std::env::temp_dir().join("sys.img").display().to_string() };
        assert_eq!(run(&mut o, &sys, &s, &Tracker::none()), Err(OpError::Image(ImageError::OnSource)));
        assert!(o.asked.is_empty(), "no device was opened");
    }

    #[test]
    fn an_image_pipe_is_refused_without_waiting_for_a_writer() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::time::Duration;

        let fifo = Temp::new("pipe.img");
        let name = CString::new(fifo.0.as_os_str().as_bytes()).unwrap();
        // Safety: name is a valid, terminated path in the test's folder.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let snap = machine(4096, fifo.0.parent().unwrap());
        let file = fifo.0.display().to_string();
        let ops = [
            ImageOp::Attach { file: file.clone(), read_only: true },
            ImageOp::Restore { target: ObjectId::new("usb"), file },
        ];
        for op in ops {
            let (tx, rx) = mpsc::channel();
            let snap = snap.clone();
            let handle = std::thread::spawn(move || {
                let mut o = Files::default();
                let result = run(&mut o, &op, &snap, &Tracker::none());
                tx.send((result, o.asked)).unwrap();
            });
            let result = rx.recv_timeout(Duration::from_secs(3));
            // Let the old implementation finish if it blocked in open().
            let _unblock = result.is_err().then(|| OpenOptions::new().read(true).write(true).open(&fifo.0).unwrap());
            handle.join().unwrap();
            let (result, asked) = result.expect("opening a named pipe must not wait for a writer");
            assert!(matches!(result, Err(OpError::Image(ImageError::NotFile(_)))));
            assert!(asked.is_empty());
        }
    }

    #[test]
    fn attach_opens_the_file_as_asked() {
        let f = Temp::new("a.iso");
        std::fs::write(&f.0, b"CD001").unwrap();
        let mut o = Files::default();
        let op = ImageOp::Attach { file: f.0.display().to_string(), read_only: true };
        assert_eq!(run(&mut o, &op, &Snapshot::default(), &Tracker::none()), Ok(Outcome::Created(ObjectId::new("loop7"))));
        assert_eq!(o.asked, ["loop ro=true file=true"]);
        let dir = ImageOp::Attach { file: f.0.parent().unwrap().display().to_string(), read_only: true };
        assert!(matches!(run(&mut o, &dir, &Snapshot::default(), &Tracker::none()), Err(OpError::Image(ImageError::NotFile(_)))));
    }
}
