// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A tool's output shown in part to a model that judges a turn (the
//! scribe, the observers): its first and last lines within a budget of
//! characters, the lines left out between them counted in a marker, so the
//! reader knows the middle was there and was not shown.
//!
//! Why (#2040, 22–23.11): the observers were shown one line of each output
//! (the scribe its first, «Честность отчёта» its last). A list of four
//! merged PRs or of four files read as «it showed only #2062» or «ls showed
//! only clippy.log», and the dispatcher was woken again and again over
//! facts its command had returned whole.

/// How the facts say that lines were left out between the start and the end.
pub fn skipped(lines: usize) -> String {
    format!("… {lines} lines skipped …")
}

/// What a reader of excerpts is told about them: the part not shown is not missing.
pub const PARTIAL: &str = "A long output of a call is shown in part: its first and last lines, with «… N lines skipped …» \
where lines were left out and «…» where a line was cut. What is left out is not missing: the call returned it whole. A fact \
that may be in the part left out is one you cannot see, not one the call did not show — never say it is unshown, unchecked \
or that the call returned only the lines you see.";

/// `text` within about `chars` characters: whole when it fits, else its
/// first lines (up to half the budget) and its last (the rest), with
/// [`skipped`] between them; a single line too long keeps its start and end.
/// Empty lines at its edges are dropped.
pub fn head_tail(text: &str, chars: usize) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let Some(first) = lines.iter().position(|l| !l.trim().is_empty()) else { return String::new() };
    let last = lines.iter().rposition(|l| !l.trim().is_empty()).unwrap_or(first);
    let lines = &lines[first..=last];
    let len = |l: &str| l.chars().count() + 1;
    if lines.iter().map(|l| len(l)).sum::<usize>() <= chars + 1 {
        return lines.join("\n");
    }
    let half = chars / 2;
    if let [line] = lines {
        return format!("{}{}", crate::cut(line, half), end_of(line, chars - half));
    }
    let (mut head, mut used, mut from) = (Vec::new(), 0, 0);
    while from < lines.len() && used + len(lines[from]) <= half {
        used += len(lines[from]);
        head.push(lines[from].to_string());
        from += 1;
    }
    if head.is_empty() {
        head.push(crate::cut(lines[0], half));
        used = half;
        from = 1;
    }
    let (mut tail, mut to, mut room) = (Vec::new(), lines.len(), chars.saturating_sub(used));
    while to > from && len(lines[to - 1]) <= room {
        room -= len(lines[to - 1]);
        tail.push(lines[to - 1].to_string());
        to -= 1;
    }
    if tail.is_empty() && to > from {
        tail.push(end_of(lines[to - 1], room.max(chars - half)));
        to -= 1;
    }
    tail.reverse();
    let left_out = to - from;
    let middle = (left_out > 0).then(|| skipped(left_out));
    head.into_iter().chain(middle).chain(tail).collect::<Vec<_>>().join("\n")
}

/// The last `max` characters of `text`, with «…» ahead of them when it was longer.
fn end_of(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max {
        return text.to_string();
    }
    let from = text.char_indices().nth(n - max).map(|(at, _)| at).unwrap_or(0);
    format!("…{}", text[from..].trim_start())
}

/// An excerpt after its call's line: nothing when empty, «: line» when one
/// line, else its lines below, indented under the call.
pub fn after_call(excerpt: &str) -> String {
    match excerpt.trim() {
        "" => String::new(),
        one if !one.contains('\n') => format!(": {one}"),
        many => many.lines().fold(":".to_string(), |out, l| format!("{out}\n    {l}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fact_in_the_middle_of_a_short_output_is_kept() {
        let out = "2062 fix a in-main\n2065 fix b in-main\n2067 fix c in-main\n2072 fix d in-main\n2080 fix e in-main\n";
        let shown = head_tail(out, 1000);
        assert!(shown.contains("2067 fix c in-main") && !shown.contains("skipped"), "{shown}");
        assert_eq!(after_call(&shown).lines().count(), 6, "{}", after_call(&shown));
    }

    #[test]
    fn a_long_output_keeps_its_start_and_end_and_counts_the_rest() {
        let out: String = (1..=100).map(|n| format!("line {n:03}\n")).collect();
        let shown = head_tail(&out, 200);
        assert!(shown.starts_with("line 001\nline 002") && shown.ends_with("line 099\nline 100"), "{shown}");
        let kept = shown.lines().filter(|l| l.starts_with("line")).count();
        assert!(shown.contains(&skipped(100 - kept)) && shown.chars().count() <= 200 + 30, "{shown}");
    }

    #[test]
    fn long_lines_are_cut_but_both_ends_stay() {
        let one = format!("start {} end", "x".repeat(500));
        let shown = head_tail(&one, 100);
        assert!(shown.starts_with("start") && shown.ends_with("x end") && shown.chars().count() <= 102, "{shown}");
        let two = format!("{}\nmid\n{}", "a".repeat(300), "b".repeat(300));
        let shown = head_tail(&two, 100);
        assert!(shown.starts_with('a') && shown.ends_with('b') && shown.contains(&skipped(1)), "{shown}");
        assert_eq!(head_tail("\n  \n", 10), "");
        assert_eq!(after_call("ok"), ": ok");
        assert_eq!(after_call(""), "");
    }
}
