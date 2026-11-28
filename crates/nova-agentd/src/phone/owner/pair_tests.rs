// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::phone::owner::{tls::Transport, tls_client::{config, transport_key, Phone}};
use nova_phone::transport::ALPN;
use std::{io::{Read, Write}, sync::atomic::{AtomicUsize, Ordering}};

#[derive(Default)]
struct Fake { commits: AtomicUsize, reveals: AtomicUsize }
impl Authority for Fake {
    fn declaration(&self) -> Result<Vec<u8>, Refused> { Ok(vec![0xd0; 8]) }
    fn commit(&self, _: &[u8]) -> Result<Vec<u8>, Refused> { self.commits.fetch_add(1, Ordering::SeqCst); Ok(vec![0x0e; 8]) }
    fn reveal(&self, _: &Id, _: &[u8]) -> Result<Vec<u8>, Refused> { self.reveals.fetch_add(1, Ordering::SeqCst); Ok(vec![]) }
    fn again(&self, _: &Id, _: &[u8]) -> Result<Vec<u8>, Refused> { Ok(vec![]) }
    fn confirm(&self, _: &[u8]) -> Result<u32, Refused> { Ok(1) }
}

fn commit(offer: u8) -> Vec<u8> { Commit { offer: [offer; 32], commitment: [9; 32] }.encode().unwrap() }

/// The owner's end of one pairing connection whose phone writes `frames`, then reads until the end.
fn run(frames: Vec<Vec<u8>>) -> (Ended, Fake, Vec<u8>) {
    let transport = Transport::new(&transport_key()).unwrap();
    let (a, b) = UnixStream::pair().unwrap();
    let spki = transport.spki;
    let phone = thread::spawn(move || {
        let mut p = Phone::open(a, config(spki, ALPN)).unwrap();
        let s = p.stream_for_tests();
        for f in &frames { s.write_all(&(f.len() as u32).to_be_bytes()).unwrap(); s.write_all(f).unwrap(); }
        s.flush().unwrap();
        let mut got = vec![];
        let _ = s.read_to_end(&mut got);
        got
    });
    let raw = Arc::new(b.try_clone().unwrap());
    let mut channel = Channel::new(b, &transport).unwrap();
    channel.handshake().unwrap();
    let first = channel.read_frame(MAX_FRAME).unwrap();
    let (slots, fake) = (Slots::default(), Fake::default());
    let ended = serve(&mut channel, &raw, &first, &slots, &fake, || Ok(()));
    assert_eq!(slots.count(), 0, "the slot is free after the connection");
    drop(channel);
    (ended, fake, phone.join().unwrap())
}

#[test]
fn the_first_frame_is_only_a_commit_and_the_second_only_the_reveal() {
    let (ended, fake, _) = run(vec![vec![1, 2, 3]]);
    assert_eq!(ended, Ended::Grammar("the first pairing frame is only a Commit"));
    assert_eq!(fake.commits.load(Ordering::SeqCst), 0, "nothing reached the authority");
    // A valid commit, then something that is not this offer's reveal: the declaration and nonce went out, no reveal.
    let (ended, fake, got) = run(vec![commit(1), commit(1)]);
    assert!(matches!(ended, Ended::Grammar(_)), "{ended:?}");
    assert_eq!((fake.commits.load(Ordering::SeqCst), fake.reveals.load(Ordering::SeqCst)), (1, 0));
    assert_eq!(got, [vec![0, 0, 0, 8], vec![0xd0; 8], vec![0, 0, 0, 8], vec![0x0e; 8]].concat(), "O1 then O2, framed");
}

#[test]
fn one_connection_per_offer_newest_wins_and_four_offers_at_most() {
    let slots = Slots::default();
    let (a, _a) = UnixStream::pair().unwrap();
    let a = Arc::new(a);
    let first = slots.take([1; 32], a.clone()).unwrap();
    let (b, _b) = UnixStream::pair().unwrap();
    let second = slots.take([1; 32], Arc::new(b)).unwrap();
    assert_eq!((&*a).write(&[0]).map_err(|e| e.kind()), Err(io::ErrorKind::BrokenPipe), "the older connection was shut");
    drop(first);
    assert_eq!(slots.count(), 1, "the superseded slot does not free the newer one");
    let held: Vec<_> = (2..=4).map(|n| slots.take([n; 32], Arc::new(UnixStream::pair().unwrap().0)).unwrap()).collect();
    assert!(slots.take([5; 32], Arc::new(UnixStream::pair().unwrap().0)).is_none(), "a fifth offer is refused");
    drop(held);
    drop(second);
    assert_eq!(slots.count(), 0);
}

#[test]
fn the_deadline_shuts_the_socket_and_a_renewal_moves_it() {
    let (a, mut b) = UnixStream::pair().unwrap();
    let deadline = Deadline::start(Arc::new(a), Duration::from_secs(3600)).unwrap();
    deadline.renew(Duration::from_millis(20));
    let mut byte = [0; 1];
    assert_eq!(b.read(&mut byte).unwrap(), 0, "shut by the deadline: the peer reads the end");
    drop(deadline);
    // A deadline dropped before it falls shuts nothing.
    let (a, b) = UnixStream::pair().unwrap();
    drop(Deadline::start(Arc::new(a.try_clone().unwrap()), Duration::from_secs(3600)).unwrap());
    b.set_nonblocking(true).unwrap();
    assert_eq!((&b).read(&mut byte).map_err(|e| e.kind()), Err(io::ErrorKind::WouldBlock));
    drop(a);
}
