// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Recognize only standalone acknowledgments after acceptance. Anything else
//! remains work for the dispatcher to interpret; no keyword guesses about tasks.

pub(super) fn only_ack(text: &str) -> bool {
    let normalized = text.trim().trim_end_matches(['.', '!', '…']).trim().to_lowercase();
    matches!(normalized.as_str(),
        "спасибо" | "спасибо большое" | "большое спасибо" | "огромное спасибо" | "спасибо огромное" |
        "спасибо за помощь" | "благодарю" | "благодарю тебя" | "понятно" | "ок" | "окей" |
        "thanks" | "thank you" | "thanks a lot" | "thank you very much" | "ok" | "okay" |
        "дякую" | "дуже дякую" | "дякую за допомогу" | "ďakujem" | "díky"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gratitude_with_a_request_is_never_swallowed() {
        for text in ["Спасибо, теперь исправь поиск", "thanks, also add a test", "спасибо?", "ок, продолжай", "", "👍 исправь"] {
            assert!(!only_ack(text), "{text}");
        }
        for text in ["Спасибо!", "Спасибо большое.", "Thank you", "Дякую!", "ďakujem…"] {
            assert!(only_ack(text), "{text}");
        }
    }
}
