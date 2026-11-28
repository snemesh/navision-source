// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What checking a model server and keeping its profiles say: each step of a check, why a profile is refused.

nova_words::phrases! {
    pub fn works() { ru: "Работает", en: "Works", uk: "Працює", sk: "Funguje" }
    pub fn key_refused() { ru: "Ключ не принят", en: "Key refused", uk: "Ключ не прийнято", sk: "Kľúč neprijatý" }
    pub fn no_answer() { ru: "Нет ответа", en: "No answer", uk: "Немає відповіді", sk: "Bez odpovede" }
    pub fn no_model() { ru: "Нет такой модели", en: "No such model", uk: "Немає такої моделі", sk: "Taký model nie je" }
    pub fn server_error() { ru: "Ошибка сервера", en: "Server error", uk: "Помилка сервера", sk: "Chyba servera" }
    pub fn none_said() { ru: "нет ответа", en: "no answer", uk: "немає відповіді", sk: "bez odpovede" }
    pub fn key_taken() { ru: "Ключ принят", en: "Key accepted", uk: "Ключ прийнято", sk: "Kľúč prijatý" }
    pub fn key_missing() {
        ru: "Сервер требует ключ, а его нет",
        en: "The server needs a key, and there is none",
        uk: "Сервер вимагає ключ, а його немає",
        sk: "Server vyžaduje kľúč, no žiadny nie je",
    }
    pub fn server_failed() {
        ru: "Сервер ответил ошибкой",
        en: "The server answered with an error",
        uk: "Сервер відповів помилкою",
        sk: "Server odpovedal chybou",
    }
    pub fn ms(n: u128) { ru: "{n} мс", en: "{n} ms", uk: "{n} мс", sk: "{n} ms" }
    pub fn address_silent(why: &str) {
        ru: "Адрес не отвечает: {why}",
        en: "The address does not answer: {why}",
        uk: "Адреса не відповідає: {why}",
        sk: "Adresa neodpovedá: {why}",
    }
    pub fn address_answers(took: &str) {
        ru: "Адрес отвечает · {took}",
        en: "The address answers · {took}",
        uk: "Адреса відповідає · {took}",
        sk: "Adresa odpovedá · {took}",
    }
    pub fn key_not_taken(status: u16, chars: usize) {
        ru: "Сервер не принял ключ ({status} · в ключе знаков: {chars})",
        en: "The server refused the key ({status} · characters in the key: {chars})",
        uk: "Сервер не прийняв ключ ({status} · знаків у ключі: {chars})",
        sk: "Server neprijal kľúč ({status} · znakov v kľúči: {chars})",
    }
    pub fn no_list(url: &str) {
        ru: "По адресу нет списка моделей ({url}): проверьте адрес и тип сервера",
        en: "No model list at the address ({url}): check the address and the server type",
        uk: "За адресою немає списку моделей ({url}): перевірте адресу і тип сервера",
        sk: "Na adrese nie je zoznam modelov ({url}): skontrolujte adresu a typ servera",
    }
    pub fn model_missing(model: &str, there: &str) {
        ru: "Модели «{model}» на сервере нет; есть: {there}",
        en: "The server has no model «{model}»; it has: {there}",
        uk: "Моделі «{model}» на сервері немає; є: {there}",
        sk: "Model «{model}» na serveri nie je; je tam: {there}",
    }
    pub fn model_there(model: &str) {
        ru: "Модель {model} есть на сервере",
        en: "The server has model {model}",
        uk: "Модель {model} є на сервері",
        sk: "Model {model} je na serveri",
    }
    pub fn name_profile() { ru: "Укажите имя профиля", en: "Give the profile a name", uk: "Вкажіть назву профілю", sk: "Zadajte názov profilu" }
    pub fn http_only() {
        ru: "Адрес сервера начинается с http:// или https://",
        en: "A server address starts with http:// or https://",
        uk: "Адреса сервера починається з http:// або https://",
        sk: "Adresa servera začína na http:// alebo https://",
    }
    pub fn no_spaces() {
        ru: "В адресе сервера не должно быть пробелов",
        en: "A server address has no spaces",
        uk: "В адресі сервера не має бути пробілів",
        sk: "V adrese servera nesmú byť medzery",
    }
    pub fn key_not_saved() {
        ru: "Не удалось сохранить ключ: разблокируйте связку ключей",
        en: "Could not save the key: unlock the keyring",
        uk: "Не вдалося зберегти ключ: розблокуйте в'язку ключів",
        sk: "Kľúč sa nepodarilo uložiť: odomknite kľúčenku",
    }
    pub fn no_secret_tool() {
        ru: "Не найден secret-tool: установите пакет libsecret-tools",
        en: "secret-tool not found: install the libsecret-tools package",
        uk: "Не знайдено secret-tool: встановіть пакет libsecret-tools",
        sk: "secret-tool sa nenašiel: nainštalujte balík libsecret-tools",
    }
    pub fn name_too_long(n: usize) {
        ru: "Имя профиля длиннее {n} знаков",
        en: "The profile name is longer than {n} characters",
        uk: "Назва профілю довша за {n} знаків",
        sk: "Názov profilu je dlhší ako {n} znakov",
    }
    pub fn keyring_silent(min: u64) {
        ru: "Связка ключей не ответила за {min} мин: разблокируйте её и отправьте сообщение снова",
        en: "The keyring did not answer in {min} min: unlock it and send the message again",
        uk: "В'язка ключів не відповіла за {min} хв: розблокуйте її і надішліть повідомлення знову",
        sk: "Kľúčenka neodpovedala za {min} min: odomknite ju a pošlite správu znova",
    }
    pub fn retired_profile(name: &str) {
        ru: "Имя «{name}» принадлежало удалённому профилю. Выберите новое имя.",
        en: "«{name}» belonged to a deleted profile. Choose a new name.",
        uk: "Назва «{name}» належала видаленому профілю. Виберіть нову назву.",
        sk: "Názov «{name}» patril odstránenému profilu. Vyberte nový názov.",
    }
    pub fn profile_exists(name: &str) {
        ru: "Профиль «{name}» уже есть",
        en: "Profile «{name}» already exists",
        uk: "Профіль «{name}» уже є",
        sk: "Profil «{name}» už existuje",
    }
    pub fn no_profile(name: &str) {
        ru: "Профиль «{name}» не найден. Серверы — в окне «Помощник»: «Кто делает» → «Серверы моделей…».",
        en: "Profile «{name}» not found. Servers are in the Assistant window: «Who does it» → «Model servers…».",
        uk: "Профіль «{name}» не знайдено. Сервери — у вікні «Помічник»: «Хто робить» → «Сервери моделей…».",
        sk: "Profil «{name}» sa nenašiel. Servery sú v okne Asistent: «Kto to robí» → «Servery modelov…».",
    }
    pub fn no_key(name: &str) {
        ru: "Для профиля «{name}» нет ключа в связке ключей (или она заблокирована). Откройте профиль в окне «Помощник» и введите ключ; серверу без ключа \
             подойдёт любое слово.",
        en: "The keyring has no key for profile «{name}» (or it is locked). Open the profile in the Assistant window and enter the key; any word will do for a \
             server without one.",
        uk: "Для профілю «{name}» немає ключа у в'язці ключів (або вона заблокована). Відкрийте профіль у вікні «Помічник» і введіть ключ; серверу без ключа \
             підійде будь-яке слово.",
        sk: "Pre profil «{name}» nie je v kľúčenke kľúč (alebo je zamknutá). Otvorte profil v okne Asistent a zadajte kľúč; serveru bez kľúča postačí \
             akékoľvek slovo.",
    }
}
