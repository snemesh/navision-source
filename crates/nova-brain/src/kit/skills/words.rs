// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the skills' jobs say: their outcomes and errors, and the new
//! skill's template, in the person's language.

nova_words::phrases! {
    pub fn cancelled() { ru: "Отменено", en: "Cancelled", uk: "Скасовано", sk: "Zrušené" }
    pub fn failed() { ru: "не удалось", en: "failed", uk: "не вдалося", sk: "nepodarilo sa" }
    pub fn no_source() {
        ru: "Укажите папку, архив или git-адрес навыка",
        en: "Give the skill's folder, archive or git address",
        uk: "Вкажіть теку, архів або git-адресу навички",
        sk: "Zadajte priečinok, archív alebo git adresu zručnosti",
    }
    pub fn not_a_source(text: &str) {
        ru: "Не понимаю «{text}»: нужна папка, архив (.zip, .skill, .tar.gz) или git-адрес",
        en: "Cannot tell what «{text}» is: give a folder, an archive (.zip, .skill, .tar.gz) or a git address",
        uk: "Не розумію «{text}»: потрібна тека, архів (.zip, .skill, .tar.gz) або git-адреса",
        sk: "Nerozumiem «{text}»: treba priečinok, archív (.zip, .skill, .tar.gz) alebo git adresu",
    }
    pub fn not_there(path: &str) { ru: "{path} нет", en: "{path} is not there", uk: "{path} немає", sk: "{path} neexistuje" }
    pub fn not_an_archive(name: &str) {
        ru: "{name} — не архив навыка (.zip, .skill, .tar.gz)",
        en: "{name} is not a skill's archive (.zip, .skill, .tar.gz)",
        uk: "{name} — не архів навички (.zip, .skill, .tar.gz)",
        sk: "{name} nie je archív zručnosti (.zip, .skill, .tar.gz)",
    }
    pub fn not_in_repo(what: &str) {
        ru: "В репозитории нет {what}",
        en: "The repository has no {what}",
        uk: "У репозиторії немає {what}",
        sk: "Repozitár nemá {what}",
    }
    pub fn http_failed(host: &str, status: u16) {
        ru: "{host} ответил {status}",
        en: "{host} answered {status}",
        uk: "{host} відповів {status}",
        sk: "{host} odpovedal {status}",
    }
    pub fn no_skill_in(origin: &str) {
        ru: "В {origin} нет навыка: нет папки с SKILL.md",
        en: "{origin} has no skill: no folder with SKILL.md",
        uk: "У {origin} немає навички: немає теки з SKILL.md",
        sk: "{origin} nemá zručnosť: žiadny priečinok so SKILL.md",
    }
    pub fn no_such_skill(name: &str, origin: &str) {
        ru: "В {origin} нет навыка {name}",
        en: "{origin} has no skill {name}",
        uk: "У {origin} немає навички {name}",
        sk: "{origin} nemá zručnosť {name}",
    }
    pub fn taken(name: &str, at: &str) {
        ru: "Навык {name} уже есть ({at}). Удалите его или дайте другое имя.",
        en: "There is a skill {name} already ({at}). Remove it or give another name.",
        uk: "Навичка {name} вже є ({at}). Видаліть її або дайте іншу назву.",
        sk: "Zručnosť {name} už existuje ({at}). Odstráňte ju alebo zvoľte iný názov.",
    }
    pub fn bad_name() {
        ru: "Имя навыка — латинские буквы, цифры и дефисы, до 64 знаков",
        en: "A skill's name is Latin letters, digits and hyphens, up to 64",
        uk: "Назва навички — латинські літери, цифри й дефіси, до 64 знаків",
        sk: "Názov zručnosti sú latinské písmená, číslice a pomlčky, najviac 64",
    }
    pub fn not_removable() {
        ru: "Этот навык не удалить отсюда: он из плагина или claude.ai",
        en: "This skill cannot be removed here: it comes from a plugin or claude.ai",
        uk: "Цю навичку не видалити звідси: вона з плагіна або claude.ai",
        sk: "Túto zručnosť tu nemožno odstrániť: je z doplnku alebo z claude.ai",
    }
    pub fn template_about() {
        ru: "Что делает навык и когда Claude должен его применять: одно-два предложения.",
        en: "What the skill does and when Claude should use it, in a sentence or two.",
        uk: "Що робить навичка і коли Claude має її застосовувати: одне-два речення.",
        sk: "Čo zručnosť robí a kedy ju má Claude použiť, v jednej-dvoch vetách.",
    }
    pub fn template_body() {
        ru: "## Когда применять\n\n- …\n\n## Шаги\n\n1. …\n\n## Пример\n\n…",
        en: "## When to use\n\n- …\n\n## Steps\n\n1. …\n\n## Example\n\n…",
        uk: "## Коли застосовувати\n\n- …\n\n## Кроки\n\n1. …\n\n## Приклад\n\n…",
        sk: "## Kedy použiť\n\n- …\n\n## Kroky\n\n1. …\n\n## Príklad\n\n…",
    }
}
