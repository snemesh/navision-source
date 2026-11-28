// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Findings about whole files rather than their lines: programs and
//! archives nobody can read, scripts the agent may run, links out of the
//! package, hidden files, text too big to read whole, minified code.

use crate::files::{Entry, Form};
use crate::scan::t;
use crate::Severity::{self, Danger, Note, Question};
use crate::{Finding, Package};
use nova_words::lang::Text;
use std::path::{Component, Path};

/// A line of code people write is under a few hundred characters; 2000 in
/// a row is a bundler's output.
const MINIFIED: usize = 2000;

/// Dot files a package may well have.
const USUAL_HIDDEN: [&str; 6] = [".claude-plugin", ".mcp.json", ".gitignore", ".gitattributes", ".editorconfig", ".npmignore"];

const EXECUTABLE: Text = t(
    "Готовая программа (ELF, PE, Mach-O, WebAssembly): что она сделает, по пакету не узнать.",
    "A compiled program (ELF, PE, Mach-O, WebAssembly): what it will do cannot be learned from the package.",
    "Готова програма (ELF, PE, Mach-O, WebAssembly): що вона зробить, з пакета не дізнатися.",
    "Hotový program (ELF, PE, Mach-O, WebAssembly): čo urobí, sa z balíka nedá zistiť.",
);
const ARCHIVE: Text = t(
    "Архив: что внутри, проверка не видит.",
    "An archive: the check does not see what is inside.",
    "Архів: що всередині, перевірка не бачить.",
    "Archív: kontrola nevidí, čo je vnútri.",
);
const BINARY: Text = t(
    "Двоичный файл неизвестного вида.",
    "A binary file of unknown kind.",
    "Двійковий файл невідомого виду.",
    "Binárny súbor neznámeho druhu.",
);
const SCRIPT: Text = t(
    "Скрипт: агент может его запустить.",
    "A script: the agent may run it.",
    "Скрипт: агент може його запустити.",
    "Skript: agent ho môže spustiť.",
);
const LINK_OUT: Text = t(
    "Ссылка ведёт за пределы пакета: через неё читают или пишут чужие файлы.",
    "A link that points outside the package: a way to read or write other files.",
    "Посилання веде за межі пакета: через нього читають або пишуть чужі файли.",
    "Odkaz vedie mimo balíka: cez neho sa čítajú alebo zapisujú cudzie súbory.",
);
const SPECIAL: Text = t(
    "Особый файл (канал, сокет, устройство): в пакете ему не место.",
    "A special file (a pipe, a socket, a device): it has no place in a package.",
    "Особливий файл (канал, сокет, пристрій): у пакеті йому не місце.",
    "Špeciálny súbor (rúra, socket, zariadenie): v balíku nemá čo robiť.",
);
const UNREADABLE: Text = t(
    "Файл не удалось прочитать: что в нём, проверка не видит.",
    "The file could not be read: the check does not see what is in it.",
    "Файл не вдалося прочитати: що в ньому, перевірка не бачить.",
    "Súbor sa nepodarilo prečítať: kontrola nevidí, čo je v ňom.",
);
const HIDDEN: Text = t(
    "Скрытый файл: в обычном списке его не видно.",
    "A hidden file: an ordinary listing does not show it.",
    "Прихований файл: у звичайному списку його не видно.",
    "Skrytý súbor: bežný zoznam ho neukáže.",
);
const TOO_BIG: Text = t(
    "Файл больше 1 МБ: проверен только первый мегабайт.",
    "The file is over 1 MB: only its first megabyte was checked.",
    "Файл більший за 1 МБ: перевірено лише перший мегабайт.",
    "Súbor má viac ako 1 MB: skontrolovaný bol len prvý megabajt.",
);
const MINIFIED_WHY: Text = t(
    "Очень длинная строка кода (минифицирован?): такой код трудно проверить глазами.",
    "A very long line of code (minified?): such code is hard to check by eye.",
    "Дуже довгий рядок коду (мініфікований?): такий код важко перевірити очима.",
    "Veľmi dlhý riadok kódu (minifikovaný?): taký kód sa ťažko kontroluje okom.",
);

/// The whole-file findings of `entries`.
pub(crate) fn findings(package: &Package, entries: &[Entry]) -> Vec<Finding> {
    let mut out = Vec::new();
    for e in entries {
        let mut add = |rule: &str, severity: Severity, why: Text, line: Option<u32>, excerpt: String| {
            out.push(Finding { rule: rule.into(), severity, file: e.path.clone(), line, excerpt, why: why.get().into() });
        };
        match &e.form {
            Form::Executable => add("file.executable", Danger, EXECUTABLE, None, String::new()),
            Form::Archive => add("file.archive", Question, ARCHIVE, None, String::new()),
            Form::Binary => add("file.binary", Question, BINARY, None, String::new()),
            Form::Special => add("file.special", Question, SPECIAL, None, String::new()),
            Form::Unreadable(why) => add("file.unreadable", Question, UNREADABLE, None, why.clone()),
            Form::Link(to) if !inside(&package.root, &e.path, to) => add("file.link-out", Danger, LINK_OUT, None, to.display().to_string()),
            Form::Code if e.is_script() => add("file.script", Note, SCRIPT, None, first_line(&e.text)),
            _ => {}
        }
        if e.cut {
            add("file.too-big", Question, TOO_BIG, None, String::new());
        }
        if e.form == Form::Code {
            if let Some((n, line)) = e.text.lines().enumerate().find(|(_, l)| l.len() > MINIFIED && !l.trim_start().starts_with(['[', '{', '"'])) {
                add("obf.minified", Note, MINIFIED_WHY, Some(n as u32 + 1), crate::files::excerpt(line, 0, 80));
            }
        }
        let hidden = e.path.components().any(|c| c.as_os_str().to_str().is_some_and(|s| s.starts_with('.') && !USUAL_HIDDEN.contains(&s)));
        if hidden {
            add("file.hidden", Note, HIDDEN, None, String::new());
        }
    }
    out
}

/// Whether link `rel` (in the package at `root`) pointing to `to` stays
/// inside the package, by its text alone: a link is never followed.
fn inside(root: &Path, rel: &Path, to: &Path) -> bool {
    if to.is_absolute() {
        return to.starts_with(root);
    }
    let mut depth: i32 = rel.components().count() as i32 - 1;
    for c in to.components() {
        match c {
            Component::ParentDir => depth -= 1,
            Component::Normal(_) => depth += 1,
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    true
}

fn first_line(text: &str) -> String {
    crate::files::excerpt(text.lines().next().unwrap_or(""), 0, 80)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_out_of_the_package_are_told_by_their_text() {
        let root = Path::new("/p");
        assert!(inside(root, Path::new("a/link"), Path::new("../SKILL.md")));
        assert!(!inside(root, Path::new("link"), Path::new("../../etc/passwd")));
        assert!(!inside(root, Path::new("link"), Path::new("/home/u/.ssh")));
        assert!(inside(root, Path::new("link"), Path::new("/p/x")));
    }
}
