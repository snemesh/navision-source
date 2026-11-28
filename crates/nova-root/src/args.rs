// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! sudo's command line as agents write it: the options they use, what each
//! means here, and the command. Every command asks for the password, so
//! nothing is ever "already allowed": `-v` and `-k` have nothing to do, `-n`
//! (never ask) cannot run anything — but with full access on
//! ([`crate::full`]), where nothing is asked — and only root is a user to run as.

/// What a command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Run `argv` as root with `env` (`NAME=value`) set, in folder `dir`
    /// (`-D`, `--chdir`; relative to the caller's) or the caller's own.
    Run { env: Vec<String>, argv: Vec<String>, dir: Option<String> },
    /// Nothing to run: say `text` on stdout and end with `code`.
    Done { text: String, code: i32 },
    /// Refused before anything is asked: why.
    Fail(String),
}

const HELP: &str = "\
nova-sudo — команда от имени root для агентов NovaOS.
Каждую команду пользователь разрешает паролем в окне NovaOS, где она видна целиком.

  sudo [-AEHS] [-u root] [--] [ИМЯ=значение…] команда [аргументы…]
  sudo -s команда…   — через оболочку (sh -c)
  sudo -D папка команда…  — в этой папке
  sudo -v | -k | -K  — ничего не делают: разрешение не запоминается
  sudo -l            — что можно
";

/// Reads sudo's arguments (without the program name); `full`: full access
/// is on, so nothing asks and `-n` runs.
pub fn plan(args: &[String], full: bool) -> Plan {
    let mut rest = args.iter().map(String::as_str).peekable();
    let mut shell = false;
    let mut nothing = None;
    let mut dir = None;
    while let Some(&arg) = rest.peek() {
        if arg == "--" {
            rest.next();
            break;
        }
        if !arg.starts_with('-') || arg == "-" {
            break;
        }
        rest.next();
        if let Some(long) = arg.strip_prefix("--") {
            let (name, value) = long.split_once('=').map_or((long, None), |(n, v)| (n, Some(v)));
            let mut value = || value.map(str::to_owned).or_else(|| rest.next().map(str::to_owned));
            match name {
                "askpass" | "preserve-env" | "set-home" | "stdin" | "reset-timestamp" => {}
                "non-interactive" if !full => return never_asks(),
                "non-interactive" => {}
                "user" => {
                    if let Some(fail) = only_root(value()) {
                        return fail;
                    }
                }
                "chdir" => match value() {
                    Some(d) => dir = Some(d),
                    None => return Plan::Fail("--chdir: нужна папка".into()),
                },
                "prompt" => {
                    value();
                }
                "shell" | "login" => shell = true,
                "validate" | "remove-timestamp" => nothing = Some(0),
                "list" => return listed(full),
                "help" => return Plan::Done { text: HELP.into(), code: 0 },
                "version" => return Plan::Done { text: "nova-sudo (NovaOS)\n".into(), code: 0 },
                "background" => return Plan::Fail("-b не поддерживается: запустите команду в фоне сами".into()),
                _ => return Plan::Fail(format!("незнакомый ключ --{name}")),
            }
            continue;
        }
        // Short options, possibly grouped (`-HE`); one that takes a value
        // takes the rest of the group, else the next word.
        let flags: Vec<char> = arg[1..].chars().collect();
        for (i, flag) in flags.iter().enumerate() {
            let tail: String = flags[i + 1..].iter().collect();
            let mut value = || if tail.is_empty() { rest.next().map(str::to_owned) } else { Some(tail.clone()) };
            match flag {
                'A' | 'E' | 'H' | 'S' | 'P' => {}
                'n' if !full => return never_asks(),
                'n' => {}
                'u' => {
                    if let Some(fail) = only_root(value()) {
                        return fail;
                    }
                    break;
                }
                'D' => {
                    match value() {
                        Some(d) => dir = Some(d),
                        None => return Plan::Fail("-D: нужна папка".into()),
                    }
                    break;
                }
                'p' | 'C' | 'T' => {
                    value();
                    break;
                }
                'h' => return Plan::Done { text: HELP.into(), code: 0 },
                'g' => return Plan::Fail("-g не поддерживается: команды идут от имени root".into()),
                's' | 'i' => shell = true,
                'v' | 'k' | 'K' => nothing = Some(0),
                'l' => return listed(full),
                'V' => return Plan::Done { text: "nova-sudo (NovaOS)\n".into(), code: 0 },
                'b' => return Plan::Fail("-b не поддерживается: запустите команду в фоне сами".into()),
                other => return Plan::Fail(format!("незнакомый ключ -{other}")),
            }
        }
    }
    let mut env = Vec::new();
    while let Some(&word) = rest.peek() {
        match word.split_once('=') {
            Some((name, _)) if crate::settable(name) => env.push(word.to_owned()),
            Some((name, _)) if name.starts_with("LD_") => return Plan::Fail(format!("{name} не задаётся для команд от имени root")),
            _ => break,
        }
        rest.next();
    }
    let argv: Vec<String> = rest.map(str::to_owned).collect();
    if argv.is_empty() {
        return match nothing {
            Some(code) if env.is_empty() => Plan::Done { text: String::new(), code },
            _ if shell => Plan::Fail("оболочку nova-sudo не открывает: дайте команду (sudo -s команда)".into()),
            _ => Plan::Fail("нужна команда (sudo команда аргументы…)".into()),
        };
    }
    let argv = if shell { vec!["/bin/sh".into(), "-c".into(), argv.join(" ")] } else { argv };
    Plan::Run { env, argv, dir }
}

