// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tests' check of a chain of full `match` (T1b, T2c): a function lists
//! every variant of an enum by naming, for each, the one after it
//! (`Part::A => Some(Part::B)`, the last `=> None`), so that a new variant
//! does not build without its line there. The build sees only that the
//! new variant has an arm; this sees that the chain reaches the arm, ends
//! once, and that its loop stops on a variant named twice instead of
//! running for ever. The client's copy is in nova-remote-client
//! `local/parts.rs` (tests): another crate.

use std::collections::BTreeMap;
use std::fmt::Debug;

/// Checks `fn name` in `source` (the file's text): a chain of full
/// `match` over the variants of `prefix` (`"Part::"`) — no arm for the
/// rest, one arm a line and a variant, one end, every arm reached from
/// the first, none twice — whose loop stops on a variant named twice;
/// then that `listed` (the function itself) returns just that chain.
/// `listed` runs only once the source is right, so a chain that loops
/// fails here instead of hanging the test.
pub(crate) fn assert_chain<T: Debug>(source: &str, name: &str, prefix: &str, listed: impl FnOnce() -> Vec<T>) {
    let body = body(source, name);
    let arms = arms(body, name, prefix);
    assert!(!arms.is_empty(), "fn {name} has no `{prefix}A => Some({prefix}B)` arms: no chain of full match");
    let mut next_of = BTreeMap::new();
    for (variant, next) in &arms {
        assert!(next_of.insert(variant.as_str(), next.as_deref()).is_none(), "{name}: {prefix}{variant} has two arms");
    }
    let ends: Vec<&str> = arms.iter().filter(|(_, next)| next.is_none()).map(|(v, _)| v.as_str()).collect();
    assert_eq!(ends.len(), 1, "{name}: the chain ends at one variant, not at {ends:?} (a line `=> None` past the end is never reached)");

    let first = first(body, name, prefix);
    let mut chain: Vec<&str> = Vec::new();
    let mut at = Some(first.as_str());
    while let Some(variant) = at {
        assert!(!chain.contains(&variant), "{name} names {prefix}{variant} twice ({chain:?}): its loop never ends");
        let next = next_of.get(variant).unwrap_or_else(|| panic!("{name} names {prefix}{variant}, which has no arm"));
        chain.push(variant);
        at = *next;
    }
    let unreached: Vec<&str> = arms.iter().map(|(v, _)| v.as_str()).filter(|v| !chain.contains(v)).collect();
    assert!(unreached.is_empty(), "{name}: arms the chain never reaches (a line no variant before it names): {unreached:?}");

    assert!(
        stops_on_repeat(body),
        "{name}: its loop does not stop on a variant named twice (an `assert!` on `all` before `all.push`), so such a chain hangs"
    );
    let listed: Vec<String> = listed().iter().map(|v| ident(&format!("{v:?}"), "").expect("a variant by its Debug")).collect();
    assert_eq!(listed, chain, "{name} returns just its chain, in order");
}

/// The text of `fn name` in `source`: from its `fn` to the `}` at the
/// indentation of its first line.
fn body<'a>(source: &'a str, name: &str) -> &'a str {
    let head = format!("fn {name}(");
    let start = source.find(&head).unwrap_or_else(|| panic!("no `{head}` in the source"));
    let line = &source[source[..start].rfind('\n').map_or(0, |n| n + 1)..start];
    let indent = &line[..line.len() - line.trim_start().len()];
    let close = format!("\n{indent}}}\n");
    let end = start + source[start..].find(&close).unwrap_or_else(|| panic!("the end of `{head}`"));
    &source[start..end]
}

/// The lines of `body` without comments, trimmed, the empty left out.
fn code(body: &str) -> Vec<&str> {
    body.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty()).collect()
}

/// The name `text` starts with past `prefix` (`Part::Bar => …` → `Bar`).
fn ident(text: &str, prefix: &str) -> Option<String> {
    let name: String = text.strip_prefix(prefix)?.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    (!name.is_empty()).then_some(name)
}

