// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One freedesktop `.desktop` file: its `[Desktop Entry]` read into the
//! name, command, icon and window class of the program, and the other
//! names it answers to in the command bar.

use std::path::PathBuf;

/// What a `.desktop` file says of its program.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    /// Program and arguments, with the `%u`-style field codes removed.
    pub exec: Vec<String>,
    /// The `Icon=` value: a theme name or a path.
    pub icon: Option<PathBuf>,
    /// `StartupWMClass`: the app id of its windows, where it is not the
    /// file's name.
    pub wm_class: Option<String>,
    /// Other names: the untranslated `Name` beside a translated one, the
    /// `GenericName` («Веб-браузер») and `Keywords`, in both languages.
    pub keywords: Vec<String>,
}

/// Other names kept of one program at most.
const MAX_KEYWORDS: usize = 24;

/// One `[Desktop Entry]` of an application; `listed`: only one a launcher
/// shows (not hidden, not for a terminal, not for other desktops).
pub fn read_entry(text: &str, lang: &str, listed: bool) -> Option<Entry> {
    let mut in_entry = false;
    let (mut name, mut local_name, mut exec, mut icon, mut wm_class) = (None, None, None, None, None);
    let mut keywords = Vec::new();
    let local_key = format!("Name[{lang}]");
    let (generic_key, keywords_key) = (format!("GenericName[{lang}]"), format!("Keywords[{lang}]"));
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "Type" if value != "Application" => return None,
            "NoDisplay" | "Hidden" | "Terminal" if listed && value == "true" => return None,
            "OnlyShowIn" if listed && !value.split(';').any(|d| d == "NovaOS") => return None,
            "NotShowIn" if listed && value.split(';').any(|d| d == "NovaOS") => return None,
            "StartupWMClass" if !value.is_empty() => wm_class = Some(value.to_owned()),
            "Name" => name = Some(value.to_owned()),
            "Exec" => exec = Some(split_exec(value)),
            "Icon" if !value.is_empty() => icon = Some(PathBuf::from(value)),
            k if k == local_key && !lang.is_empty() => local_name = Some(value.to_owned()),
            k if k == "GenericName" || k == generic_key => keywords.push(value.to_owned()),
            k if k == "Keywords" || k == keywords_key => keywords.extend(value.split(';').filter(|w| !w.is_empty()).map(str::to_owned)),
            _ => {}
        }
    }
    let exec = exec.filter(|e| !e.is_empty())?;
    if let (Some(name), Some(_)) = (&name, &local_name) {
        keywords.insert(0, name.clone());
    }
    keywords.truncate(MAX_KEYWORDS);
    Some(Entry { name: local_name.or(name)?, exec, icon, wm_class, keywords })
}

/// Split an `Exec` value into arguments (double quotes group, `\` escapes)
/// and drop the field codes a launcher fills with files or URLs.
fn split_exec(value: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        args.push(cur);
    }
    args.into_iter()
        .filter(|a| !(a.len() == 2 && a.starts_with('%')))
        .map(|a| a.replace("%%", "%"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str, lang: &str) -> Option<Entry> {
        read_entry(text, lang, true)
    }

    #[test]
    fn reads_an_entry_and_its_local_name() {
        let text = "[Desktop Entry]\nType=Application\nName=Files\nName[ru]=Файлы\nExec=\"/opt/My App/app\" --new %U\nIcon=app\n[Desktop Action new]\nName=New\nExec=other\n";
        let app = parse(text, "ru").unwrap();
        assert_eq!(app.name, "Файлы");
        assert_eq!(app.exec, ["/opt/My App/app", "--new"]);
        assert_eq!(parse(text, "en").unwrap().name, "Files");
    }

    #[test]
    fn the_other_names_are_kept_for_the_command_bar() {
        let text = "[Desktop Entry]\nType=Application\nName=Google Chrome\nName[ru]=Google Chrome\nGenericName=Web Browser\nGenericName[ru]=Веб-браузер\nKeywords=browser;web;\nKeywords[ru]=браузер;интернет;\nExec=chrome\n";
        assert_eq!(parse(text, "ru").unwrap().keywords, ["Google Chrome", "Web Browser", "Веб-браузер", "browser", "web", "браузер", "интернет"]);
        assert_eq!(parse(text, "de").unwrap().keywords, ["Web Browser", "browser", "web"], "only the user's language beside the plain one");
    }

    #[test]
    fn hides_what_a_launcher_must_not_show() {
        assert!(parse("[Desktop Entry]\nType=Application\nName=A\nExec=a\nNoDisplay=true\n", "").is_none());
        assert!(parse("[Desktop Entry]\nType=Application\nName=htop\nExec=htop\nTerminal=true\n", "").is_none());
        assert!(parse("[Desktop Entry]\nType=Link\nName=A\nURL=x\n", "").is_none());
        assert!(parse("[Desktop Entry]\nType=Application\nName=A\nExec=a\nOnlyShowIn=GNOME;\n", "").is_none());
    }

    #[test]
    fn hidden_entries_still_name_their_program() {
        let text = "[Desktop Entry]\nType=Application\nName=Telegram\nExec=tg\nStartupWMClass=TelegramDesktop\nNoDisplay=true\n";
        assert_eq!(read_entry(text, "", false).unwrap().wm_class.as_deref(), Some("TelegramDesktop"));
        assert!(parse(text, "").is_none(), "but the launcher does not list them");
    }

    #[test]
    fn exec_field_codes_and_escapes() {
        assert_eq!(split_exec("tg -- %u"), ["tg", "--"]);
        assert_eq!(split_exec(r#"a "b c" d\ e 100%%"#), ["a", "b c", "d e", "100%"]);
    }
}
