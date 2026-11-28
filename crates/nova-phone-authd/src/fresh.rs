// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Randomness from the kernel's CSPRNG (`getrandom(2)`), the production [`Fresh`]: no other source, ever.
use crate::ports::Fresh;
use nova_phone::trust::{Id, Result};

/// `getrandom(2)` without flags: it blocks only until the kernel's pool is first seeded at boot, then never.
#[derive(Clone, Copy, Debug, Default)]
pub struct Kernel;

/// Fills `out` from the kernel. `Err` when the call is unavailable or fails: there is no weaker fallback.
pub(crate) fn fill(out: &mut [u8]) -> Result<()> {
    let mut at = 0;
    while at < out.len() {
        let rest = &mut out[at..];
        // SAFETY: the pointer and length name the live, writable rest of `out`.
        let got = unsafe { libc::getrandom(rest.as_mut_ptr().cast(), rest.len(), 0) };
        if got < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted { continue; }
            return Err("kernel randomness unavailable");
        }
        at += got as usize;
    }
    Ok(())
}

impl Fresh for Kernel {
    fn fresh(&mut self) -> Result<Id> {
        let mut value = [0; 32];
        fill(&mut value)?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_full_width_and_do_not_repeat() {
        let mut kernel = Kernel;
        let values: std::collections::BTreeSet<Id> = (0..64).map(|_| kernel.fresh().unwrap()).collect();
        assert_eq!(values.len(), 64);
        assert!(!values.contains(&[0; 32]));
    }
}
