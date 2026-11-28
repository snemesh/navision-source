// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Programs being removed: the part of the system state that `nova-sysd`'s
//! package source keeps while apt, snap or flatpak removes one.

pub use nova_packages::{Origin, Package};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Packages {
    /// The removal under way, if one is.
    pub removal: Option<Removal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Removal {
    pub package: Package,
    /// How far along, when the package manager tells (apt does).
    #[serde(default)]
    pub percent: Option<u8>,
}

impl Packages {
    /// A removal asked: it shows at once, unless another one is under way
    /// (it waits for that one).
    pub fn ask(&mut self, package: Package) {
        if self.removal.is_none() {
            self.removal = Some(Removal { package, percent: None });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removal_waits_for_the_one_under_way() {
        let mut p = Packages::default();
        p.ask(Package::new(Origin::Apt, "xterm"));
        p.removal.as_mut().unwrap().percent = Some(40);
        p.ask(Package::new(Origin::Snap, "code"));
        assert_eq!(p.removal, Some(Removal { package: Package::new(Origin::Apt, "xterm"), percent: Some(40) }));
    }
}