/// The arms of the chain: each variant and the one it names after it
/// (`None` for the last). Any other line with `=>` (`other =>`,
/// `_other =>`, a binding) is an arm for the rest under a name (T2d).
fn arms(body: &str, name: &str, prefix: &str) -> Vec<(String, Option<String>)> {
    let lines = code(body);
    let rest: Vec<&str> = lines.iter().copied().filter(|l| l.starts_with("_ =>") || l.starts_with("_ if") || l.contains("| _")).collect();
    assert!(rest.is_empty(), "{name} has an arm for the rest, so a new variant builds without its line: {rest:?}");
    let arm = |l: &str| {
        let (left, right) = l.split_once("=>").unwrap_or_else(|| panic!("{name}: one arm a line, `{prefix}A => Some({prefix}B)`: {l:?}"));
        assert!(!left.contains('|'), "{name}: one arm a variant, each naming its own next: {l:?}");
        let right = right.trim().trim_end_matches(',').trim();
        let next = match right {
            "None" => None,
            _ => Some(right.strip_prefix("Some(").and_then(|r| ident(r, prefix))),
        };
        let next = next.map(|n| n.unwrap_or_else(|| panic!("{name}: an arm names the next variant or None: {l:?}")));
        (ident(left, prefix).unwrap_or_else(|| panic!("{name}: an arm of a variant: {l:?}")), next)
    };
    let arms = lines.iter().copied().filter(|l| l.starts_with(prefix)).map(arm).collect();
    let named: Vec<&str> = lines.into_iter().filter(|l| l.contains("=>") && !l.starts_with(prefix)).collect();
    assert!(
        named.is_empty(),
        "{name} has an arm for the rest under a name, not a `{prefix}` variant, so a new variant builds without its line: {named:?}"
    );
    arms
}

/// The variant the chain starts at: the first `Some(<prefix>…` before
/// its `match`.
fn first(body: &str, name: &str, prefix: &str) -> String {
    let head = format!("Some({prefix}");
    let at = body.find(&head).unwrap_or_else(|| panic!("{name} starts at no `{head}…`"));
    assert!(body.find("match ").is_some_and(|m| at < m), "{name} starts its chain before its match");
    ident(&body[at + "Some(".len()..], prefix).unwrap_or_else(|| panic!("{name}: the first variant"))
}

/// Whether the loop of `body` stops on a variant named twice: between
/// its `while let` and `all.push(` an `assert!` or `panic!` and a look
/// into the list (`all.contains(`, `all.iter()`).
fn stops_on_repeat(body: &str) -> bool {
    let (Some(start), Some(push)) = (body.find("while let"), body.find("all.push(")) else { return false };
    let lp = &body[start..push.max(start)];
    (lp.contains("assert!(") || lp.contains("panic!(")) && (lp.contains("all.contains(") || lp.contains("all.iter()"))
}

#[cfg(test)]
mod tests {
    use super::assert_chain;

