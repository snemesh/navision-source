// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the window says about disk images and long copies: how a job goes
//! (percent, rate, time left), what a finished image operation did and
//! why one failed.

use crate::words;
use nova_disks::{ImageError, ImageOp, Job, OpError, Outcome};

/// Time left in words: «ещё 40 с», «ещё 4 мин», «ещё 2 ч 10 мин».
pub fn left(secs: u64) -> String {
    match secs {
        0..=59 => format!("ещё {} с", secs.max(1)),
        60..=3599 => format!("ещё {} мин", secs.div_ceil(60)),
        _ => {
            let min = secs.div_ceil(60);
            match min % 60 {
                0 => format!("ещё {} ч", min / 60),
                m => format!("ещё {} ч {m} мин", min / 60),
            }
        }
    }
}

/// The right of a job's line: «37%», with the rate and time left when the
/// job tells them: «37% · 412 МБ/с · ещё 4 мин».
pub fn progress(j: &Job) -> String {
    let Some(p) = j.progress else { return String::new() };
    let pct = format!("{}%", (p * 100.0).round() as i64);
    match (j.rate.filter(|r| *r > 0), j.bytes) {
        (Some(rate), Some(bytes)) if p < 1.0 => {
            let rest = (bytes as f64 * (1.0 - p)) / rate as f64;
            format!("{pct} · {}/с · {}", nova_words::size(rate), left(rest.ceil() as u64))
        }
        _ => pct,
    }
}

fn name(file: &str) -> &str {
    file.rsplit('/').next().unwrap_or(file)
}

/// What a finished image operation says; `label` names its target.
pub fn done(op: &ImageOp, outcome: &Outcome, label: &str) -> String {
    let _ = outcome;
    match op {
        ImageOp::Create { file, .. } => format!("Образ «{label}» сохранён: {}", nova_paths::xdg::tilde(file)),
        ImageOp::Restore { file, .. } => format!("«{label}» восстановлен из «{}»", name(file)),
        ImageOp::Attach { file, .. } => format!("Образ «{}» подключён", name(file)),
        ImageOp::Detach { .. } => format!("Образ «{label}» отключён"),
    }
}

/// Why an image operation failed, in words a user can act on.
pub fn error(e: &ImageError) -> String {
    match e {
        ImageError::Exists(p) => format!("{} уже есть: дайте образу другое имя", name(p)),
        ImageError::Missing(p) => format!("Файла {} нет", name(p)),
        ImageError::NotFile(p) => format!("{} — не файл образа", name(p)),
        ImageError::OnSource => "Образ нельзя сохранить на тот же диск: выберите папку на другом".into(),
        ImageError::TooBig { image, room } => format!("Образ ({}) больше, чем место для него ({})", nova_words::size(*image), nova_words::size(*room)),
        ImageError::NoSpace => "Место для образа кончилось: недописанный файл удалён".into(),
        ImageError::Short { copied, expected } => format!("Диск кончился раньше: прочитано {} из {}", nova_words::size(*copied), nova_words::size(*expected)),
        ImageError::Interrupted(inner) => match inner.as_ref() {
            OpError::Cancelled => "Восстановление отменено: на диске теперь только часть образа".into(),
            other => format!("Восстановление прервано ({}): на диске только часть образа", words::error(other).to_lowercase()),
        },
    }
}

/// Why `op` failed: a cancelled image says what became of the file.
pub fn failed(op: &ImageOp, e: &OpError) -> String {
    match (op, e) {
        (ImageOp::Create { .. }, OpError::Cancelled) => "Создание образа отменено, файл удалён".into(),
        _ => words::error(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::ObjectId;

    #[test]
    fn time_left_reads_well() {
        assert_eq!([left(0), left(40), left(61), left(3600), left(7800)], ["ещё 1 с", "ещё 40 с", "ещё 2 мин", "ещё 1 ч", "ещё 2 ч 10 мин"]);
    }

    #[test]
    fn a_copy_tells_its_rate_and_time_left() {
        let j = Job { progress: Some(0.5), bytes: Some(412_000_000 * 240), rate: Some(412_000_000), ..Job::default() };
        assert_eq!(progress(&j), "50% · 412 МБ/с · ещё 2 мин");
        let udisks = Job { progress: Some(0.371), ..Job::default() };
        assert_eq!(progress(&udisks), "37%");
        assert_eq!(progress(&Job::default()), "");
    }

    #[test]
    fn results_and_failures() {
        let c = ImageOp::Create { source: ObjectId::new("sda"), file: "/srv/x/sda.img".into() };
        assert_eq!(done(&c, &Outcome::Done, "Seagate"), "Образ «Seagate» сохранён: /srv/x/sda.img");
        let a = ImageOp::Attach { file: "/srv/x/ubuntu.iso".into(), read_only: true };
        assert_eq!(done(&a, &Outcome::Created(ObjectId::new("loop20")), ""), "Образ «ubuntu.iso» подключён");
        assert_eq!(failed(&c, &OpError::Cancelled), "Создание образа отменено, файл удалён");
        assert!(error(&ImageError::TooBig { image: 3_000_000_000, room: 2_000_000_000 }).contains("3,00 ГБ"));
        let cut = ImageError::Interrupted(Box::new(OpError::Busy("x".into())));
        assert!(error(&cut).starts_with("Восстановление прервано (том занят"));
        assert!(error(&ImageError::OnSource).contains("другом"));
    }
}
