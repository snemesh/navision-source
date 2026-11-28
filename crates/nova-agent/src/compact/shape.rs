// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a digest keeps of a conversation, by whose it is: the dispatcher's
//! talk keeps decisions, the user's requirements, open questions and the
//! tasks and promises ([`DISPATCHER`]); a chat's or task's work keeps its
//! goal, what was done, its branch and PR and what was checked
//! ([`WORK`]). The way it is made and checked is the same ([`super::prompt`],
//! [`super::digest::check`]): only the words to the model and the kinds
//! asked differ, so another kind of conversation is another `Shape`.

/// The kinds a digest of a conversation keeps, and what the model is told of it.
pub struct Shape {
    /// The kinds of open points asked ([`super::digest::KINDS`]), in order.
    pub kinds: &'static [char],
    /// Who talks in the conversation.
    pub about: &'static str,
    /// What each kind of point holds.
    pub guide: &'static str,
}

/// The dispatcher's conversation with the user.
pub const DISPATCHER: Shape = Shape {
    kinds: &['D', 'P', 'Q', 'T'],
    about: "a long conversation between a user and their assistant (the dispatcher of NovaOS, which talks with the user, often by \
            voice, and hands work to background tasks)",
    guide: "Decisions: what was decided and why, what was rejected and why. Preferences and requirements: what the user wants or \
            forbids, word for word when it matters («не трогай X», «только по-русски»). Open questions: asked and not answered yet, \
            by either side. Tasks and promises: work started (its task number), what was promised to the user, what waits for whom.",
};

/// A chat's or a task's work: an agent that reads, changes and checks code
/// and the system for the user or for a dispatcher.
pub const WORK: Shape = Shape {
    kinds: &['G', 'D', 'P', 'W', 'Q', 'B', 'V'],
    about: "a long working session of an agent in NovaOS (a chat with the user or a task a dispatcher started): it reads, changes \
            and checks code and the system",
    guide: "Goal: what the work is for and what counts as done. Preferences and requirements: what the user or the dispatcher wants \
            or forbids, word for word when it matters («метку train не ставить», «не перезапускать NovaOS»). Decisions: what was \
            decided and why, what was rejected and why. Done so far: what was changed (files, functions, commands, settings) and \
            with what result. Open questions: what is asked and not answered, what is left to do, what blocks it. Branch, PR and \
            commits: the folder or worktree, the branch, commits, PR and issue numbers and their state. Verified: what was \
            tested or checked and how (which tests, scripts, by hand), with what result, and what was not checked.",
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compact::digest::kind_of;

    #[test]
    fn every_kind_asked_is_one_the_digest_reads() {
        for shape in [&DISPATCHER, &WORK] {
            assert!(shape.kinds.iter().all(|k| kind_of(*k).is_some()));
            assert!(shape.kinds.iter().all(|k| shape.guide.contains(kind_of(*k).unwrap().heading.split(' ').next().unwrap())), "{}", shape.about);
        }
    }
}
