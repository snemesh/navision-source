// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Evals of what Помощник's models are told (`nova-eval`, `docs/EVALS.md`).
//!
//! A unit test cannot say whether a model follows an instruction: its
//! answer changes from run to run, and a small change of words can move
//! it. An eval runs a real model on this build's real texts — the
//! dispatcher's instructions and the descriptions of its tools — over
//! cases that reproduce real mistakes, and scores what it did.
//!
//! - [`case`]: the cases, as data.
//! - [`world`] and [`serve`]: a stand-in nova-agentd with the case's
//!   tasks, on the socket the real `nova-dispatch` talks to.
//! - [`texts`]: the instructions and updates, from this build's
//!   `nova-agentd texts`, never copied.
//! - [`agent`]: the model under test, through its CLI as NovaOS runs it.
//! - [`grade`], [`run`], [`report`]: a sample's checks, its run, the summary.
//! - [`desk`]: the desk eval — tasks in the user's words done through
//!   `nova-mcp` on a NovaOS sandbox and checked by NovaOS's own state, in
//!   the work manner and a person's (`nova-eval --desk`); [`mcp`] is its
//!   client of `nova-mcp`.
//! - [`quick`]: the quick voice's own eval (`--quick`): a live phrase where
//!   one is due, silence where not.
//!
//! Evals spend the subscription (or a model server's time), so CI only
//! builds them and tests their logic; they are run by hand or at night.

pub mod agent;
pub mod case;
pub mod desk;
pub mod follow;
pub mod grade;
pub mod mcp;
pub mod quick;
pub mod quick_replay;
pub mod report;
pub mod run;
pub mod scribe;
pub mod serve;
pub mod texts;
pub mod observe;
pub mod only;
pub mod whom;
pub mod world;
