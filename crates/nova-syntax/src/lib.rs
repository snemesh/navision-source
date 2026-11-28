// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Syntax for NovaOS on tree-sitter — the parser Zed, Helix and Neovim
//! highlight with: which language a file is in (`lang`), and what each
//! piece of its text is (`highlight`), languages inside languages
//! included (CSS and JS in HTML, code blocks and inline text in
//! Markdown). Grammars are compiled in; a language's queries load the
//! first time it is wanted (`config`). A big text keeps its tree between
//! edits and is coloured only where it shows (`tracker`). Pure: the
//! caller runs it on a thread of its own. The kinds and their palette
//! are `nova-highlight`'s, the same as Помощник's code blocks have.

mod config;
mod highlight;
mod kind;
mod lang;
mod tracker;

pub use highlight::{highlight, Highlights, Runs};
pub use kind::Kind;
pub use nova_highlight::{paint, Ink, Paint};
pub use lang::Lang;
pub use tracker::Tracker;
