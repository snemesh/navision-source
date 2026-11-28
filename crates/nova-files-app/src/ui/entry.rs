// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What an entry is, in symbols, colours and words: the standard folders'
//! symbols, file bands from the prototype (`EXT`), kind names and the
//! modified date.

use nova_files::Entry;
use nova_paint::Icon;

/// The symbol of a standard folder by its XDG kind (`nova_files::XDG`):
/// in the sidebar and pressed into the folder's art.
pub(super) fn folder_icon(tag: &str) -> Icon {
    match tag {
        "monitor" => Icon::Monitor,
        "file" => Icon::File,
        "down" => Icon::Download,
        "eye" => Icon::Image,
        "vol" => Icon::Music,
        "pulse" => Icon::Film,
        "copy" => Icon::Template,
        "globe" => Icon::Users,
        _ => Icon::Folder,
    }
}

/// Band color and kind name by extension (prototype `EXT`).
pub(super) fn file_type(e: &Entry) -> (u32, &'static str) {
    let ext = e.ext();
    match ext.as_str() {
        "md" => (0x5B5BF0, "Markdown"),
        "json" => (0xE3A12D, "JSON"),
        "html" => (0xE8835A, "HTML"),
        "sh" => (0x2FA57C, "Скрипт Shell"),
        "rs" => (0xE8835A, "Rust"),
        "png" | "jpg" | "jpeg" | "jpe" | "webp" | "gif" | "svg" | "bmp" | "tif" | "tiff" | "ico" | "avif" | "heic" | "heif" => (0x2FA57C, "Изображение"),
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "mpg" | "mpeg" | "wmv" | "ogv" => (0x8A5CF0, "Видео"),
        "mp3" | "flac" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "aac" | "wma" => (0xE0559B, "Аудио"),
        "txt" | "log" => (0x8C92AC, "Текст"),
        "pdf" => (0xD9534F, "Документ PDF"),
        "docx" | "doc" | "odt" | "rtf" => (0x3D7BD9, "Текстовый документ"),
        "xlsx" | "xls" | "ods" | "csv" => (0x2E9E5B, "Таблица"),
        "img" | "iso" => (0x7D839F, "Образ диска"),
        "zip" | "tar" | "gz" | "tgz" | "xz" | "txz" | "bz2" | "zst" | "7z" | "rar" => (0xC08A3E, "Архив"),
        "toml" | "yaml" | "yml" | "ini" | "conf" | "cfg" => (0x7D839F, "Файл настроек"),
        _ if e.hidden => (0x7D839F, "Файл настроек"),
        _ => (0x8C92AC, "Документ"),
    }
}

/// Label on the file icon band: extension in capitals (≤ 4), dotfiles "CONF".
pub(super) fn band_label(e: &Entry) -> String {
    let ext = e.ext();
    if e.hidden && !e.name[1..].contains('.') {
        return "CONF".into();
    }
    let label = if ext.is_empty() { e.name.clone() } else { ext };
    label.to_uppercase().chars().take(4).collect()
}

pub fn kind_name(e: &Entry) -> &'static str {
    if e.is_dir() { "Папка" } else { file_type(e).1 }
}

/// "сегодня, 03:05", "вчера, 19:25", "12 окт." like the prototype.
pub fn modified(e: &Entry) -> String {
    when(e.modified, false)
}

/// A moment as [`modified`] shows it; `exact` adds the time to older days
/// ("12 окт. 2024, 14:05"), as «Свойства» show them.
pub fn when(t: Option<std::time::SystemTime>, exact: bool) -> String {
    let Some(t) = t else { return "—".into() };
    let secs = t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (day, hm) = local_day(secs);
    let (today, _) = local_day(now);
    const MONTHS: [&str; 12] = ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."];
    if day.0 == today.0 && day.1 == today.1 && day.2 == today.2 {
        format!("сегодня, {:02}:{:02}", hm.0, hm.1)
    } else if local_day(now - 86_400).0 == day {
        format!("вчера, {:02}:{:02}", hm.0, hm.1)
    } else if day.0 == today.0 && !exact {
        format!("{} {}", day.2, MONTHS[(day.1 - 1) as usize])
    } else if !exact {
        format!("{} {} {}", day.2, MONTHS[(day.1 - 1) as usize], day.0)
    } else {
        format!("{} {} {}, {:02}:{:02}", day.2, MONTHS[(day.1 - 1) as usize], day.0, hm.0, hm.1)
    }
}

/// ((year, month, day), (hour, minute)) in local time.
fn local_day(secs: i64) -> ((i32, u32, u32), (u32, u32)) {
    // Safety: an all-zero `tm` is valid; both pointers point to live values
    // of the right types (left zeroed if the time cannot be converted).
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&(secs as libc::time_t), &mut tm) };
    ((tm.tm_year + 1900, (tm.tm_mon + 1) as u32, tm.tm_mday as u32), (tm.tm_hour as u32, tm.tm_min as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_music_and_text_are_called_so() {
        let e = |name: &str| Entry { name: name.into(), path: name.into(), kind: nova_files::Kind::File, size: 0, created: None, modified: None, hidden: false, symlink: false, executable: false, tags: Vec::new() };
        assert_eq!(kind_name(&e("фильм.MKV")), "Видео");
        assert_eq!(kind_name(&e("song.flac")), "Аудио");
        assert_eq!(kind_name(&e("notes.txt")), "Текст");
        assert_eq!(kind_name(&e("photo.heic")), "Изображение");
        assert_eq!(kind_name(&e("blob.bin")), "Документ");
    }

    #[test]
    fn local_time_fields_come_from_struct_tm() {
        // 2001-09-09 01:46:40 UTC: the 8th or 9th whatever the time zone.
        let ((y, mo, day), (h, mi)) = local_day(1_000_000_000);
        assert_eq!((y, mo), (2001, 9));
        assert!((8..=9).contains(&day) && h < 24 && mi < 60);
    }
}
