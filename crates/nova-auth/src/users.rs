// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who may log in, as the login screen lists them: people, not system
//! accounts. The same filter as GDM's and cosmic-greeter's
//! (`daemon/src/lib.rs`, `UserFilter`): a uid within `UID_MIN…UID_MAX` of
//! `/etc/login.defs` and a shell that is not `nologin` or `false`.

use std::path::{Path, PathBuf};

/// A user of the login screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub uid: u32,
    /// The GECOS name («demo»), else the login name.
    pub full_name: String,
    pub home: PathBuf,
}

/// The users of `passwd` (the text of `/etc/passwd`) that `login_defs`
/// (`/etc/login.defs`) counts as people, by uid.
pub fn people(passwd: &str, login_defs: &str) -> Vec<User> {
    let (min, max) = uid_range(login_defs);
    let mut users: Vec<User> = passwd
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(':').collect();
            let [name, _, uid, _, gecos, home, shell] = f[..] else { return None };
            let uid: u32 = uid.parse().ok()?;
            let shell = Path::new(shell).file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !(min..=max).contains(&uid) || matches!(shell, "nologin" | "false") || name.is_empty() {
                return None;
            }
            let full = gecos.split(',').next().unwrap_or("").trim();
            let full_name = if full.is_empty() { name.to_owned() } else { full.to_owned() };
            Some(User { name: name.to_owned(), uid, full_name, home: PathBuf::from(home) })
        })
        .collect();
    users.sort_by_key(|u| u.uid);
    users
}

/// The people of this machine.
pub fn system_people() -> Vec<User> {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let defs = std::fs::read_to_string("/etc/login.defs").unwrap_or_default();
    people(&passwd, &defs)
}

/// `UID_MIN` and `UID_MAX` of `login.defs`; shadow's defaults where unset.
fn uid_range(login_defs: &str) -> (u32, u32) {
    let get = |key: &str| {
        login_defs.lines().find_map(|l| {
            let mut words = l.split_whitespace();
            (words.next() == Some(key)).then(|| words.next()?.parse::<u32>().ok()).flatten()
        })
    };
    (get("UID_MIN").unwrap_or(1000), get("UID_MAX").unwrap_or(60000))
}

/// The letter of a user's round picture when there is none: the first of
/// their name, capital.
pub fn initial(full_name: &str) -> String {
    full_name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\n\
        _greetd:x:998:998::/var/lib/greetd:/usr/sbin/nologin\n\
        demo:x:1000:1000:demo,,,:/home/user:/bin/bash\n\
        guest:x:1001:1001::/home/guest:/bin/zsh\n\
        backup:x:1002:1002::/home/backup:/bin/false\n\
        nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin\n\
        broken line\n";

    #[test]
    fn people_are_users_in_the_uid_range_with_a_shell() {
        let users = people(PASSWD, "UID_MIN 1000\nUID_MAX 60000\n");
        let names: Vec<&str> = users.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(names, ["demo", "guest"]);
        assert_eq!(users[0].full_name, "demo");
        assert_eq!(users[1].full_name, "guest", "no GECOS name: the login name");
        assert_eq!(people(PASSWD, "UID_MIN 1001\n").len(), 1);
    }

    #[test]
    fn the_initial_is_the_first_letter() {
        assert_eq!(initial("developer"), "D");
        assert_eq!(initial("  ёжик"), "Ё");
        assert_eq!(initial(""), "?");
    }
}
