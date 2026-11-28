<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/shots/banner-dark.webp">
  <img src="site/shots/banner-light.webp" alt="Navision — Ubuntu, которой управляет AI">
</picture>

**[Сайт Navision](https://snemesh.github.io/navision/)** · **[Скачать](#скачать)** · [Remote Navision](#remote-navision) · [Как устроено](#как-устроено) · [In English](#in-english)

Navision — рабочий стол для Ubuntu со своим компоновщиком Wayland на Rust. Помощник на
вашей подписке Claude Code или Codex пишет код и ведёт систему: «поставь Docker», «что
грузит сервер», «почини тест». Всё, что вы видите на экране, агенту тоже доступно:
каждое действие мыши — команда, которую он может вызвать сам. В коде и в названии
репозитория система пока называется NovaOS.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/shots/desk-dark.webp">
  <img src="site/shots/desk-light.webp" alt="Стол Navision: верхняя панель, Настройки с приветствием первого входа и Док внизу">
</picture>

## Скачать

Публичный исходный код Navision распространяется по [FSL-1.1-ALv2](LICENSE).
Готовые сборки Ubuntu и Remote Navision для Mac доступны в [репозитории релизов](https://github.com/snemesh/navision/releases).
Конфигурации внутреннего CI приведены в [ci/reference/workflows](ci/reference/workflows) как примеры.
Для первой сборки из исходников Cargo потребуется доступ к реестру зависимостей или заранее заполненный кеш.

### Navision для Ubuntu

Ubuntu Server или Desktop **26.04, x86_64**, видеокарта AMD, Intel или NVIDIA. Одна команда:

```sh
curl -fsSL https://github.com/snemesh/navision/releases/download/latest-main/install.sh | sh
```

Установщик сам посмотрит машину, поставит пакеты, драйвер NVIDIA (если нужен), службы и
вход. Вам останется войти и ввести свои аккаунты и ключи: при первом входе система сама
откроет Настройки → Аккаунты. Повторный запуск той же команды обновляет систему.

Без интернета: [архив](https://github.com/snemesh/navision/releases/download/latest-main/novaos-x86_64.tar.gz)
и [install.sh](https://github.com/snemesh/navision/releases/download/latest-main/install.sh), затем
`sh install.sh --file novaos-x86_64.tar.gz`. Подробно и как удалить — [docs/INSTALL.md](docs/INSTALL.md).

### Remote Navision для Mac

**[Скачать RemoteNavision.dmg](https://github.com/snemesh/navision/releases/download/remote-navision-latest/RemoteNavision.dmg)**
(macOS, Apple Silicon, предварительная сборка).

Откройте dmg и перетащите Remote Navision в «Программы». Сборка подписана без
нотаризации, поэтому в первый раз macOS его не откроет: «Всё равно открыть» в Системных
настройках → «Конфиденциальность и безопасность» (или
`xattr -dr com.apple.quarantine "/Applications/Remote Navision.app"`). На сервере нужна
Navision с `nova-remote`, вход по ключу SSH без пароля и открытые порты UDP 60100–60199
([docs/REMOTE.md](docs/REMOTE.md)).

## Помощник

<img src="site/shots/brain-light.webp" alt="Окно «Помощник»: проекты слева, ответ со ссылками на запись экрана">

Claude Code в окне, а не в терминале: чат с проектами и историей. Работу делает
официальный CLI вашего агента, поэтому подписка работает как есть, а Navision показывает,
что происходит ([docs/SYSTEM-BRAIN.md](docs/SYSTEM-BRAIN.md)).

- **Любой агент.** Claude Code, Codex и агенты ACP: OpenCode, Gemini CLI, Qwen Code.
  Несколько подписок сразу.
- **Управляет Ubuntu.** Чат и есть интерфейс к Docker, Kubernetes и всему остальному.
  Ссылки на файлы в ответах открывают Файлы.
- **Диспетчер.** Раздаёт задачи агентам, сам возвращается к ним и повторяет дела по расписанию.
- **Работа переживает окно.** Агенты живут в фоновой службе `nova-agentd`: закрыли окно,
  они продолжают.

## Агенту можно доверить систему

<img src="site/shots/agents-dark.webp" alt="Помощник, раздел «Агенты и дела»: свой сервер Local agent и дело «Искать баги»">

- **root по паролю.** Каждая команда агента от root проходит через окно пароля Navision, где
  она видна целиком. Пароль проверяет polkit, его не получает ни один процесс
  пользователя ([docs/ROOT.md](docs/ROOT.md)).
- **Свой сервер моделей.** Локальная LLM по адресу и ключу, через совместимый API
  Anthropic или OpenAI.
- **Дела по расписанию.** Агент сам ищет баги, а подписка Claude разбирает находки.
- **Песочница.** Агент работает в своей папке, двери наружу открываются явно.

## Возможности

- **Голос.** Диктовка в любое поле (Soniox или OpenAI), чтение ответов вслух и «Разговор»
  с помощником с подавлением эха ([docs/VOICE.md](docs/VOICE.md)).
- **Мониторинг.** Процессор, память, диски, сеть, температуры и самые занятые процессы на
  одной странице, виджеты прямо на столе ([docs/MONITOR.md](docs/MONITOR.md)).
- **Терминал.** Вкладки по ⌘T, которые перетаскиваются между окнами, кликабельные ссылки
  и пути, печать по буквам со звуком.
- **Свои приложения.** Файлы, Редактор, Диски, Снимки и запись экрана, Просмотр,
  Программы и Настройки в духе macOS.
- **Плавно и экономно.** Кадр рисуется только при изменениях и по vblank, простой стол
  спит. Окна выводятся на аппаратные слои монитора, когда это возможно.
- **Падение не теряет работу.** Если компоновщик упадёт, он поднимется сам, а программы и
  терминалы останутся на месте.
- **Звуки и музыка.** Темы звуков интерфейса со своей библиотекой и управление музыкой из
  верхней панели.
- **Программы и игры.** Стандартные протоколы Wayland и Xwayland: Chrome, Claude Desktop,
  Steam с игровым режимом, Wine.
- **Каждая кнопка — команда.** Всё, что делает мышь, агент делает через сокет управления и
  MCP с тем же результатом. Дерево доступности для Orca.

<img src="site/shots/monitor.webp" alt="Мониторинг Navision: процессор, память, сеть, диски, самые занятые процессы и журнал">

## Remote Navision

Navision на сервере без видеокарты, а интерфейс рисует Mac. Подключитесь к любому серверу
Ubuntu и работайте в нём как за своим столом. Док, окна, меню и анимации клиент рисует
сам на Metal, поэтому отклик мгновенный даже через сеть. С сервера приходит только то,
что изменилось. Программы, агенты и службы работают на сервере, вход — по вашему ключу
SSH. Как устроено — [docs/REMOTE.md](docs/REMOTE.md), скачать — [выше](#remote-navision-для-mac).

## Как устроено

| Документ | О чём |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | процессы, крейты и принципы системы |
| [docs/SHELL.md](docs/SHELL.md) | код оболочки: компоновщик, хром, ввод |
| [docs/SYSTEM-BRAIN.md](docs/SYSTEM-BRAIN.md) | помощник, Диспетчер, агенты |
| [docs/REMOTE.md](docs/REMOTE.md) | Remote Navision: сервер, клиент, протокол |
| [docs/INSTALL.md](docs/INSTALL.md) | установка на другую машину |
| [CLAUDE.md](CLAUDE.md) | правила для всех, кто пишет код, и как проверять изменения |

Navision пишется вместе с агентами Claude Code: каждое изменение — PR с тестами, CI
собирает workspace, гоняет clippy, тесты и headless-сценарии
([docs/SANDBOX.md](docs/SANDBOX.md)).

## In English

Navision (repository: NovaOS) is an AI-first desktop shell for Ubuntu 26.04 with its own Wayland compositor in
Rust. Its assistant runs on your own Claude Code or Codex subscription and handles both
code and the system; every action in the UI is also a command an agent can call. Remote
Navision runs it on a GPU-less Ubuntu server while a macOS client draws the whole
interface locally. Install on Ubuntu with
`curl -fsSL https://github.com/snemesh/navision/releases/download/latest-main/install.sh | sh`,
or [download the Mac client](https://github.com/snemesh/navision/releases/download/remote-navision-latest/RemoteNavision.dmg).
The docs are in Russian.

## Лицензия

[Functional Source License 1.1, Apache 2.0 future license](LICENSE) — SPDX
`FSL-1.1-ALv2` (её же называют «FSL-1.1-Apache-2.0»). Пользоваться, менять и
распространять код и сборки можно для любой цели, кроме конкурирующей: нельзя давать
NovaOS другим в коммерческом продукте или услуге, которые её заменяют или делают то же
самое. Каждая версия через два года после выпуска становится доступна и под Apache-2.0,
уже без этого ограничения. Подробно, с тем, как считается срок, — [docs/LICENSING.md](docs/LICENSING.md).

Лицензии того, из чего
собраны программы, едут в каждой сборке (`licenses/`, `scripts/third-party-licenses`).
