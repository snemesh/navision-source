# Rules of `scripts/check-hygiene` as modules (rule 9)

A rule that is new to `check-hygiene` comes as a module here, not as a branch
in it (CLAUDE.md, rule 3): two sessions can bring two rules at once without
writing the same file. `check-hygiene` loads every `*.py` here whose name does
not start with `_` (those are shared helpers, `_files.py`).

A module has one or both of:

- **`count(root) -> {path: [(line, text), ...]}`** — a counted rule, a ratchet:
  what it finds per file may only go down. The numbers a file may have are in
  `scripts/hygiene-<NAME>`; a file with more fails, naming its lines; a file
  with fewer asks for the list to be lowered. `scripts/check-hygiene --update`
  writes the list from what is found now (do it in the pull request that brings
  the rule, then only ever lower it). Needs `NAME` (the list's file name),
  `WHAT` (what is counted, in Russian, for the message), `INSTEAD` (what to do
  instead) and `HEADER` (the list's first lines: what it counts and why).
- **`check(root) -> [message, ...]`** — a rule checked whole (a setting that
  must be there): each message is a failure.

A rule reads files only and takes well under a second; `_files.py` has the
walkers (`rust_files`, `check_scripts`, `split_tests`, `read`). `split_tests`
tells a file's code from its tests the way `check-hygiene` itself does: a
`#[cfg(test)]` item near the top (a `use`, `mod tests;`) is the tests', and the
code after it is still code (#2616).

What a whole rule found in code it did not see before #2616 is in
`scripts/hygiene-seen-late` (`rule.py path n`): that many failures of the rule
in that file stay known, one more fails, and the numbers only go down.