fn only_root(user: Option<String>) -> Option<Plan> {
    match user.as_deref() {
        Some("root" | "0" | "#0") => None,
        Some(other) => Some(Plan::Fail(format!("команды идут только от имени root, не {other}"))),
        None => Some(Plan::Fail("-u: нужен пользователь".into())),
    }
}

fn never_asks() -> Plan {
    Plan::Fail("нужен пароль: без -n NovaOS спросит его в своём окне".into())
}

fn listed(full: bool) -> Plan {
    let text = if full { "Можно: (root) NOPASSWD: ALL — полный доступ включён в Настройках → Помощник.\n" } else { "Можно: (root) ALL — каждую команду пользователь разрешает паролем в окне NovaOS.\n" };
    Plan::Done { text: text.into(), code: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    fn p(line: &str) -> Plan {
        plan(&words(line), false)
    }

    fn run(env: &[&str], argv: &[&str]) -> Plan {
        Plan::Run { env: env.iter().map(|s| s.to_string()).collect(), argv: argv.iter().map(|s| s.to_string()).collect(), dir: None }
    }

    /// sudo's `-D` runs the command in that folder: it was dropped, and
    /// `sudo -D /var/www rm -rf ./cache` ran in the agent's own folder.
    #[test]
    fn a_folder_to_run_in_is_kept() {
        let in_dir = |dir: &str, argv: &[&str]| match run(&[], argv) {
            Plan::Run { env, argv, .. } => Plan::Run { env, argv, dir: Some(dir.into()) },
            other => other,
        };
        assert_eq!(p("-D /var/www rm -rf ./cache"), in_dir("/var/www", &["rm", "-rf", "./cache"]));
        assert_eq!(p("-D/srv ls"), in_dir("/srv", &["ls"]));
        assert_eq!(p("--chdir=/srv ls"), in_dir("/srv", &["ls"]));
        assert_eq!(p("--chdir /srv ls"), in_dir("/srv", &["ls"]));
        assert!(matches!(p("-D"), Plan::Fail(m) if m.contains("-D")));
    }

    #[test]
    fn the_options_agents_use_change_nothing() {
        assert_eq!(p("apt install -y htop"), run(&[], &["apt", "install", "-y", "htop"]));
        assert_eq!(p("-A apt update"), run(&[], &["apt", "update"]));
        assert_eq!(p("-AE -H systemctl restart x"), run(&[], &["systemctl", "restart", "x"]));
        assert_eq!(p("-u root -- ls -la /root"), run(&[], &["ls", "-la", "/root"]));
        assert_eq!(p("-uroot id"), run(&[], &["id"]));
        assert_eq!(p("--user=root id"), run(&[], &["id"]));
        assert_eq!(p("-p x: id"), run(&[], &["id"]));
        assert_eq!(p("--askpass --preserve-env id"), run(&[], &["id"]));
    }

    #[test]
    fn assignments_come_before_the_command() {
        assert_eq!(p("DEBIAN_FRONTEND=noninteractive apt upgrade -y"), run(&["DEBIAN_FRONTEND=noninteractive"], &["apt", "upgrade", "-y"]));
        assert_eq!(p("env A=1 cmd"), run(&[], &["env", "A=1", "cmd"]), "after the command they are its arguments");
        assert!(matches!(p("LD_PRELOAD=/tmp/x.so id"), Plan::Fail(m) if m.contains("LD_PRELOAD")));
    }

    #[test]
    fn a_shell_option_runs_the_words_through_sh() {
        assert_eq!(p("-s echo $HOME"), run(&[], &["/bin/sh", "-c", "echo $HOME"]));
        assert!(matches!(p("-i"), Plan::Fail(_)), "no shell to open without a command");
    }

    #[test]
    fn nothing_is_remembered_so_nothing_to_validate() {
        assert_eq!(p("-v"), Plan::Done { text: String::new(), code: 0 });
        assert_eq!(p("-k"), Plan::Done { text: String::new(), code: 0 });
        assert_eq!(p("-k id"), run(&[], &["id"]), "-k before a command just runs it");
        assert!(matches!(p("-n true"), Plan::Fail(m) if m.contains("пароль")), "-n can never run anything");
        assert!(matches!(p("-l"), Plan::Done { code: 0, .. }));
    }

    #[test]
    fn with_full_access_never_asking_runs() {
        let full = |line: &str| plan(&words(line), true);
        assert_eq!(full("-n true"), run(&[], &["true"]));
        assert_eq!(full("--non-interactive apt update"), run(&[], &["apt", "update"]));
        assert_eq!(full("-nv"), Plan::Done { text: String::new(), code: 0 }, "sudo -nv: may I? yes");
        assert!(matches!(full("-l"), Plan::Done { text, .. } if text.contains("NOPASSWD")));
        assert!(matches!(full("-u postgres psql"), Plan::Fail(_)), "still only root");
    }

    #[test]
    fn other_users_and_unknown_options_are_refused() {
        assert!(matches!(p("-u postgres psql"), Plan::Fail(m) if m.contains("postgres")));
        assert!(matches!(p("-g adm id"), Plan::Fail(_)));
        assert!(matches!(p("-Z id"), Plan::Fail(m) if m.contains("-Z")));
        assert!(matches!(p("--frobnicate id"), Plan::Fail(_)));
        assert!(matches!(p(""), Plan::Fail(m) if m.contains("нужна команда")));
    }
}
