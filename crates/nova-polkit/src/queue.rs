// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Requests one at a time: polkit may ask again while the user still
//! answers the first one (two apps, or one app twice); the others wait in
//! order, and a cancelled one leaves wherever it is.

use std::collections::VecDeque;

/// What a cancel found.
#[derive(Debug, PartialEq, Eq)]
pub enum Removed<T> {
    /// The request being answered: the caller ends it.
    Current,
    /// A waiting one, taken out.
    Waiting(T),
    None,
}

/// The request being answered and the ones after it, by key (polkit's cookie).
#[derive(Debug)]
pub struct Queue<T> {
    current: Option<(String, T)>,
    waiting: VecDeque<(String, T)>,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self { current: None, waiting: VecDeque::new() }
    }
}

impl<T> Queue<T> {
    /// Adds a request; returns whether it is the current one now (nothing
    /// was being answered).
    pub fn push(&mut self, key: String, item: T) -> bool {
        if self.current.is_none() {
            self.current = Some((key, item));
            true
        } else {
            self.waiting.push_back((key, item));
            false
        }
    }

    pub fn current(&self) -> Option<&T> {
        self.current.as_ref().map(|(_, t)| t)
    }

    pub(crate) fn current_mut(&mut self) -> Option<&mut T> {
        self.current.as_mut().map(|(_, t)| t)
    }

    pub(crate) fn current_key(&self) -> Option<&str> {
        self.current.as_ref().map(|(k, _)| k.as_str())
    }

    /// How many wait behind the current one.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// The current request is over: it is returned, and the next one becomes current.
    pub fn finish(&mut self) -> Option<T> {
        let done = self.current.take().map(|(_, t)| t);
        self.current = self.waiting.pop_front();
        done
    }

    /// polkit cancelled the request with `key`.
    pub fn cancel(&mut self, key: &str) -> Removed<T> {
        if self.current_key() == Some(key) {
            return Removed::Current;
        }
        match self.waiting.iter().position(|(k, _)| k == key) {
            Some(i) => self.waiting.remove(i).map_or(Removed::None, |(_, t)| Removed::Waiting(t)),
            None => Removed::None,
        }
    }

    /// Everything, current first (the agent stops).
    pub fn drain(&mut self) -> Vec<T> {
        self.current.take().into_iter().chain(self.waiting.drain(..)).map(|(_, t)| t).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_take_turns() {
        let mut q = Queue::default();
        assert!(q.push("a".into(), 1));
        assert!(!q.push("b".into(), 2));
        assert!(!q.push("c".into(), 3));
        assert_eq!((q.current(), q.waiting()), (Some(&1), 2));
        assert_eq!(q.finish(), Some(1));
        assert_eq!(q.current_key(), Some("b"));
        assert_eq!(q.finish(), Some(2));
        assert_eq!(q.finish(), Some(3));
        assert_eq!(q.finish(), None);
        assert!(q.push("d".into(), 4), "empty again: the next one shows at once");
    }

    #[test]
    fn a_cancel_finds_the_request_wherever_it_is() {
        let mut q = Queue::default();
        q.push("a".into(), 1);
        q.push("b".into(), 2);
        q.push("c".into(), 3);
        assert_eq!(q.cancel("b"), Removed::Waiting(2));
        assert_eq!(q.cancel("a"), Removed::Current, "the caller ends the shown one");
        assert_eq!(q.current(), Some(&1));
        assert_eq!(q.cancel("zzz"), Removed::None);
        assert_eq!(q.drain(), vec![1, 3]);
        assert_eq!(q.current(), None);
    }
}
