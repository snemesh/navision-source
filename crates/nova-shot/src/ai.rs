// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the AI arrow asks and what comes of the answer: the prompts the
//! user picks from, the message with the arrows' places, and the text that
//! goes to the clipboard and next to the picture.

use crate::geom::Pt;
use std::path::Path;

/// A prompt the user can pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub prompt: &'static str,
}

/// The prompts that come with the editor; the user's own is the last choice.
pub const PRESETS: [Preset; 2] = [
    Preset {
        name: "Промт для разработчика",
        prompt: "Перед тобой снимок экрана. Фиолетовые стрелки с номерами указывают на места, которые меня беспокоят.\n\
Для каждой стрелки назови элемент, на который она указывает (по его тексту или виду), что с ним не так и как должно быть — самой маленькой правкой, которая это исправит.\n\
Пиши только о том, на что указывают стрелки. Не ищи другие недочёты, не предлагай переделать остальное и не меняй задуманный вид: \
всё, на что стрелки не указывают, считается правильным. Если не понимаешь, что не так в отмеченном месте, так и скажи.\n\
Оформи ответ как готовый промт для разработчика (например, для Claude Code): одна строка контекста, затем по пункту на стрелку — номер, где, что не так, как должно быть. Пиши по-русски, коротко, без вступлений и без вопросов ко мне.",
    },
    Preset {
        name: "Что это?",
        prompt: "Перед тобой снимок экрана. Фиолетовые стрелки с номерами указывают на места, о которых я спрашиваю. Для каждой стрелки объясни, что это за элемент и что он делает. Коротко, по-русски, без вступлений.",
    },
];

/// The name of the user's own prompt in the list.
pub const OWN: &str = "Свой промт";

/// Added to the agent's own instructions: it looks, it does not act.
pub const INSTRUCTIONS: &str = "Пользователь NovaOS прислал снимок экрана с пометками. Отвечай по самому снимку: не запускай команды, не читай и не меняй файлы.";

/// The message to the agent: the prompt, then where each arrow points, in
/// the picture's pixels and as a share of its size.
pub fn message(prompt: &str, arrows: &[(u32, Pt, Pt)], size: (u32, u32)) -> String {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let mut out = format!("{}\n\nСнимок {}×{} пикселей приложен.", prompt.trim(), size.0, size.1);
    if !arrows.is_empty() {
        out.push_str(" Стрелки (пиксели снимка от левого верхнего угла):");
        for (n, from, to) in arrows {
            out.push_str(&format!(
                "\n№{n}: от ({:.0}, {:.0}) к ({:.0}, {:.0}) — острие примерно на {:.0} % ширины и {:.0} % высоты.",
                from.0,
                from.1,
                to.0,
                to.1,
                to.0 / w * 100.0,
                to.1 / h * 100.0
            ));
        }
    }
    out
}

/// The answer as text on the clipboard: it, then where the picture is
/// (Claude Code reads a picture by its path).
pub fn clipboard_text(answer: &str, picture: &Path) -> String {
    format!("{}\n\nСнимок: {}", answer.trim(), picture.display())
}

/// The answer as a Markdown file next to the picture, showing it.
pub fn markdown(answer: &str, picture_name: &str) -> String {
    format!("{}\n\n![Снимок экрана](<{}>)\n", answer.trim(), picture_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_message_says_where_the_arrows_point() {
        let m = message("  Что тут?  ", &[(1, (10.0, 20.0), (500.0, 250.0)), (2, (0.0, 0.0), (1000.0, 1000.0))], (1000, 1000));
        assert!(m.starts_with("Что тут?\n\nСнимок 1000×1000"));
        assert!(m.contains("№1: от (10, 20) к (500, 250) — острие примерно на 50 % ширины и 25 % высоты."), "{m}");
        assert!(m.contains("№2:"));
        assert!(!message("x", &[], (10, 10)).contains("Стрелки"));
    }

    #[test]
    fn the_answer_goes_out_with_the_picture() {
        let t = clipboard_text("Кнопка съехала.\n", Path::new("/home/u/Снимок 1.png"));
        assert_eq!(t, "Кнопка съехала.\n\nСнимок: /home/u/Снимок 1.png");
        assert_eq!(markdown("Ответ", "Снимок экрана 1.png"), "Ответ\n\n![Снимок экрана](<Снимок экрана 1.png>)\n");
        assert!(PRESETS.iter().all(|p| !p.prompt.is_empty()));
    }
}
