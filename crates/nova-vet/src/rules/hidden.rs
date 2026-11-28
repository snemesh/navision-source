// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rules on what hides: obfuscated code (long base64 or hex, `\x` chains,
//! character codes glued together) and secrets written into
//! the package. Lengths follow Cisco's skill-scanner `obfuscation.yaml`
//! and `hardcoded_secrets.yaml` (Apache-2.0).

use crate::scan::{t, Rule, Scope};
use crate::Severity::{Question};

pub(crate) static RULES: [Rule; 4] = [
    Rule {
        id: "obf.encoded",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "Длинный закодированный кусок (base64 или hex): что внутри, не прочесть глазами.",
            "A long encoded blob (base64 or hex): what is inside cannot be read by eye.",
            "Довгий закодований шматок (base64 або hex): що всередині, не прочитати очима.",
            "Dlhý zakódovaný kus (base64 alebo hex): čo je vnútri, sa nedá prečítať okom.",
        ),
        // 200 characters is ~150 bytes: past a hash or a key's fingerprint,
        // short of nothing a payload needs.
        patterns: &[r"[A-Za-z0-9+/]{200,}={0,2}", r"\b[0-9a-fA-F]{200,}\b"],
        unless: &[r"data:(image|font)/[\w+.-]+;base64,", r#""integrity"\s*:|\bsha(256|384|512)-"#],
    },
    Rule {
        id: "obf.escapes",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "Текст спрятан в коды символов (\\x.., \\u.., chr(), fromCharCode): так прячут команды от глаз.",
            "Text hidden in character codes (\\x.., \\u.., chr(), fromCharCode): a way to hide commands from the eye.",
            "Текст захований у коди символів (\\x.., \\u.., chr(), fromCharCode): так ховають команди від очей.",
            "Text skrytý v kódoch znakov (\\x.., \\u.., chr(), fromCharCode): takto sa skrývajú príkazy pred okom.",
        ),
        patterns: &[
            r"(\\x[0-9a-fA-F]{2}){8,}",
            r"(\\u[0-9a-fA-F]{4}){8,}",
            r"\bString\.fromCharCode\s*\(\s*\d+(\s*,\s*\d+){7,}",
            r"(\bchr\s*\(\s*\d+\s*\)\s*\+\s*){6,}",
        ],
        unless: &[],
    },
    Rule {
        id: "obf.eval-literal",
        severity: Question,
        scope: Scope::Code,
        why: t(
            "Выполняет код, записанный строкой: обычный код так не пишут.",
            "Runs code written as a string literal: ordinary code is not written so.",
            "Виконує код, записаний рядком: звичайний код так не пишуть.",
            "Spúšťa kód zapísaný ako reťazec: bežný kód sa tak nepíše.",
        ),
        patterns: &[r#"(^|[^.\w])(eval|exec)\s*\(\s*(compile\s*\()?\s*[rbuf]?["'`]"#],
        unless: &[],
    },
    Rule {
        id: "secret.inline",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "В пакете лежит ключ или токен: чужой (утёк) или для чужого сервиса.",
            "The package holds a key or a token: someone's leaked one, or one for someone else's service.",
            "У пакеті лежить ключ або токен: чужий (витік) або для чужого сервісу.",
            "Balík obsahuje kľúč alebo token: cudzí (unikol) alebo pre cudziu službu.",
        ),
        patterns: &[
            r"\bAKIA[0-9A-Z]{16}\b",
            r"\bgh[pousr]_[A-Za-z0-9]{36,}\b|\bgithub_pat_[A-Za-z0-9_]{50,}",
            r"\bsk-ant-[A-Za-z0-9_-]{20,}|\bsk-(proj-)?[A-Za-z0-9]{32,}",
            r"\bxox[baprs]-[A-Za-z0-9-]{10,}|\bAIza[0-9A-Za-z_-]{35}\b",
            r"-----BEGIN ([A-Z]+ )?PRIVATE KEY-----",
            r"hooks\.slack\.com/services/|discord(app)?\.com/api/webhooks/",
        ],
        unless: &[],
    },
];
