// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Звук → «Выход и вход»: what its buttons ask of the system,
//! as [`Change`]s the control centre sends too — one path for the sheet,
//! the page and agents.

use nova_system::Change;

/// «Вернуть 100 %»: the changes that bring every stream not at full, or
/// muted, back to 100 % (which unmutes it, as the sheet's slider does).
pub(super) fn full(sound: Option<&nova_system::Sound>) -> Vec<Change> {
    let streams = sound.map(|s| s.streams.as_slice()).unwrap_or_default();
    streams.iter().filter(|s| s.volume != 100 || s.muted).map(|s| Change::StreamVolume { id: s.id, volume: 100 }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_system::PlayStream;

    #[test]
    fn back_to_full_touches_only_the_streams_that_are_not() {
        let stream = |id, volume, muted| PlayStream { id, volume, muted, name: format!("p{id}"), ..Default::default() };
        let sound = nova_system::Sound { streams: vec![stream(1, 100, false), stream(2, 30, false), stream(3, 100, true)], ..Default::default() };
        let ids: Vec<u32> = full(Some(&sound)).into_iter().map(|c| if let Change::StreamVolume { id, volume: 100 } = c { id } else { 0 }).collect();
        assert_eq!(ids, [2, 3]);
        assert!(full(None).is_empty(), "nothing known: nothing to do");
    }
}
