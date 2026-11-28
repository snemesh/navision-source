// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pending transcript: the one immutable object the person is asked about and the only source of what is signed.
use nova_phone::trust::{digest, Grants, Id, Receipt};

/// Everything the protected window shows, built by the authority from values it checked itself. The caller's
/// candidate data never reach the window or the receipt except through this object (review 569, blocker 1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    /// Digest of the offer this pairing answers.
    pub offer: Id,
    pub transcript: Id,
    /// The six digits the person compares with the phone.
    pub code: u32,
    /// The device's name as it signed it.
    pub name: String,
    pub device: Id,
    /// The device is already registered: this replaces its keys and grants.
    pub replaces: bool,
    pub link: Id,
    pub request: Id,
    /// Key id of the human-decision key, if the device has one.
    pub decision: Option<Id>,
    pub grants: Grants,
    pub declaration: Id,
    /// [`crate::View::state`] (from [`crate::Registry::view`]) when the object was built.
    pub state: u64,
    /// Unix seconds: the offer's end, after which no answer signs anything.
    pub expires: u64,
}

fn text(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u32).to_be_bytes());
    out.extend(s.as_bytes());
}

impl Pending {
    /// What the question to the person names and the answer must repeat. Every field is under it, each with a
    /// fixed width or its length in front.
    pub fn digest(&self) -> Id {
        let mut raw = b"NAVISION-CONNECT-PAIR-PENDING\0".to_vec();
        for id in [&self.offer, &self.transcript, &self.device, &self.link, &self.request, &self.declaration] { raw.extend(id); }
        raw.extend(self.code.to_be_bytes());
        text(&mut raw, &self.name);
        raw.push(u8::from(self.replaces));
        match &self.decision {
            Some(id) => { raw.push(1); raw.extend(id); }
            None => raw.push(0),
        }
        raw.extend(self.grants.revision.to_be_bytes());
        raw.extend((self.grants.projects.len() as u32).to_be_bytes());
        for project in &self.grants.projects { text(&mut raw, project); }
        raw.extend([u8::from(self.grants.say), u8::from(self.grants.decide)]);
        raw.extend(self.state.to_be_bytes());
        raw.extend(self.expires.to_be_bytes());
        digest(&raw)
    }

    /// The receipt says exactly what this object showed: same pairing, device, keys in their roles and grants.
    pub fn covers(&self, receipt: &Receipt) -> bool {
        receipt.transcript == self.transcript && receipt.device == self.device && receipt.declaration == self.declaration
            && receipt.link == self.link && receipt.request == self.request && receipt.decision == self.decision
            && receipt.grants == self.grants
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending() -> Pending {
        Pending {
            offer: [1; 32], transcript: [2; 32], code: 123_456, name: "iPhone".into(), device: [3; 32], replaces: false,
            link: [4; 32], request: [5; 32], decision: Some([6; 32]),
            grants: Grants { revision: 1, projects: vec!["alpha".into(), "beta".into()], say: true, decide: true },
            declaration: [7; 32], state: 9, expires: 100,
        }
    }

    #[test]
    fn every_field_moves_the_digest() {
        let base = pending();
        type Change = fn(&mut Pending);
        let changes: [Change; 17] = [
            |p| p.offer[0] ^= 1, |p| p.transcript[0] ^= 1, |p| p.code += 1, |p| p.name.push('x'), |p| p.device[0] ^= 1,
            |p| p.replaces = true, |p| p.link[0] ^= 1, |p| p.request[0] ^= 1, |p| p.decision = None,
            |p| p.decision = Some([8; 32]), |p| p.grants.revision += 1, |p| p.grants.projects.push("gamma".into()),
            |p| p.grants.say = false, |p| p.grants.decide = false, |p| p.declaration[0] ^= 1, |p| p.state += 1, |p| p.expires += 1,
        ];
        let mut seen = vec![base.digest()];
        for change in changes {
            let mut p = base.clone();
            change(&mut p);
            assert!(!seen.contains(&p.digest()));
            seen.push(p.digest());
        }
        // Two project lists that concatenate to the same letters are different lists.
        let (mut a, mut b) = (base.clone(), base.clone());
        a.grants.projects = vec!["ab".into(), "c".into()];
        b.grants.projects = vec!["a".into(), "bc".into()];
        assert_ne!(a.digest(), b.digest());
    }
}
