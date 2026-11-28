// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Превью» says when an element of its page is picked for the chat.

type Shown<'a> = &'a dyn std::fmt::Display;

nova_words::phrases! {
    /// The draft's line before the element's HTML.
    pub fn picked(url: &str, selector: &str) {
        ru: "Элемент на странице {url}: `{selector}`",
        en: "Element on the page {url}: `{selector}`",
        uk: "Елемент на сторінці {url}: `{selector}`",
        sk: "Prvok na stránke {url}: `{selector}`",
    }
    /// Over the composer while a click on the page is awaited.
    pub fn picking() {
        ru: "Щёлкните элемент на странице рядом · Esc на ней — отмена",
        en: "Click an element on the page beside · Esc on it cancels",
        uk: "Клацніть елемент на сторінці поруч · Esc на ній — скасування",
        sk: "Kliknite na prvok na stránke vedľa · Esc na nej zruší výber",
    }
    pub fn no_page() {
        ru: "Сначала откройте страницу из «Превью»: элемент выбирают на ней",
        en: "Open a page from «Preview» first: the element is picked on it",
        uk: "Спершу відкрийте сторінку з «Превʼю»: елемент вибирають на ній",
        sk: "Najprv otvorte stránku z «Náhľadu»: prvok sa vyberá na nej",
    }
    pub fn pick_failed(why: Shown<'_>) {
        ru: "Элемент не выбран: {why}",
        en: "No element picked: {why}",
        uk: "Елемент не вибрано: {why}",
        sk: "Prvok nie je vybraný: {why}",
    }
}
