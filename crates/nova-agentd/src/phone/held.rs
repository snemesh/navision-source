// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The exclusive `flock` of a store's one owner, given back the moment the owner ends.
//!
//! A `flock` belongs to the open file, not to the descriptor: every process forked while the owner lived holds a copy
//! of it until its `exec` (`O_CLOEXEC`) or exit, so closing the owner's descriptor alone leaves the lock taken for as
//! long as such a child takes to get there — and the next owner, opening right after, is told the store is busy
//! (#1995: a neighbouring thread that starts a program is enough). So an owner that ends unlocks the file itself,
//! which frees it for every copy at once. An owner that dies without ending is unlocked by the kernel, when the last
//! copy is gone.

use std::{fs::File, io, os::fd::AsRawFd};

/// The lock file of a store, locked exclusively while this value lives.
pub(crate) struct Held(File);

impl Held {
    /// Takes the lock without waiting: `WouldBlock` when another owner holds it.
    pub(crate) fn take(lock: File) -> io::Result<Self> {
        flock(&lock, libc::LOCK_EX | libc::LOCK_NB)?;
        Ok(Self(lock))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // Nothing to do about a failure: closing the descriptor, which follows, is all that is left.
        let _ = flock(&self.0, libc::LOCK_UN);
    }
}

/// `flock(2)`, again when a signal cut it.
fn flock(file: &File, how: libc::c_int) -> io::Result<()> {
    loop {
        // SAFETY: flock on a descriptor `file` owns for the call.
        if unsafe { libc::flock(file.as_raw_fd(), how) } == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::Path;

    /// A child process forked now, holding a copy of every descriptor this process has open, until this value is
    /// dropped: what a neighbouring test that starts a program leaves behind between its `fork` and `exec`, held still.
    /// The child lives until the parent writes it a byte, not for a time a loaded machine would overrun — and not until
    /// the pipe closes: two such children forked by two tests at once would each hold the other's pipe open.
    pub(crate) struct ForkedCopy {
        child: libc::pid_t,
        release: libc::c_int,
    }

    impl ForkedCopy {
        pub(crate) fn now() -> Self {
            let mut pipe = [0; 2];
            // SAFETY: a pipe into an array of two descriptors.
            assert_eq!(unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) }, 0, "pipe");
            // SAFETY: the child only closes, reads and exits (async-signal-safe), touching nothing else of the parent's.
            let child = unsafe { libc::fork() };
            if child == 0 {
                // SAFETY: as above; `read` returns with the parent's byte (or at once, if the parent is gone).
                unsafe {
                    libc::close(pipe[1]);
                    let mut byte = 0u8;
                    libc::read(pipe[0], (&raw mut byte).cast(), 1);
                    libc::_exit(0);
                }
            }
            assert!(child > 0, "fork");
            // SAFETY: the parent's own copy of the read end.
            unsafe { libc::close(pipe[0]) };
            Self { child, release: pipe[1] }
        }
    }

    impl Drop for ForkedCopy {
        fn drop(&mut self) {
            // SAFETY: our write end, a byte of ours and our child, which exits on reading it.
            unsafe {
                libc::write(self.release, (&raw const self.child).cast(), 1);
                libc::close(self.release);
                libc::waitpid(self.child, std::ptr::null_mut(), 0);
            }
        }
    }

    fn lock_file(dir: &Path) -> File {
        File::options().create(true).truncate(false).write(true).open(dir.join("lock")).unwrap()
    }

    #[test]
    fn a_second_owner_is_refused_while_the_first_lives_and_let_in_once_it_ended() {
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let first = Held::take(lock_file(&dir)).unwrap();
        let refused = Held::take(lock_file(&dir)).err().expect("the lock is exclusive");
        assert_eq!(refused.kind(), io::ErrorKind::WouldBlock);
        drop(first);
        drop(Held::take(lock_file(&dir)).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The race of #1995 itself, held still: a child forked while the owner lived keeps a copy of the locked file
    /// after the owner ended. Without the unlock in `drop` the next owner gets `WouldBlock` until the child is gone.
    #[test]
    fn an_owner_that_ended_leaves_no_lock_with_a_child_forked_while_it_lived() {
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let first = Held::take(lock_file(&dir)).unwrap();
        let copy = ForkedCopy::now();
        drop(first);
        let second = Held::take(lock_file(&dir)).expect("the owner that ended gave the lock back itself");
        // And the copy does not weaken the next owner's lock: it is a copy of the old, unlocked file.
        assert!(Held::take(lock_file(&dir)).is_err(), "the lock is exclusive");
        drop((second, copy));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
