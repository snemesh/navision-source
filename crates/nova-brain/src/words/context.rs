// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The words of the context chip and its menu.

nova_words::phrases! {
    fn thousands(n: &str) { ru: "{n} тыс.", en: "{n}K", uk: "{n} тис.", sk: "{n} tis." }
    fn millions(n: &str) { ru: "{n} млн", en: "{n}M", uk: "{n} млн", sk: "{n} mil." }
    pub fn caption() { ru: "Контекст · этот чат", en: "Context · this chat", uk: "Контекст · цей чат", sk: "Kontext · tento chat" }
    pub fn of(used: &str, window: &str) {
        ru: "{used} из {window} токенов",
        en: "{used} of {window} tokens",
        uk: "{used} з {window} токенів",
        sk: "{used} z {window} tokenov",
    }
    pub fn why() {
        ru: "Когда контекст заполнится, NovaOS в спокойный момент сделает выжимку и продолжит в новой сессии \
            (Настройки → Контекст). Сожмите раньше, чтобы освободить место перед большой задачей.",
        en: "As the context fills up, NovaOS sums the conversation up at a calm moment and goes on in a new session \
            (Settings → Context). Compact earlier to make room before a big task.",
        uk: "Коли контекст заповниться, NovaOS у спокійну мить зробить вижимку і продовжить у новій сесії \
            (Налаштування → Контекст). Стисніть раніше, щоб звільнити місце перед великою задачею.",
        sk: "Keď sa kontext plní, NovaOS v pokojnej chvíli zhrnie rozhovor a pokračuje v novej relácii \
            (Nastavenia → Kontext). Zhrňte skôr, aby ste uvoľnili miesto pred veľkou úlohou.",
    }
    pub fn limited(window: &str, model: &str) {
        ru: "Предел {window} · модель держит {model}",
        en: "Limit {window} · the model holds {model}",
        uk: "Межа {window} · модель тримає {model}",
        sk: "Limit {window} · model unesie {model}",
    }
    pub fn guessed(window: &str) {
        ru: "Сервер не сказал окно модели: считаю {window}",
        en: "The server told no window: counted as {window}",
        uk: "Сервер не сказав вікно моделі: рахую {window}",
        sk: "Server nepovedal okno modelu: počítam {window}",
    }
    pub fn compact_now() { ru: "Сжать сейчас", en: "Compact now", uk: "Стиснути зараз", sk: "Zhrnúť teraz" }
    pub fn busy() {
        ru: "Сжать можно, когда агент закончит ход",
        en: "Compacting waits for the agent's turn to end",
        uk: "Стиснути можна, коли агент закінчить хід",
        sk: "Zhrnúť sa dá, keď agent dokončí ťah",
    }
    pub fn chip(share: &str) { ru: "Контекст {share}", en: "Context {share}", uk: "Контекст {share}", sk: "Kontext {share}" }
}

/// «124 тыс.», «1,2 млн», «900».
pub fn tokens(n: u64) -> String {
    let decimal = |x: f64| {
        let s = if x < 10.0 && x.fract() >= 0.05 { format!("{x:.1}") } else { format!("{x:.0}") };
        if nova_words::lang::current() == nova_words::lang::Lang::En { s } else { s.replace('.', ",") }
    };
    match n {
        n if n >= 1_000_000 => millions(&decimal(n as f64 / 1e6)),
        n if n >= 1_000 => thousands(&format!("{:.0}", n as f64 / 1e3)),
        n => n.to_string(),
    }
}
