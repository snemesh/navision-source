// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a virtual monitor shows, read back on request ([`Backend::read_back`],
//! `nova-ctl scanout`): the frame it composed, copied from its buffer when
//! its next frame is drawn — one is drawn for it when nothing else is due.
//! `--screenshot` does the same once, at a deadline, and stops NovaOS; a
//! check asks for this when it has done what it looks at, and NovaOS runs on.
//!
//! [`Backend::read_back`]: crate::backend::Backend::read_back

use crate::backend::ReadBack;
use nova_core::OutputId;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            gles::{GlesRenderer, GlesTarget},
            ExportMem,
        },
    },
    utils::{Physical, Rectangle, Size},
};

/// A read-back's picture: its size and RGBA rows, or why there is none.
pub(super) type Picture = Result<(Size<i32, Physical>, Vec<u8>), String>;

/// The read-backs waiting for their monitor's next frame.
#[derive(Default)]
pub(super) struct ReadBacks {
    asked: Vec<(OutputId, ReadBack)>,
}

impl ReadBacks {
    pub(super) fn ask(&mut self, output: OutputId, done: ReadBack) {
        self.asked.push((output, done));
    }

    /// A read-back waits for `output`'s next frame: it is drawn even with
    /// nothing new on it.
    pub(super) fn asks_on(&self, output: OutputId) -> bool {
        self.asked.iter().any(|(o, _)| *o == output)
    }

    /// The read-backs of `output`, answered with `picture`.
    pub(super) fn answer(&mut self, output: OutputId, picture: &Picture) -> Vec<(ReadBack, Picture)> {
        let (mine, rest) = std::mem::take(&mut self.asked).into_iter().partition(|(o, _)| *o == output);
        self.asked = rest;
        mine.into_iter().map(|(_, done): (OutputId, ReadBack)| (done, picture.clone())).collect()
    }

    /// The read-backs of monitors no longer plugged in, answered with why.
    pub(super) fn orphans(&mut self, plugged: &[OutputId]) -> Vec<(ReadBack, Picture)> {
        let (gone, rest) = std::mem::take(&mut self.asked).into_iter().partition(|(o, _)| !plugged.contains(o));
        self.asked = rest;
        gone.into_iter().map(|(_, done): (OutputId, ReadBack)| (done, Err("the monitor was unplugged".to_string()))).collect()
    }
}

/// The RGBA rows of the frame just drawn into `framebuffer`, `phys` in size.
pub(super) fn copy(renderer: &mut GlesRenderer, framebuffer: &GlesTarget<'_>, phys: (i32, i32)) -> Picture {
    let mapping = renderer.copy_framebuffer(framebuffer, Rectangle::from_size(phys.into()), Fourcc::Abgr8888);
    let mapping = mapping.map_err(|e| format!("reading the frame back: {e:?}"))?;
    let pixels = renderer.map_texture(&mapping).map_err(|e| format!("mapping the frame: {e:?}"))?;
    Ok((phys.into(), pixels.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::{Picture, ReadBacks};
    use crate::backend::ReadBack;
    use nova_core::OutputId;

    fn asked() -> ReadBack {
        Box::new(|_, _| {})
    }

    #[test]
    fn a_read_back_waits_for_its_own_monitor() {
        let (one, two) = (OutputId(1), OutputId(2));
        let mut r = ReadBacks::default();
        r.ask(one, asked());
        r.ask(two, asked());
        r.ask(one, asked());
        assert!(r.asks_on(one) && r.asks_on(two));
        let picture: Picture = Ok(((2, 1).into(), vec![0; 8]));
        let answered = r.answer(one, &picture);
        assert_eq!(answered.len(), 2, "both of the first monitor's, with its picture");
        assert!(answered.iter().all(|(_, p)| p.as_ref().is_ok_and(|(_, rgba)| rgba.len() == 8)));
        assert!(!r.asks_on(one) && r.asks_on(two), "the other monitor's waits on");
    }

    #[test]
    fn an_unplugged_monitor_answers_why() {
        let mut r = ReadBacks::default();
        r.ask(OutputId(3), asked());
        r.ask(OutputId(1), asked());
        let gone = r.orphans(&[OutputId(1)]);
        assert_eq!(gone.len(), 1);
        assert!(gone[0].1.as_ref().is_err_and(|why| why.contains("unplugged")));
        assert!(r.asks_on(OutputId(1)) && !r.asks_on(OutputId(3)));
    }
}
