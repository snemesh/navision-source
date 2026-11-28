// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which items of a listing are selected: one bit per item, by its index
//! in the listing, so the selection stays on the same items whatever the
//! search or the order shows, and selecting a million of them is a few
//! thousand words.

/// A set of item indices.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Bits {
    words: Vec<u64>,
    count: usize,
}

impl Bits {
    pub fn contains(&self, i: u32) -> bool {
        self.words.get(i as usize / 64).is_some_and(|w| w >> (i % 64) & 1 == 1)
    }

    pub fn insert(&mut self, i: u32) {
        let w = i as usize / 64;
        if w >= self.words.len() {
            self.words.resize(w + 1, 0);
        }
        let bit = 1u64 << (i % 64);
        if self.words[w] & bit == 0 {
            self.words[w] |= bit;
            self.count += 1;
        }
    }

    pub fn remove(&mut self, i: u32) -> bool {
        let w = i as usize / 64;
        let bit = 1u64 << (i % 64);
        match self.words.get_mut(w) {
            Some(word) if *word & bit != 0 => {
                *word &= !bit;
                self.count -= 1;
                true
            }
            _ => false,
        }
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn clear(&mut self) {
        self.words.clear();
        self.count = 0;
    }

    /// Every index below `n`.
    pub fn fill(&mut self, n: usize) {
        self.words = vec![u64::MAX; n / 64];
        if !n.is_multiple_of(64) {
            self.words.push((1u64 << (n % 64)) - 1);
        }
        self.count = n;
    }

    /// The indices, ascending.
    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.words.iter().enumerate().flat_map(|(w, &word)| {
            let mut word = word;
            std::iter::from_fn(move || {
                (word != 0).then(|| {
                    let b = word.trailing_zeros();
                    word &= word - 1;
                    w as u32 * 64 + b
                })
            })
        })
    }

    /// The same items under new indices (`to`, [`crate::listing::NONE`]
    /// for items that went away).
    pub fn remapped(&self, to: &[u32]) -> Bits {
        let mut out = Bits::default();
        for i in self.iter() {
            if let Some(&j) = to.get(i as usize).filter(|&&j| j != crate::listing::NONE) {
                out.insert(j);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_count_and_walk_their_indices() {
        let mut b = Bits::default();
        b.insert(3);
        b.insert(200);
        b.insert(3);
        assert_eq!((b.len(), b.iter().collect::<Vec<_>>()), (2, vec![3, 200]));
        assert!(b.remove(3) && !b.remove(3) && !b.contains(3) && b.contains(200));
        b.fill(130);
        assert_eq!((b.len(), b.iter().last()), (130, Some(129)));
        assert_eq!(b.remapped(&[5, crate::listing::NONE]).iter().collect::<Vec<_>>(), [5], "beyond `to` and gone items drop");
    }
}
