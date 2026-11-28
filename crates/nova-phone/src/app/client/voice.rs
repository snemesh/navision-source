// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claiming the talk lease of a session (plan R8): the signed `Intent::Talk` with its fresh challenge and proof on
//! one connection. After `claim` returns, the same connection carries the voice frames: the first the owner sends is
//! `voice::Down::Lease`; the caller's transport moves `voice::Up`/`voice::Down` bodies (4-byte length frames) and the
//! core encodes and decodes them. The connection's end is the lease's end; a new lease is a new connection.
use super::*;

pub fn claim(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, target: Target) -> Done<()> {
    prove(device, signer, fresh, conn, &Intent::Talk { target }, None).map(drop)
}
