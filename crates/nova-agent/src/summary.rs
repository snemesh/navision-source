// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Итог» of a chat, as the service asks a copy of its conversation for
//! it: the built-in text ([`DEFAULT_PROMPT`]) and how much of the user's
//! own text (Settings → Помощник → «Итог чата», kept as
//! [`crate::roles::RoleModels::summary_prompt`]) is taken.

/// The built-in text of «Итог», when the user wrote none (Settings →
/// Помощник → «Итог чата», which offers it as a start). The card (`nova-brain`'s `summary`) reads its
/// shape: the lead with no heading, the sections, the last `VERDICT:` line.
pub const DEFAULT_PROMPT: &str = "Summarize this whole conversation for the user, who is coming back to it after a break and will not reread it. \
Answer in the language the user speaks in it. Be concrete, with no filler: no preamble, no retelling of how the work went, \
nothing like \"In this conversation\". Headings are words of the user's language (in Russian: «Сделано», «Проблемы», \
«Дальше»), never English ones in a chat in another language. Use exactly this Markdown shape:\n\
1. First, with no heading, the outcome in plain sentences: one for a simple chat, two or three for a complex one.\n\
2. A section \"## Done\": at most 5 bullets, each one line of at most 15 words naming what exactly \
was done (the PR, file, command or setting).\n\
3. A section \"## Problems\", only if there were any: at most 3 bullets of at most 15 words, each a problem and whether it is solved.\n\
4. A section \"## Next\", only if something is left: what is next or waits for the user.\n\
5. The last line, its first word in English exactly: \"VERDICT: close — <reason>\" when the work is finished and nothing is \
left (merged, installed, cleaned up); \"VERDICT: wait — <reason>\" when it waits for the user or for something running \
(CI, a merge train, a review); \"VERDICT: open — <reason>\" when the work is not finished. The reason: a few words in the \
user's language.\n\
Do nothing and call no tools; answer only with the summary.";

/// The most characters of the user's own text: it goes with every
/// summary, and a page of text would only waste the service model's reading.
pub const MAX: usize = 4000;

#[cfg(test)]
mod tests {
    #[test]
    fn the_built_in_text_asks_for_the_shape_the_card_reads() {
        for part in ["no heading", "## Done", "## Problems", "## Next", "VERDICT: close", "VERDICT: wait", "VERDICT: open", "call no tools"] {
            assert!(super::DEFAULT_PROMPT.contains(part), "{part}");
        }
        assert!(super::DEFAULT_PROMPT.chars().count() < super::MAX);
    }
}