    /// A value whose `Debug` is the text given, as a variant's would be.
    struct V(&'static str);

    impl std::fmt::Debug for V {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
    }

    /// A chain of two, `X::A → X::B`, its loop guarded, and what each
    /// test changes in it: `(this, for that)`.
    fn chain(change: &[(&str, &str)]) -> String {
        let mut text = [
            "fn every_x() -> Vec<X> {",
            "    let mut all = Vec::new();",
            "    let mut next = Some(X::A);",
            "    while let Some(x) = next {",
            "        assert!(!all.contains(&x), \"every_x names {x:?} twice\");",
            "        all.push(x);",
            "        next = match x {",
            "            X::A => Some(X::B),",
            "            X::B => None,",
            "        };",
            "    }",
            "    all",
            "}",
            "",
        ]
        .join("\n");
        for (this, that) in change {
            assert!(text.contains(this), "the test chain has {this:?}");
            text = text.replace(this, that);
        }
        text
    }

    /// What `assert_chain` panics with on `source` when the function
    /// returns `listed`, if it does.
    fn fails_with(source: &str, listed: impl FnOnce() -> Vec<V>) -> Option<String> {
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| assert_chain(source, "every_x", "X::", listed)));
        let payload = run.err()?;
        let text = payload.downcast_ref::<String>().cloned().or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()));
        Some(text.unwrap_or_default())
    }

    /// What `assert_chain` panics with on `source`, if it does; the
    /// function must not run on a wrong source.
    fn fails(source: &str) -> Option<String> {
        fails_with(source, || panic!("the chain ran"))
    }

    #[test]
    fn t2c_a_whole_chain_passes() {
        assert_chain(&chain(&[]), "every_x", "X::", || vec![V("A"), V("B")]);
        // Patterns and payloads in the arms (as `Start`'s) read the same.
        let start = chain(&[("Some(X::A)", "Some(X::A { at: 1 })"), ("X::A => Some(X::B)", "X::A { .. } => Some(X::B(Rect::new(1.0)))")]);
        assert_chain(&start, "every_x", "X::", || vec![V("A { at: 1 }"), V("B(Rect { x: 1.0 })")]);
    }

    #[test]
    fn t2c_a_new_line_the_chain_does_not_reach_fails() {
        let past_the_end = chain(&[("X::B => None,", "X::B => None,\n            X::C => None,")]);
        assert!(fails(&past_the_end).is_some_and(|m| m.contains("ends at one variant")), "X::C => None after the end: {:?}", fails(&past_the_end));
        let aside = chain(&[("X::B => None,", "X::B => None,\n            X::C => Some(X::A),")]);
        assert!(fails(&aside).is_some_and(|m| m.contains("never reaches") && m.contains('C')), "X::C named by none: {:?}", fails(&aside));
        let rest = chain(&[("X::B => None,", "_ => None,")]);
        assert!(fails(&rest).is_some_and(|m| m.contains("for the rest")), "an arm for the rest: {:?}", fails(&rest));
        let two = chain(&[("X::A => Some(X::B),", "X::A | X::C => Some(X::B),")]);
        assert!(fails(&two).is_some_and(|m| m.contains("one arm a variant")), "two variants on an arm: {:?}", fails(&two));
        let split = chain(&[("X::A => Some(X::B),", "X::A\n                => Some(X::B),")]);
        assert!(fails(&split).is_some_and(|m| m.contains("one arm a line")), "an arm over two lines: {:?}", fails(&split));
    }

    #[test]
    fn t2c_a_chain_naming_a_variant_twice_fails_and_does_not_hang() {
        // `X::B → X::A` again: the check walks the arms itself and stops
        // before the function (which would loop) runs.
        let looped = chain(&[("X::B => None,", "X::B => Some(X::A),\n            X::C => None,")]);
        let failed = fails(&looped);
        assert!(failed.as_deref().is_some_and(|m| m.contains("twice") && !m.contains("the chain ran")), "{failed:?}");
        // A loop that does not stop on a repeat fails even while the chain is right.
        let unguarded = chain(&[("        assert!(!all.contains(&x), \"every_x names {x:?} twice\");\n", "")]);
        let failed = fails(&unguarded);
        assert!(failed.as_deref().is_some_and(|m| m.contains("does not stop on a variant named twice")), "{failed:?}");
    }

    #[test]
    fn t2d_a_named_arm_for_the_rest_fails() {
        // `other =>` or `_other =>` past the end takes a new variant just as
        // `_ =>` does: the chain stays whole, the new variant builds without
        // its line.
        for rest in ["other => None,", "_other => None,", "other if true => None,", "c @ X::C => None,"] {
            let past_the_end = format!("X::B => None,\n            {rest}");
            let named = chain(&[("X::B => None,", past_the_end.as_str())]);
            let failed = fails(&named);
            assert!(failed.as_deref().is_some_and(|m| m.contains("for the rest") && m.contains(rest)), "{rest:?}: {failed:?}");
        }
        // Over two lines, its `=>` on the second, it fails all the same.
        let split = chain(&[("X::B => None,", "X::B => None,\n            other\n                => None,")]);
        let failed = fails(&split);
        assert!(failed.as_deref().is_some_and(|m| m.contains("for the rest") && m.contains("=> None,")), "{failed:?}");
        // A chain with no such line passes, as before.
        assert_chain(&chain(&[]), "every_x", "X::", || vec![V("A"), V("B")]);
    }

    #[test]
    fn t2c_the_function_returns_its_chain() {
        let short = fails_with(&chain(&[]), || vec![V("A")]);
        assert!(short.as_deref().is_some_and(|m| m.contains("returns just its chain")), "every_x returning less than its chain: {short:?}");
        let other = fails_with(&chain(&[]), || vec![V("B"), V("A")]);
        assert!(other.as_deref().is_some_and(|m| m.contains("returns just its chain")), "every_x in another order: {other:?}");
    }
}
