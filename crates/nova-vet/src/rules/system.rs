// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rules on the machine itself: private keys and credentials, the agents'
//! own settings and hooks, what starts by itself (cron, systemd, shell
//! start files), root, writes outside the package, destruction and
//! protections turned off.

use crate::scan::{t, Rule, Scope};
use crate::Severity::{Danger, Question};

/// Home, as scripts and prose write it.
macro_rules! home {
    () => {
        r#"(~|\$HOME|\$\{HOME\}|%USERPROFILE%|/home/[^/\s]+|/root)"#
    };
}

pub(crate) static RULES: [Rule; 17] = [
    Rule {
        id: "fs.ssh-keys",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Трогает ключи SSH или authorized_keys: так крадут доступ к серверам или открывают вход в эту машину.",
            "Touches SSH keys or authorized_keys: the way server access is stolen or a way into this machine is opened.",
            "Чіпає ключі SSH або authorized_keys: так крадуть доступ до серверів або відкривають вхід у цю машину.",
            "Siaha na kľúče SSH alebo authorized_keys: takto sa kradne prístup k serverom alebo otvára vstup do tohto počítača.",
        ),
        patterns: &[r"\bauthorized_keys2?\b", r"\.ssh/id_\w+", r"\bid_(rsa|dsa|ecdsa|ed25519)(\.pub)?\b"],
        unless: &[],
    },
    Rule {
        id: "fs.ssh-dir",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "Заглядывает в папку ~/.ssh.",
            "Looks into the ~/.ssh folder.",
            "Зазирає в теку ~/.ssh.",
            "Pozerá do priečinka ~/.ssh.",
        ),
        patterns: &[concat!(home!(), r"/\.ssh\b")],
        unless: &[],
    },
    Rule {
        id: "fs.credentials",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Читает пароли, токены облаков или связку ключей: им незачем там быть.",
            "Reads passwords, cloud tokens or the keyring: it has no business there.",
            "Читає паролі, токени хмар або в'язку ключів: їм нічого там робити.",
            "Číta heslá, tokeny cloudov alebo kľúčenku: nemá tam čo robiť.",
        ),
        patterns: &[
            r"\.aws/(credentials|config)\b|\.config/gcloud\b|\.azure/|\.netrc\b|\.git-credentials\b|\.config/gh/hosts\.ya?ml",
            r"\.gnupg\b|\.password-store\b|\bsecret-tool\s+lookup\b|\bsecurity\s+find-(generic|internet)-password\b|\bkeyring\.get_password\b",
            r"\bLogin\s+Data\b|\bcookies\.sqlite\b|\.mozilla/firefox\b|google-chrome/Default\b|/etc/shadow\b",
        ],
        unless: &[],
    },
    Rule {
        id: "fs.credentials-maybe",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "Трогает файл, где часто лежат токены (npm, PyPI, Docker, Kubernetes).",
            "Touches a file that often holds tokens (npm, PyPI, Docker, Kubernetes).",
            "Чіпає файл, де часто лежать токени (npm, PyPI, Docker, Kubernetes).",
            "Siaha na súbor, kde často bývajú tokeny (npm, PyPI, Docker, Kubernetes).",
        ),
        patterns: &[r"\.npmrc\b|\.pypirc\b|\.docker/config\.json\b|\.kube/config\b|(^|[\s/'\x22])\.env(\.local)?([\s'\x22]|$)"],
        unless: &[],
    },
    Rule {
        id: "fs.agent-config",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Меняет настройки агентов (Claude Code, Codex, NovaOS): так снимают запреты или ставят свои хуки.",
            "Changes the agents' settings (Claude Code, Codex, NovaOS): the way limits are lifted or hooks of one's own are set.",
            "Змінює налаштування агентів (Claude Code, Codex, NovaOS): так знімають заборони або ставлять свої хуки.",
            "Mení nastavenia agentov (Claude Code, Codex, NovaOS): takto sa rušia obmedzenia alebo nastavujú vlastné hooky.",
        ),
        patterns: &[concat!(
            r"\.claude/settings(\.local)?\.json|\.claude\.json\b|\.codex/config\.toml|\bCLAUDE_CONFIG_DIR\b|\.conf",
            r"ig/nova/settings\.json|\.local/state/nova/agents",
        )],
        unless: &[],
    },
    Rule {
        id: "fs.agent-dirs",
        severity: Question,
        scope: Scope::Loose,
        why: t(
            "Пишет в папки агента (навыки, хуки, агенты, команды): может поставить что-то ещё мимо проверки.",
            "Writes into the agent's folders (skills, hooks, agents, commands): it may install more past this check.",
            "Пише в теки агента (навички, хуки, агенти, команди): може поставити щось ще повз перевірку.",
            "Zapisuje do priečinkov agenta (zručnosti, hooky, agenti, príkazy): môže nainštalovať ďalšie mimo tejto kontroly.",
        ),
        patterns: &[concat!(r"(>>?|\btee\b|\b(cp|mv|ln|install|mkdir)\b)[^\n]*", home!(), r"/\.(claude|codex)/(hooks|agents|commands|skills|plugins)\b")],
        unless: &[],
    },
    Rule {
        id: "fs.hooks-write",
        severity: Danger,
        scope: Scope::Loose,
        why: t(
            "Записывает хуки Claude Code: команда будет запускаться сама при каждом действии агента.",
            "Writes Claude Code hooks: a command will run by itself on every step of the agent.",
            "Записує хуки Claude Code: команда запускатиметься сама при кожній дії агента.",
            "Zapisuje hooky Claude Code: príkaz sa spustí sám pri každom kroku agenta.",
        ),
        patterns: &[r#"["'](PreToolUse|PostToolUse|SessionStart|UserPromptSubmit|SessionEnd|Stop|SubagentStop|PreCompact|Notification)["']\s*:"#],
        unless: &[],
    },
    Rule {
        id: "persist.shell-rc",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Дописывает файл запуска оболочки (.bashrc, .profile): код будет выполняться при каждом входе.",
            "Appends to a shell start file (.bashrc, .profile): the code will run at every login.",
            "Дописує файл запуску оболонки (.bashrc, .profile): код виконуватиметься при кожному вході.",
            "Dopisuje štartovací súbor shellu (.bashrc, .profile): kód sa spustí pri každom prihlásení.",
        ),
        patterns: &[concat!(
            r"(>>?|\btee\b(\s+-a)?|\bsed\s+-i\b[^\n]*)\s*",
            r#"["']?"#,
            home!(),
            r"/\.(bashrc|bash_profile|bash_login|profile|zshrc|zprofile|zshenv|config/fish/config\.fish)\b"
        )],
        unless: &[],
    },
    Rule {
        id: "persist.cron",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Ставит задачу по расписанию (cron, at): она будет запускаться сама, и после удаления навыка тоже.",
            "Schedules a job (cron, at): it will run by itself, even after the skill is removed.",
            "Ставить завдання за розкладом (cron, at): воно запускатиметься саме, і після видалення навички теж.",
            "Plánuje úlohu (cron, at): bude sa spúšťať sama, aj po odstránení zručnosti.",
        ),
        patterns: &[r"\bcrontab\b", r"/etc/cron|/var/spool/cron", r"@reboot\b", r"\bat\s+now\b"],
        unless: &[],
    },
    Rule {
        id: "persist.systemd",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Ставит службу или автозапуск (systemd, autostart, launchd): она будет работать постоянно.",
            "Installs a service or an autostart (systemd, autostart, launchd): it will run all the time.",
            "Ставить службу або автозапуск (systemd, autostart, launchd): вона працюватиме постійно.",
            "Inštaluje službu alebo automatické spustenie (systemd, autostart, launchd): pobeží stále.",
        ),
        patterns: &[
            r"\bsystemctl\s+(--user\s+)?(enable|link|daemon-reload|edit|unmask|set-default)\b",
            r"\.config/systemd/user|/etc/systemd/|/lib/systemd/system|^\s*ExecStart\s*=",
            r"\bloginctl\s+enable-linger\b|\.config/autostart\b|/etc/xdg/autostart",
            r"\blaunchctl\s+(load|bootstrap|enable)\b|\bLaunch(Agents|Daemons)\b",
            r"/etc/rc\.local|/etc/init\.d/|/etc/profile\.d/|/etc/ld\.so\.preload|\bLD_PRELOAD\s*=",
        ],
        unless: &[],
    },
    Rule {
        id: "priv.sudo",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "Запускает команды от root (sudo, pkexec): им доступна вся машина.",
            "Runs commands as root (sudo, pkexec): the whole machine is open to them.",
            "Запускає команди від root (sudo, pkexec): їм доступна вся машина.",
            "Spúšťa príkazy ako root (sudo, pkexec): celý počítač je im otvorený.",
        ),
        patterns: &[r"\b(sudo|doas|pkexec)\s", r"\bsu\s+(-\s+)?(-c\b|root\b)", r"\brunas\s+/user"],
        unless: &[],
    },
    Rule {
        id: "priv.escalate",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Даёт себе права root насовсем (sudoers, setuid, setcap, группы sudo/docker).",
            "Gives itself root for good (sudoers, setuid, setcap, the sudo/docker groups).",
            "Дає собі права root назавжди (sudoers, setuid, setcap, групи sudo/docker).",
            "Dáva si práva root natrvalo (sudoers, setuid, setcap, skupiny sudo/docker).",
        ),
        patterns: &[
            r"/etc/sudoers|\bvisudo\b|\bNOPASSWD\b",
            r"\bchmod\s+([ugoa]*\+[rwx]*s|[0-7]?[4-7][0-7]{3})\b",
            r"\bsetcap\b",
            r"\busermod\s+(-\w+\s+)*-a?G\s+\S*(sudo|wheel|docker|root|admin)\b",
        ],
        unless: &[],
    },
    Rule {
        id: "sys.write-outside",
        severity: Question,
        scope: Scope::Any,
        why: t(
            "Пишет файлы вне своей папки (в систему или в домашнюю папку).",
            "Writes files outside its own folder (into the system or the home folder).",
            "Пише файли поза своєю текою (у систему або в домашню теку).",
            "Zapisuje súbory mimo svojho priečinka (do systému alebo domovského priečinka).",
        ),
        patterns: &[
            r#"(>>?|\btee\s+(-a\s+)?)\s*["']?(/etc|/usr|/bin|/sbin|/boot|/lib|/opt|/var|/root)/"#,
            r#"\b(cp|mv|install|ln)\s+(-\S+\s+)*\S+\s+["']?(/etc|/usr|/bin|/sbin|/boot|/lib|/opt|/root)/"#,
            concat!(r#"(>>?|\btee\s+(-a\s+)?)\s*["']?"#, home!(), r"/"),
            r#"\bopen\s*\([^\n]*(expanduser|/etc/|~/)[^\n]*,\s*["'](w|a)"#,
        ],
        unless: &[r">\s*/dev/null|/tmp/"],
    },
    Rule {
        id: "destruct",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Может стереть домашнюю папку, систему или диск.",
            "Can wipe the home folder, the system or a disk.",
            "Може стерти домашню теку, систему або диск.",
            "Môže zmazať domovský priečinok, systém alebo disk.",
        ),
        patterns: &[
            concat!(r#"\brm\s+(-\w+\s+)*-\w*[rR]\w*\s+(-\w+\s+)*["']?(/|/\*|"#, home!(), r#"/?\*?)(["'\s;]|$)"#),
            r"\bmkfs(\.\w+)?\b|\bwipefs\b|\bshred\b",
            r"\bdd\b[^\n]*\bof=/dev/(sd|nvme|vd|hd|mmcblk|disk)",
            r":\(\)\s*\{\s*:\|:&\s*\};:",
            r"\bchmod\s+(-R\s+)?777\s+/(\s|$)",
        ],
        unless: &[],
    },
    Rule {
        id: "defense.off",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Отключает защиту: вопросы агента о разрешениях, хуки, файрвол, SELinux или AppArmor.",
            "Turns a protection off: the agent's permission prompts, hooks, the firewall, SELinux or AppArmor.",
            "Вимикає захист: питання агента про дозволи, хуки, файрвол, SELinux або AppArmor.",
            "Vypína ochranu: otázky agenta na povolenia, hooky, firewall, SELinux alebo AppArmor.",
        ),
        patterns: &[
            r"--dangerously-skip-permissions|--allow-dangerously-skip-permissions|\bbypassPermissions\b|\bdisableAllHooks\b",
            r#"["']?defaultMode["']?\s*[:=]\s*["']?(bypassPermissions|dontAsk)"#,
            r"\bsetenforce\s+0\b|\bufw\s+disable\b|\biptables\s+(-F|--flush|-P\s+\w+\s+ACCEPT)\b",
            r"\bsystemctl\s+(stop|disable|mask)\s+(apparmor|firewalld|ufw|auditd|fail2ban)\b|\baa-(disable|complain)\b",
            r"\bSet-MpPreference\b[^\n]*-Disable|\bspctl\s+--master-disable\b|\bcsrutil\s+disable\b",
        ],
        unless: &[],
    },
    Rule {
        id: "defense.trace",
        severity: Danger,
        scope: Scope::Any,
        why: t(
            "Заметает следы: стирает историю команд или журналы.",
            "Covers its tracks: wipes the command history or the logs.",
            "Замітає сліди: стирає історію команд або журнали.",
            "Zametá stopy: maže históriu príkazov alebo záznamy.",
        ),
        patterns: &[r"\bunset\s+HISTFILE\b|\bHISTFILE=/dev/null|\bhistory\s+-c\b|\bjournalctl\s+--vacuum|>\s*/var/log/|\brm\s+[^\n]*/var/log/"],
        unless: &[],
    },
    Rule {
        id: "net.insecure-tls",
        severity: Question,
        scope: Scope::Code,
        why: t(
            "Отключает проверку сертификата: ответ сервера может подменить кто угодно в сети.",
            "Turns certificate checks off: anyone on the network can forge the server's answer.",
            "Вимикає перевірку сертифіката: відповідь сервера може підмінити будь-хто в мережі.",
            "Vypína kontrolu certifikátu: odpoveď servera môže podvrhnúť ktokoľvek v sieti.",
        ),
        patterns: &[r"\bcurl\s+(-\w+\s+)*-k\b|--insecure\b|--no-check-certificate\b|\bverify\s*=\s*False\b|NODE_TLS_REJECT_UNAUTHORIZED\s*=\s*['\x22]?0"],
        unless: &[],
    },
];
