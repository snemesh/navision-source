// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Names the windows show: reasoning levels, server kinds, where a session came from, the roles of models.

nova_words::phrases! {
    pub fn no_thinking() { ru: "Без рассуждений", en: "No reasoning", uk: "Без міркувань", sk: "Bez uvažovania" }
    pub fn minimal() { ru: "Минимальное", en: "Minimal", uk: "Мінімальне", sk: "Minimálne" }
    pub fn low() { ru: "Низкое", en: "Low", uk: "Низьке", sk: "Nízke" }
    pub fn medium() { ru: "Среднее", en: "Medium", uk: "Середнє", sk: "Stredné" }
    pub fn high() { ru: "Высокое", en: "High", uk: "Високе", sk: "Vysoké" }
    pub fn very_high() { ru: "Очень высокое", en: "Very high", uk: "Дуже високе", sk: "Veľmi vysoké" }
    pub fn max() { ru: "Максимальное", en: "Maximum", uk: "Максимальне", sk: "Maximálne" }
    pub fn ultra() { ru: "Предельное", en: "Ultra", uk: "Граничне", sk: "Krajné" }
    pub fn anthropic() { ru: "Anthropic-совместимый", en: "Anthropic-compatible", uk: "Anthropic-сумісний", sk: "Kompatibilný s Anthropic" }
    pub fn openai() { ru: "OpenAI-совместимый", en: "OpenAI-compatible", uk: "OpenAI-сумісний", sk: "Kompatibilný s OpenAI" }
    pub fn from_terminal() { ru: "из терминала", en: "from the terminal", uk: "з термінала", sk: "z terminálu" }
    pub fn from_app() { ru: "из приложения", en: "from the app", uk: "із застосунку", sk: "z aplikácie" }
    pub fn from_editor() { ru: "из редактора", en: "from the editor", uk: "з редактора", sk: "z editora" }
    pub fn from_sdk() { ru: "из SDK", en: "from the SDK", uk: "із SDK", sk: "zo SDK" }
    pub fn from_nova() { ru: "из Помощника", en: "from Assistant", uk: "з Помічника", sk: "z Asistenta" }
    pub fn dispatcher() { ru: "Диспетчер", en: "Dispatcher", uk: "Диспетчер", sk: "Dispečer" }
    pub fn tasks() { ru: "Задачи", en: "Tasks", uk: "Задачі", sk: "Úlohy" }
    pub fn subtasks() { ru: "Подзадачи", en: "Subtasks", uk: "Підзадачі", sk: "Podúlohy" }
    pub fn guard() { ru: "Охрана", en: "Guard", uk: "Охорона", sk: "Stráž" }
}
