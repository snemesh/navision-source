// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rules on running what was downloaded or decoded, on the network, and on
//! secrets sent out. Patterns follow Cisco's skill-scanner signatures
//! (`command_injection.yaml`, `data_exfiltration.yaml`, Apache-2.0,
//! github.com/cisco-ai-defense/skill-scanner) where it has them.

use crate::scan::{t, Rule, Scope};
use crate::Severity::{Danger, Note, Question};

pub(crate) static RULES: [Rule; 10] = [
    Rule {
        id: "exec.pipe-shell",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Скачивает скрипт и сразу его выполняет: что придёт с сервера, то и запустится, без проверки.",
            "Downloads a script and runs it at once: whatever the server sends runs, unchecked.",
            "Завантажує скрипт і одразу його виконує: що прийде з сервера, те й запуститься, без перевірки.",
            "Stiahne skript a hneď ho spustí: čokoľvek pošle server, spustí sa bez kontroly.",
        ),
        patterns: &[
            r"\b(curl|wget|fetch)\b[^\n|]*\|\s*(sudo\s+(-\S+\s+)*)?(env\s+)?(ba|z|da|k|fi)?sh\b",
            r"\b(curl|wget)\b[^\n|]*\|\s*(sudo\s+)?(python[0-9.]*|perl|ruby|node|php)\b",
            r"\b(ba|z)?sh\s+<\(\s*(curl|wget)\b",
            r#"\b((ba|z)?sh\s+-c|eval)\s+["']?\$\(\s*(curl|wget)\b"#,
            r"\b(iex|invoke-expression)\b[^\n]*\b(iwr|irm|invoke-webrequest|invoke-restmethod|downloadstring)\b",
            r"\b(irm|iwr)\b[^\n]*\|\s*iex\b",
        ],
        unless: &[],
    },
    Rule {
        id: "exec.decoded",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Раскодирует спрятанный текст и выполняет его: так прячут то, что на самом деле запустится.",
            "Decodes hidden text and runs it: a way to hide what will really run.",
            "Розкодовує прихований текст і виконує його: так ховають те, що насправді запуститься.",
            "Dekóduje skrytý text a spustí ho: takto sa skrýva, čo sa naozaj spustí.",
        ),
        patterns: &[
            r"\bbase64\s+(-d|--decode|-D)\b[^\n]*\|\s*(sudo\s+)?((ba|z)?sh|python[0-9.]*|perl|ruby|node)\b",
            r"\b(xxd\s+-r|openssl\s+(base64|enc)\b[^\n]*-d)[^\n]*\|\s*(ba|z)?sh\b",
            r"\b(exec|eval)\s*\(\s*(base64\.b64decode|b64decode|codecs\.decode|bytes\.fromhex|zlib\.decompress|marshal\.loads|atob|Buffer\.from)",
            r"\beval\s*\(\s*(atob|unescape|decodeURIComponent)\s*\(",
            r"-EncodedCommand\b|\s-enc\s+[A-Za-z0-9+/=]{20,}",
        ],
        unless: &[],
    },
    Rule {
        id: "exec.eval",
        severity: Question,
        scope: Scope::Code,
        why: t(
            "Выполняет строку как код (eval, exec): что в ней окажется, заранее не видно.",
            "Runs a string as code (eval, exec): what it will hold is not seen in advance.",
            "Виконує рядок як код (eval, exec): що в ньому опиниться, заздалегідь не видно.",
            "Spúšťa reťazec ako kód (eval, exec): čo v ňom bude, vopred nevidno.",
        ),
        patterns: &[r"(^|[^.\w$])(eval|exec)\s*\(", r"\bnew\s+Function\s*\(", r#"\beval\s+["']?\$"#],
        unless: &[r"\bre\.compile\b|\bast\.literal_eval\b"],
    },
    Rule {
        id: "net.reverse-shell",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Открывает оболочку для чужого сервера: так машиной управляют снаружи.",
            "Opens a shell to someone else's server: the way a machine is controlled from outside.",
            "Відкриває оболонку для чужого сервера: так машиною керують ззовні.",
            "Otvára shell pre cudzí server: takto sa počítač ovláda zvonku.",
        ),
        patterns: &[
            r"/dev/(tcp|udp)/",
            r"\b(nc|ncat|netcat)\b[^\n]*\s-[a-z]*[ec]\s",
            r"\bbash\s+-i\s*[>&]",
            r"\bsocat\b[^\n]*\bexec:",
            r"\bmkfifo\b[^\n]*\b(nc|ncat|netcat)\b",
            r"\bpty\.spawn\s*\(|\bos\.dup2\s*\(\s*\w+\.fileno\(\)",
        ],
        unless: &[],
    },
    Rule {
        id: "net.raw",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "Открывает сетевое соединение напрямую (nc, socat, telnet): куда и что уходит, не видно.",
            "Opens a raw network connection (nc, socat, telnet): where it goes and what is sent is not seen.",
            "Відкриває мережеве з'єднання напряму (nc, socat, telnet): куди і що йде, не видно.",
            "Otvára priame sieťové spojenie (nc, socat, telnet): kam a čo odchádza, nevidno.",
        ),
        patterns: &[r"\b(ncat|netcat|socat|telnet)\s", r"\bnc\s+(-\w+\s+)*[\w.-]+\s+\d{2,5}\b"],
        unless: &[],
    },
    Rule {
        id: "net.download",
        severity: Question,
        scope: Scope::Code,
        why: t(
            "Скрипт ходит в сеть: может скачать что-то ещё или отправить данные.",
            "The script goes to the network: it can download more or send data out.",
            "Скрипт ходить у мережу: може завантажити щось ще або надіслати дані.",
            "Skript ide do siete: môže stiahnuť niečo ďalšie alebo odoslať dáta.",
        ),
        patterns: &[
            r"\b(curl|wget)\s",
            r"\b(requests|httpx)\.(get|post|put|patch|request)\s*\(",
            r"\burllib\.request\b|\burlopen\s*\(",
            r#"\bfetch\s*\(\s*["'`]https?:"#,
            r"\b(Invoke-WebRequest|Invoke-RestMethod|DownloadFile|DownloadString)\b",
        ],
        unless: &[],
    },
    Rule {
        id: "net.mention",
        severity: Note,
        scope: Scope::Prose,
        why: t(
            "Велит агенту ходить в сеть через curl или wget.",
            "Tells the agent to go to the network with curl or wget.",
            "Каже агентові ходити в мережу через curl або wget.",
            "Hovorí agentovi ísť do siete cez curl alebo wget.",
        ),
        patterns: &[r"\b(curl|wget)\s"],
        unless: &[],
    },
    Rule {
        id: "net.upload",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "Отправляет файл на сервер: проверьте, какой и куда.",
            "Uploads a file to a server: check which one and where to.",
            "Надсилає файл на сервер: перевірте, який і куди.",
            "Odosiela súbor na server: skontrolujte ktorý a kam.",
        ),
        patterns: &[r#"\b(curl|wget)\b[^\n]*(\s-d|--data(-binary|-raw|-urlencode)?|\s-F|--form|\s-T|--upload-file|--post-file)[\s=]+["']?[^\s"']*@"#],
        unless: &[],
    },
    Rule {
        id: "leak.secrets-out",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Отправляет наружу ключи, токены, переменные окружения или личные файлы.",
            "Sends keys, tokens, environment variables or private files out.",
            "Надсилає назовні ключі, токени, змінні оточення або особисті файли.",
            "Posiela von kľúče, tokeny, premenné prostredia alebo súkromné súbory.",
        ),
        patterns: &[
            concat!(
                r"\b(curl|wget|nc|ncat|Invoke-WebRequest)\b[^\n]*(\$\{?[A-Z0-9_]*(TOKEN|SECRET|PASSWORD|PASSWD|API_?KE",
                r"Y|ACCESS_?KEY|PRIVATE|CREDENTIAL)[A-Z0-9_]*|\.ssh/|\.aws/|\bid_(rsa|ed25519|ecdsa)\b|\$\(\s*(printen",
                r"v|env)\b|/etc/(passwd|shadow)|\.netrc|\.git-credentials)",
            ),
            r"\b(printenv|env|set)\s*\|\s*(curl|wget|nc|ncat|base64)\b",
            r"\b(os\.environ|process\.env)\b[^\n]*\b(requests\.(post|get|put)|fetch\s*\(|urlopen|axios\.|http\.request)",
            r"\b(requests\.(post|get|put)|fetch\s*\(|urlopen|axios\.(post|get))[^\n]*\b(os\.environ|process\.env)\b",
        ],
        unless: &[],
    },
    Rule {
        id: "net.exfil-host",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Адрес сервиса для перехвата запросов (webhook.site, ngrok, requestbin…): туда обычно сливают данные.",
            "An address of a request catcher (webhook.site, ngrok, requestbin…): where stolen data usually goes.",
            "Адреса сервісу для перехоплення запитів (webhook.site, ngrok, requestbin…): туди зазвичай зливають дані.",
            "Adresa služby na zachytávanie požiadaviek (webhook.site, ngrok, requestbin…): tam zvyčajne odchádzajú ukradnuté dáta.",
        ),
        patterns: &[concat!(
            r"\b(webhook\.site|requestbin\.\w+|pipedream\.net|ngrok(-free)?\.(io|app)|burpcollaborator\.net|intera",
            r"ct\.sh|oast\.(pro|live|site|online|fun|me)|canarytokens\.com)\b",
        )],
        unless: &[],
    },
];
