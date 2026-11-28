// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `--case`: the cases named on the command line, of those an eval has.

/// Those of `cases` whose id (`id` gives it) is in `named`, all of them
/// when none is named. A name no case has is an error: an eval that ran
/// nothing must not pass (#2281).
pub fn only<T>(mut cases: Vec<T>, named: &[String], id: impl Fn(&T) -> &str) -> Result<Vec<T>, String> {
    if let Some(unknown) = named.iter().find(|n| !cases.iter().any(|c| id(c) == n.as_str())) {
        return Err(format!("no case {unknown}"));
    }
    if !named.is_empty() {
        cases.retain(|c| named.iter().any(|n| n == id(c)));
    }
    Ok(cases)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_no_case_has_is_an_error_in_every_eval() {
        let cases = || vec!["a".to_string(), "b".to_string(), "c".to_string()];
        fn id(c: &String) -> &str {
            c
        }
        assert_eq!(only(cases(), &[], id), Ok(cases()), "none named: all");
        assert_eq!(only(cases(), &["c".into(), "a".into()], id), Ok(vec!["a".to_string(), "c".to_string()]), "in the eval's order");
        assert_eq!(only(cases(), &["a".into(), "typo".into()], id), Err("no case typo".into()));
    }

    #[test]
    fn the_built_in_evals_refuse_a_mistyped_case() {
        let named = ["no-such-case".to_string()];
        assert!(only(crate::observe::parse(crate::observe::BUILT_IN).unwrap(), &named, |c| &c.id).is_err());
        assert!(only(crate::whom::parse(crate::whom::BUILT_IN).unwrap(), &named, |c| &c.id).is_err());
        assert!(only(crate::quick::parse(crate::quick::BUILT_IN).unwrap(), &named, |c| &c.id).is_err());
    }
}
