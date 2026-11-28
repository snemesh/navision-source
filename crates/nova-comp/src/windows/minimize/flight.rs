// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows flying into their dock icon and back out of it: the flight
//! itself (its springs, how a share of the way looks) is the shared
//! [`nova_shell_live::windows::minimize`], the one a Remote Navision client
//! flies too; here it flies the compositor's own drawing of the window
//! ([`Framed`]), drawn by [`super::snap`].

use crate::render::Framed;
use nova_anim::RectF;
use nova_shell_live::windows::minimize::{self, Placed};

pub use minimize::Way;

/// The windows flying now, each as the compositor draws it alone.
pub type Flights = minimize::Flights<Framed>;

impl Placed for Framed {
    /// The picture's own place on the desktop, shadow included.
    fn place(&self) -> RectF {
        RectF::new(self.origin.0 as f32, self.origin.1 as f32, self.size.0, self.size.1)
    }
}
