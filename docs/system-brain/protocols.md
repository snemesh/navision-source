# Протоколы и провайдеры

Часть `docs/SYSTEM-BRAIN.md`.

## Протоколы под капотом (проверено 2026-10-24: Claude Code 2.1.310, Codex 0.164)

### Claude Code
```
claude -p --input-format stream-json --output-format stream-json --verbose
       --include-partial-messages --permission-prompt-tool stdio
       --permission-mode <mode> [--model M] [--resume <session>]
```
- Ввод — строки JSON: `{"type":"user","message":{"role":"user","content":"…"}}`.
- Вывод: `system/init` (id сессии, модель, папка), `stream_event` (текст по кусочкам),
  `assistant` (готовые блоки, в том числе вызовы инструментов), `user` (результаты
  инструментов), `rate_limit_event` (остаток лимитов подписки), `result` (конец хода).
- Разрешения: CLI присылает `control_request` с `subtype: "can_use_tool"`, мы отвечаем
  `control_response` с `behavior: "allow" | "deny"`. **Без `--permission-prompt-tool stdio`
  запрос к нам не приходит: CLI сам отказывает.**
- «Для этой команды» (`AllowSession`) возвращает CLI его же `permission_suggestions`. У инструмента
  под правилом `permissions.ask` настроек пользователя их нет, и своё правило сессии CLI не
  ставит выше `ask`: спрашивает на каждый вызов в любом режиме (2.1.319, 24 карточки на 24
  записи в личную базу знаний, 2026-11-14). Такой ответ держит сам адаптер
  (`providers/claude/grants.rs`), только когда CLI спросил по правилу (`decision_reason_type: "rule"`): один инструмент одного MCP-сервера по полному имени
  (`mcp__<сервер>__<инструмент>`), пока жив процесс CLI или пока пользователь не выберет режим
  «Спрашивать». Другой инструмент того же сервера (удаление, правка), тот же инструмент
  другого сервера и собственные инструменты Claude (Bash, Edit) спрашиваются как раньше.
  Живая проверка — `claude_asks_once_for_a_tool_allowed_for_the_session_under_an_ask_rule`
  в `nova-agent/tests/live_work.rs`.
- Вопрос MCP-сервера пользователю (MCP elicitation) — `control_request` с `subtype:
  "elicitation"` (`mcp_server_name`, `message`, `mode`, `requested_schema`; 2.1.319), ответ
  `{action: "accept" | "decline" | "cancel", content}`. Вопрос «да или нет» (форма без полей
  или с одним полем boolean, так спрашивает `tg` перед отправкой от имени пользователя)
  становится карточкой «Спрашивает <сервер>» с «Разрешить» / «Отклонить» и полным текстом;
  отвечает только щелчок пользователя (не ⏎, не «на сессию», не задача-родитель). Остальные
  формы и ссылки отклоняются сразу (`nova-agent/src/elicit.rs`).
- Прервать ход — `control_request` с `subtype: "interrupt"`.
- Поправка посреди хода — то же сообщение `user` с `"priority": "next"`: CLI берёт его
  после текущего инструмента, и ход кончается одним `result` (проверено 2026-11-06,
  2.1.318). `"now"` обрывает ход (`terminal_reason: aborted_tools`) и начинает новый;
  без `priority` сейчас ведёт себя как `"next"`, но это решает флаг CLI. Сообщение в фазе
  финального текста уходит новым ходом сразу после `result`.

### Codex
```
codex app-server        # JSON-RPC 2.0 построчно через stdin/stdout
```
- Рукопожатие: `initialize` → уведомление `initialized` → `thread/start` (или
  `thread/resume`) → `turn/start` на каждое сообщение.
- Инструкции (`developerInstructions`) Codex 0.164 берёт только на `thread/start`. На
  `thread/resume` он оставляет треду прежние и новых не записывает даже в rollout
  (проверено 16.11: тред, начатый с кодовым словом A, после resume с B отвечает A). Поэтому
  `renews_instructions()` у Codex — `false`. Что изменилось с тех пор, адаптер кладёт в
  продолженный тред один раз, сообщением роли `developer` через `thread/inject_items`
  (`protocol/renew.rs`), до первого хода этого запуска: правила остаются правилами
  разработчика, а не словами пользователя, и это сообщение лежит в rollout при следующих
  resume. Подробности — «Инструкции продолженного треда» ниже.
- Вывод: `turn/started`, `item/started` / `item/completed` (сообщения, команды, правки
  файлов, MCP, веб-поиск), `item/agentMessage/delta` (текст по кусочкам),
  `item/commandExecution/outputDelta`, `account/rateLimits/updated`, `turn/completed`.
- Разрешения — запросы сервера `item/commandExecution/requestApproval` и
  `item/fileChange/requestApproval`, ответ `{"decision": "accept" | "acceptForSession" |
  "decline"}`. `mcpServer/elicitation/request` — либо вопрос Codex перед вызовом
  MCP-инструмента (`_meta.codex_approval_kind = "mcp_tool_call"`), либо вопрос самого
  MCP-сервера (`requestedSchema`): «да или нет» — та же карточка, что у Claude Code, прочие
  формы отклоняются.
- Прервать ход — `turn/interrupt`.
- Поправка посреди хода — `turn/steer { threadId, expectedTurnId, input }`; если ход
  уже другой или кончился, сервер отказывает, и адаптер отправляет сообщение новым
  `turn/start` после хода (`providers/codex/steer.rs`). Принятый steer обрывает ответ,
  который модель генерирует в этот момент: Codex 0.164 начинает его заново с новым
  сообщением, а начатое `agentMessage` так и не получает `item/completed`, в его истории
  этого сообщения нет, и никакого сигнала Codex не шлёт. Адаптер замечает это по следующему
  `item/started` той же нити (или по завершённому ходу) и шлёт `Event::Dropped { id }`:
  служба и окно забирают текст назад, и он не показывается и не дочитывается вслух
  (`protocol/streams.rs`, `nova_agent::dropped`, `talk/dropped.rs`, #1684,
  `scripts/check-codex-dropped`). Ход, остановленный человеком, свой обрыв сохраняет.
- Полная схема: `codex app-server generate-json-schema --out DIR`.

### Автономность
Пять режимов (`nova_agent::Autonomy`, порядок меню — `Autonomy::ALL`); каждый адаптер
переводит их в режим своего CLI (`CliAdapter::modes`). Старое окно или служба знает
только первые два; незнакомый режим читается как `Ask`.

| NovaOS | Claude Code (`--permission-mode` / `PermissionMode`) | Codex (`approvalPolicy`, `sandbox`, рецензент) |
|---|---|---|
| Спрашивать (`Ask`) | `manual` / `default` | `untrusted`, `workspace-write` |
| Принимать правки (`AcceptEdits`) | `acceptEdits` | `on-request`, `workspace-write` |
| План (`Plan`) | `plan` | `on-request`, `read-only` |
| Авто (`Reviewed`) | `auto` (классификатор) | `on-request`, `workspace-write`, `auto_review` |
| Автономно (`Auto`) | `bypassPermissions` | `never`, `danger-full-access` |

Код: `providers/claude/control.rs` (`arg_name`, `live_name`), `providers/codex/modes.rs`
(`policy`; в клетке Codex идёт с `danger-full-access`, а спрашивает `untrusted`).
ACP-агенты берут режим из `modes` своей записи `agents.json` (раздел ниже).

«Автономно» ничего не спрашивает: границы агенту ставит клетка (`docs/ROOT.md`,
этап 2), а root — окно брокера. Поэтому «Автономно» — не `auto` Claude Code: тот
отправляет каждую команду на классификатор на сервере и отказывает в ней, если тот не
ответил; это отдельный режим «Авто» для тех, кто хочет проверку моделью.

## Провайдеры: CLI агентов как адаптеры (решено 2026-10-26)
Какой CLI работает под чатом — заменяемая часть, как бэкенд вывода или движок голоса
(`CLAUDE.md`, правило 3). Провайдер — это **адаптер** `CliAdapter`
(`crates/nova-agent/src/providers/`) и открытый идентификатор `Provider`. Остальной код
спрашивает адаптер и ни один CLI не называет: ни службы, ни Настройки, ни окно.

### Что у провайдеров разное, а что общее
| Что | Claude Code | Codex | Где в адаптере |
|---|---|---|---|
| Программа | `claude` | `codex` | `program` (ищется в `PATH` и `~/.local/bin`, `detect::find`) |
| Аргументы и протокол | `-p` + stream-json, разрешения по `control_request` | `app-server`, JSON-RPC 2.0 | `launch` → `Launch { protocol, args, env }` |
| Окружение | `CLAUDE_CODE_ENABLE_TODO_TOOLS`, пределы Bash | — | `launch` (`env`) |
| Вход и его статус | `claude auth status` (JSON) | `codex login status` (stderr) | `sign_in`, `login_hint` |
| Модели | `models` ответа на `initialize` (с уровнями), иначе `opus/sonnet/haiku` | `model/list` (с уровнями) | `models`, `catalog` |
| Effort | `--effort`, один список | `effort` в `turn/start`, свой у модели | `efforts` (+ `Model::efforts`) |
| Быстрая модель (голос, имена) | `haiku` | `gpt-6-luna` | `fast_model` |
| Свой сервер моделей (профили) | Anthropic API через окружение | OpenAI Responses как свой `model_provider` | `api` + `providers/<id>/server.rs` |
| Папка настроек в клетке | `CLAUDE_CONFIG_DIR` | `CODEX_HOME` | `home` → `CliHome`; ссылки делает `nova-agentd/src/cli_dir.rs` |
| Вопрос без инструментов (имя чата) | `claude -p --model haiku --tools ""` | нет | `ask_once` |
| Сессия в другой папке чата (#1010) | копия `projects/<папка>/<id>.jsonl` под новую папку | тред не привязан к папке | `carry` |
| MCP, возобновление, картинки, прерывание, разрешения | флаги и строки протокола | `-c mcp_servers.*`, `thread/resume`, `localImage`, `turn/interrupt` | внутри `Protocol` |

Общее — и потому не в адаптере: модель событий (`Event`), `Config` (папка, модель,
effort, автономность, MCP, инструкции, обёртка клетки, профиль), процесс и его потоки
(`Session`), журнал и сон агентов (`nova-agentd`), клетка (`nova-cage`), окно.

### Контракт
```rust
pub trait CliAdapter: Send + Sync {
    fn id(&self) -> Provider;            // "claude", "codex", …: то, что лежит в настройках и журналах
    fn label(&self) -> &'static str;     // «Claude»
    fn program(&self) -> &'static str;
    fn launch(&self, config: &Config) -> Launch;           // Protocol + аргументы + окружение
    fn sign_in(&self, program: &Path) -> SignIn { готов }  // кто вошёл
    fn login_hint(&self) -> Option<&'static str> { None }
    fn models(&self) -> Vec<Model> { [] }
    fn efforts(&self) -> &'static [&'static str] { [] }
    fn fast_model(&self) -> Option<&'static str> { None }
    fn api(&self) -> Option<ApiKind> { None }               // какие профили он запускает
    fn home(&self) -> Option<CliHome> { None }              // своя папка настроек в клетке
    fn carry(&self, session: &str, to: &Path, home: &Path) -> bool { false } // сессия в новой папке чата
    fn ask_once(&self, program: &Path, prompt: &str) -> Option<Command> { None }
}
```
Всё, кроме первых четырёх, — с умолчанием «этого у CLI нет», так что простой агент —
это `id`, `label`, `program` и `launch` со своим `Protocol`. `Protocol` остаётся прежним:
чистый автомат «строка CLI → события и ответы», проверяемый на записанных потоках.

**`Provider`** — новый тип над `&'static str`: копируется, сравнивается, в JSON — строка.
Старые `"claude"` и `"codex"` в журналах, `SessionInfo`, сокете и `settings.json`
читаются как прежде. Идентификатор, которого нет в реестре (журнал удалённого CLI),
сохраняется как есть (`Provider::named`, не больше 64 разных) и ничего не запускает:
сессия говорит «нет такого CLI». `Provider::CLAUDE` и `Provider::CODEX` — имена
встроенных адаптеров для умолчаний и тестов; в рабочем коде вне адаптеров их нет.

**Реестр** (`providers::all`, `get`, `find`, `index`, `for_api`, `register`): встроенные
адаптеры в `BUILT_IN` по порядку Настроек (0 Claude, 1 Codex, новые — в конец: Настройки
хранят выбор номером `assistant`), плюс сделанные во время работы через `register`
(тесты; агенты ACP из `agents.json` — `acp::registered`). Новый встроенный провайдер = модуль
`providers/<id>/` + одна строка `BUILT_IN`.

Что берут из реестра: Настройки → Помощник (плитки и подсказка входа, модели, effort —
`nova-comp/src/agent/assistant.rs`), окно «Помощник» (меню моделей, подпись провайдера в списке
чатов, цвет точки по месту в реестре), служба (статус входа и лимиты по аккаунтам, папка
настроек в клетке, имена чатов — тому CLI, у которого есть `ask_once`, быстрая модель
голоса, проверка профиля), `nova-mcp` (`start_task` принимает любой `provider` реестра),
`nova-ctl agent --cli ID` (и `--<id>` коротко).

**Модели чатов** теперь хранятся вместе с остальными ролями: `role_models.chats.<id>`;
`PerCli` — словарь по идентификатору (JSON прежний: `{"claude": "opus"}`). Старые
`claude_model`/`codex_model` и вообще `<id>_model` читаются (`RoleModels::adopt_older`,
`roles::Choice::parse`), новый выбор пишется в `role_models.chats`.

Расширяемость доказывает тест `nova-agentd/src/hub/third.rs`: адаптер «Эхо» (агент на
`sh`), объявленный только в тесте и добавленный `register`, проходит весь путь сессии
через настоящий `Session` — запуск, сообщение, ответ, прерывание, закрытие — и виден в
списках (`detect::all`, плитка Настроек — тест в `nova-comp/src/agent/assistant.rs`).

### Контракт открытия сессии (#1101, #1130, #1131)
Как кончается сессия, которая не открылась, — одно правило для всех адаптеров
(`providers/opening.rs`), иначе чат висит «в работе» навсегда:

| Что случилось | Что даёт адаптер | Что делает служба |
|---|---|---|
| CLI больше не знает сессию, которую просят продолжить (Claude: «No conversation found with session ID»; Codex: `thread/resume` → «no rollout found…», «… is archived»; ACP: отказ `session/load`/`session/resume` с -32002 или «not found» — у OpenCode -32602) | `Event::Lost { session }` вместо проваленного хода | останавливает агента и продолжает в новой сессии того же CLI с журналом (`hub/lost.rs`) |
| Отказ рукопожатия (`initialize`) или сессии (`thread/start`, `session/new`, просьба войти, сбой `thread/resume` или `session/load` не из-за пропажи) | каждое ждущее сообщение — `TurnStarted` + `TurnFinished { ok: false, error }` с причиной (ни одного — `Event::Error`); адаптер помнит, где отказали (`Again`) | ход закрыт, очередь не висит |
| Следующее сообщение после отказа | снова `initialize` или снова запрос сессии | — (после `codex login` в терминале чат работает без перезапуска) |
| «Стоп», пока сессия открывается | `Protocol::interrupt` возвращает `Step`: ждущие сообщения кончаются как остановленные (`is_stop`) и потом не отправляются; у Codex «Стоп» до `turn/started` прерывает ход, как только Codex его назовёт | ход закрыт как остановленный |

`interrupt` возвращает `Step` (строки и события): `Session::interrupt` шлёт строки сразу, а
события отдаёт из потока сообщений ввода, чтобы поток хаба не ждал очередь событий, которую
опустошает только он сам. Claude Code открывает сессию первым сообщением сам, поэтому у него
«Стоп» до первого вывода CLI — тоже стоп, а не ошибка (`said`).

Проверка — тест-контракт `providers/contract/`: каждый адаптер из `BUILT_IN` и адаптер ACP
идут через свой настоящий `launch` против поддельного CLI своего протокола (`FakeCli`,
настроения `Gone`, `RefuseHandshake`, `RefuseOpen`, `Silent`) по одним и тем же сценариям.
Встроенный адаптер без поддельного CLI не проходит `every_built_in_adapter_has_a_fake_cli`.

Как у других (проверено по исходникам 2026-11-11): Zed на отказ `session/load` показывает
карточку с «Retry» и экран входа на -32000, сам новую сессию не открывает
([conversation_view.rs](https://github.com/zed-industries/zed/blob/82f2558e17f6459f2cc8cb4a9fbe05e36520cdd9/crates/agent_ui/src/conversation_view.rs));
спецификация ACP велит -32002 для неизвестной сессии
([error.mdx](https://github.com/agentclientprotocol/agent-client-protocol/blob/main/docs/protocol/v2/error.mdx)),
goose так и отвечает, OpenCode — -32602 «session not found» и удаляет сессии без
сообщений; Codex app-server — -32600 «no rollout found for thread id …», файл треда
пишется лениво, с первым сообщением
([thread_processor.rs](https://github.com/openai/codex/blob/e58bf8f5233b51e7cd1679d947e3028c1ed91b06/codex-rs/app-server/src/request_processors/thread_processor.rs)).
NovaOS, в отличие от них, продолжает сам, но в новой сессии с журналом и с меткой в чате.

### Как это сделано у других
- **Zed, внешние агенты и ACP** (Agent Client Protocol, [обзор протокола](https://agentclientprotocol.com/protocol/overview),
  [внешние агенты Zed](https://zed.dev/docs/ai/external-agents)): редактор — клиент, агент —
  подпроцесс, JSON-RPC 2.0 по stdio: `initialize` (и `authenticate`, если агенту нужен вход)
  → `session/new` (или `session/load`, если агент умеет `loadSession`) → `session/prompt`;
  агент шлёт `session/update` (куски ответа и размышлений, вызовы инструментов, план, смена
  режима) и спрашивает `session/request_permission`, ход кончается ответом с причиной
  остановки; прервать — уведомление `session/cancel`. Агенты в настройках Zed — данные
  (`command`, `args`, `env`). [Список агентов ACP](https://agentclientprotocol.com/overview/agents)
  — несколько десятков: Gemini CLI, OpenCode, Goose, Qwen Code, Kimi CLI, Cline, Copilot и др.;
  Claude и Codex — только через прослойки (`claude-agent-acp`, `codex-acp`).
- **aider, Continue, opencode** ([aider](https://aider.chat/docs/llms.html),
  [Continue](https://docs.continue.dev/customize/model-providers),
  [opencode](https://opencode.ai/docs/providers/)): абстракция на уровне API модели
  (litellm, классы провайдеров, AI SDK) — клиент сам ходит в API. NovaOS так не делает
  (принцип 1: только официальный CLI на подписке пользователя; свой сервер — тоже через
  CLI, «профили»), поэтому граница у нас — CLI, а не API. Взято у Zed: агент как данные
  (команда, аргументы, окружение) и протокол как отдельный слой — у нас это `Launch` и
  `Protocol`.

### Решение
1. Claude Code и Codex — **родные адаптеры**: их протоколы дают то, чего нет в ACP и
   прослойках, — лимиты подписки (`rate_limit_event`, `account/rateLimits`), план задач,
   уровни effort модели, MCP-ожидание в 15 мин, профили своей LLM; прослойка
   `claude-agent-acp` к тому же тянет Node.
2. **ACP — один адаптер на все ACP-агенты** (`providers/acp/`) — **сделано 2026-10-27**,
   см. «ACP: любой агент строкой в `agents.json`» ниже.
3. Открытым осталось: `ApiKind` (вид API профилей: Anthropic, OpenAI) — пока закрытый
   enum; адаптер лишь говорит, какой из них он запускает. Третий вид API — правка этого
   enum и формы профиля.

### ACP: любой агент строкой в `agents.json` (сделано 2026-10-27)

**Статус:** принято и сделано. **Код:** `crates/nova-agent/src/providers/acp/` —
`spec.rs` (файл агентов), `mod.rs` (адаптер `AcpAgent`, регистрация), `protocol/`
(автомат `AcpProtocol`: `mod.rs` — состояние, запросы и очередь, `open.rs` — открытие и
настройка сессии, `updates.rs` — `session/update`, `ask.rs` — запросы разрешений), `tools.rs` (вызовы инструментов), `modes.rs` (режимы и ответы на
разрешения), `probe.rs` (вход и модели), `wire.rs` (куски JSON ACP).

#### Контекст
Мозг — любой агент, на который у человека есть подписка («Замысел»). Родные адаптеры
есть у Claude Code и Codex. Остальные агенты (Gemini CLI, OpenCode, goose, Qwen Code,
Kimi, Mistral Vibe, Copilot CLI, Cursor, Grok Build — несколько десятков в
[реестре ACP](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json))
говорят на одном протоколе — Agent Client Protocol
([обзор](https://agentclientprotocol.com/protocol/overview), схема v1 —
`schema/v1/schema.json` в
[agentclientprotocol/agent-client-protocol](https://github.com/agentclientprotocol/agent-client-protocol)).
Писать адаптер под каждый — лишний код; нужен один адаптер и агенты как данные.

#### Варианты
| | A. Крейт Zed `agent-client-protocol` | B. Свой автомат на `serde_json::Value` | C. Родной адаптер на каждого |
|---|---|---|---|
| Сложность у нас | средняя: async-соединение не ложится на `Protocol` | средняя: ~1100 строк с тестами | высокая и растёт с каждым агентом |
| Зависимости | `agent-client-protocol` 3.5 + `-schema` 1.12 (=), `futures`, `futures-concurrency`, `uuid`, derive-макросы | нет новых | нет |
| Терпимость к агентам | строгие типы: поле не того вида — ошибка разбора всего сообщения (схема сама помечает поля `x-deserialize-default-on-error`) | читаем то, что нужно, остальное пропускаем | — |
| Проверка | через их `Connection` в рантайме | чистая функция «строка → события», записанные потоки | как у Claude/Codex |

**A** — клиент Zed: типы схемы и асинхронное соединение (`ClientSideConnection` поверх
`futures`). Наш контракт другой: `Protocol` — синхронный чистый автомат («строка CLI →
события и ответы», `Session` сам держит процесс и потоки), так устроены Claude и Codex и
так они проверяются на записях. Соединение крейта пришлось бы гнать в своём рантайме
рядом с потоками `Session`, а одни типы (`-schema`) тянут derive-макросы и меняют major
раз в несколько месяцев (3.x за год, схема прибита `=1.12.0`). Строгий serde на чужих
агентах ломается от одного лишнего поля не того типа — схема ACP сама просит читать
мягко. **C** противоречит цели «без кода». **Выбран B**: тот же вид, что у Codex
(JSON-RPC по строкам на `Value`), протокол берём из схемы v1 и проверяем на записях
настоящих агентов. Цена: схему сверяем руками, когда ACP вырастет (v2 уже лежит в
репозитории протокола); новые поля и методы читаются мягко и не ломают старое.

#### Решение
**Агенты — данные.** Список `agents` в `~/.config/nova/agents.json` (тот же файл, где
выбор GitHub; чужие ключи и поля сохраняются при записи — `spec::save`):

```json
{ "github": "own",
  "agents": [
    { "id": "opencode", "label": "OpenCode", "command": "opencode", "args": ["acp"],
      "env": { "OPENCODE_PERMISSION": "{\"bash\":\"ask\",\"edit\":\"ask\"}" },
      "login": "opencode auth login" },
    { "id": "goose", "label": "goose", "command": "goose", "args": ["acp"],
      "env": { "GOOSE_PROVIDER": "claude-code", "GOOSE_MODEL": "sonnet" },
      "login": "goose configure" } ] }
```
Поля: `id` (слово `a-z0-9-_`, не id встроенного CLI), `label`, `command` (имя в `PATH`
и `~/.local/bin` или путь, `~/` — домашняя папка), `args`, `env`, `login` (что сказать
человеку, пока не вошёл), `install` (что сказать, пока агент не установлен — в
«Кто делает» окна Помощника; без него — имя программы), `auth` (метод `authenticate` до сессии — для агентов, которым
он нужен всегда, как Gemini CLI `oauth-personal`), `modes` (режимы NovaOS `ask`,
`accept_edits`, `plan`, `auto` → id режима агента, где догадка не та). Неверная запись
пропускается со строкой в журнале, остальные работают.

**Регистрация** — `acp::registered()`: файл читается один раз за процесс, при первом
обращении к реестру (`providers::all`), и агенты встают после встроенных. Так их видят
все процессы одинаково — служба (`nova-agentd` вызывает это первым делом при старте, до
актора), окно, Настройки, `nova-ctl`, `nova-mcp`. Новый агент в файле появляется со
следующего старта программы. Настройки хранят выбранный CLI номером в реестре: если
переставить агентов в файле, выбор «Чаты» в Настройках сдвинется (роли проектов хранят id).

**Протокол** (`AcpProtocol`, JSON-RPC 2.0 построчно):

| ACP | NovaOS |
|---|---|
| `initialize` (`fs`, `terminal` — нет: агент читает, пишет и запускает сам) | `hello` |
| `authenticate` — по `auth` записи; на `-32000` от сессии — один раз методом агента | ошибка «Агент просит войти: …» |
| `session/resume` (без повтора истории), иначе `session/load` (история пропускается: она в журнале), иначе `session/new` | `Event::Started`; не вышло продолжить — `Event::Lost` (служба продолжает с журналом); `session/new` или `initialize` отказаны — ждущие ходы кончаются ошибкой, следующее сообщение пробует снова |
| `session/set_config_option` категорий `model`, `thought_level`, `mode`; старые `session/set_model`, `session/set_mode` | модель, усилие и режим — **до** первого сообщения |
| `session/prompt` (по одному; следующие ждут ответа) | `TurnStarted` с первым событием хода, `TurnFinished` по `stopReason` (`cancelled` → `interrupted`) |
| `agent_message_chunk` / `agent_thought_chunk` (по `messageId`, иначе свой id) | `Text` / `Thinking` |
| `tool_call` + `tool_call_update` (по частям) | `ToolStarted` при выходе из `pending`, `ToolOutput` по мере роста текста, `ToolFinished`; `kind` → `Command`/`Edit` (диффы `diff`)/`Read`/`Search`/`Web`/`Other` |
| `plan`; to-do инструмент (`rawInput.todos`, OpenCode) | `Event::Plan` (to-do — без карточки) |
| `switch_mode` в запросе разрешения | карточка «Принять план» (`PLAN_TOOL`) |
| `current_mode_update`, `config_option_update` | `Event::Mode`, если агент сменил режим сам |
| `session/request_permission` | ответ сразу, где режим знает ответ; иначе `Event::Approval` → `allow_once` / `allow_always` / `reject_once`; вызов через `call_tool` каталога `nova` — как инструмент внутри, только `allow_once`/`reject_once`, «для этой команды» хранит NovaOS (`acp/protocol/grant.rs`, #1715) |
| `session/cancel` | `interrupt`: ещё и все ждущие запросы — `cancelled`, как требует ACP |
| `mcpServers` (stdio) | MCP NovaOS (`nova`, `dispatch`) с окружением сессии; разрешённые инструменты (`allowed`) идут без вопроса под любым именем агента (`nova__x`, `nova_x`, `mcp__nova__x`, заголовок goose `nova: x · …` и его `_meta.goose.toolCall.toolName`) |

Своего системного промпта в ACP нет: инструкции NovaOS (Диспетчер, проект) открывают
первое сообщение новой сессии блоком `<instructions>`. Продолженная сессия
(`session/resume`, `session/load`) получает тем же блоком в первом сообщении только то, что
изменилось («Инструкции продолженного треда»). Точек отката агент не держит —
сессия берёт их в git, как у Codex.

**Режимы** (`modes.rs`) — двумя путями сразу: режим самого агента (по `modes` записи,
иначе по известным именам: Gemini `default/autoEdit/yolo/plan`, Qwen `auto-edit`, goose
`approve/smart_approve/auto/chat`, OpenCode `build/plan`, Claude `acceptEdits/
bypassPermissions`) и ответы на его запросы разрешений: «Без вопросов» разрешает всё,
«Правки без вопросов» — правки и чтение, «План» и `read_only` — только чтение. Агент,
который не меняет режим (goose на Claude Code), не мешает: отказ пишется в журнал, а режим
держат ответы. Режима `Reviewed` (модель-рецензент) у ACP нет.

**Вход и модели** (`probe.rs`). В ACP нет вопроса «кто вошёл»: агент говорит о входе,
только когда открывают сессию. Поэтому агента запускают на миг и одной пачкой шлют
`initialize`, (`authenticate`), `session/new` в папке `$XDG_CACHE_HOME/nova/acp-probe`;
ответ сессии — «вошёл» (имя агента и модель — строка аккаунта), её `configOptions` —
модели и усилия; ошибка — «не вошёл» (Настройки показывают `login`). Предел —
`STATUS_WAIT` (тот же вопрос, что `claude auth status`; замер: OpenCode 0,5 с, goose
0,2 с). Агент хранит открытую сессию, поэтому успешный ответ запоминается на процесс:
одна лишняя сессия на запуск NovaOS, а не на каждое открытие Настроек.

**Чего у ACP нет по сравнению с родными адаптерами:** лимитов подписки (`usage_update` —
это окно контекста, а не подписка; не показываем), подагентов в протоколе, своих точек
отката, модели подагентов, профилей своей LLM (`api` — нет). Claude и Codex остаются
родными.

#### Как подключить агентов (строки из реестра ACP)
| Агент | `command` / `args` | Вход |
|---|---|---|
| OpenCode | `opencode` / `acp` (бинарь) | `opencode auth login`; бесплатные модели `opencode/*-free` без входа |
| goose | `goose` / `acp` (бинарь) | провайдер в `env`: `GOOSE_PROVIDER` (`claude-code`, `codex`, `xai_oauth`, `anthropic`, …) и `GOOSE_MODEL`, или `goose configure` |
| Gemini CLI | `npx` / `@google/gemini-cli@VER --acp` (Node) | `gemini` один раз в терминале; `"auth": "oauth-personal"` |
| Qwen Code | `npx` / `@qwen-code/qwen-code@VER --acp` | `qwen` в терминале |
| Kimi CLI | `kimi` / `acp` (бинарь) | `kimi login` |
| Mistral Vibe | `vibe-acp` (бинарь) | ключ в `env` |
| GitHub Copilot | `npx` / `@github/copilot@VER --acp` | `copilot` в терминале |
| **Grok Build** (xAI) | `npx` / `@xai-official/grok@VER agent stdio` (или `grok agent stdio` после установки) | подписка SuperGrok / X Premium+: вход `grok` в терминале, иначе `XAI_API_KEY` в `env` |

**Grok.** У xAI есть свой CLI с ACP — Grok Build (`grok agent stdio`, в реестре ACP как
`grok-build`). На этой машине нет ни подписки xAI, ни Node, поэтому вживую не проверен;
подключается одной строкой из таблицы. Второй путь без Node — goose с провайдером
`xai_oauth` (вход по подписке xAI) или `xai` (ключ).

#### Проверено
- Записи настоящих агентов (`crates/nova-agent/tests/acp.rs`, `fixtures/acp-*.jsonl`):
  OpenCode 1.19.4 — план, правка, команда, разрешение, прерывание, `session/load`; goose
  1.56.0 — режимы, config options, текст по `messageId`. Синтетика: вход по `-32000`,
  `resume` и откат на новую сессию, настройки до первого сообщения, очередь сообщений,
  разрешённые MCP-инструменты, прерывание с ждущим запросом, смена режима и отказ в ней.
- Весь путь через настоящий `Session` и процесс (`tests/acp_session.rs`,
  `scripts/fake-acp-agent`).
- Служба headless: `scripts/check-brain-acp` (TEST-PLAN § 24.13).
- Вживую 2026-10-27 на своей копии `nova-agentd`: чат на OpenCode и на goose (Claude Code,
  haiku), разрешение команды в OpenCode, прерывание `sleep 300` (команда убита, ход
  «interrupted»), продолжение уснувшей сессии OpenCode через `session/resume`, проект с
  Диспетчером на OpenCode и задачами на goose — Диспетчер вызвал `start_task`, задача
  на goose создала файл в своём worktree.

## Инструкции продолженного треда (#1800)

Claude получает `--append-system-prompt` на каждом запуске, `--resume` тоже
(`renews_instructions()` = `true`). Codex и ACP держат инструкции, с которыми тред начался.
Без поправки продолженный тред не узнаёт ни правил и «Дополнений» из Настроек, ни нового
встроенного текста после установки, ни души, ни смены автопилота, пока NovaOS не начнёт
новый тред (сжатие).

- **Запись.** Служба хранит, что тред слышал последним: `Held { thread, text }` в
  `<state>/agents/<id>/renewed.json` (`hub/renew.rs`; удаляется вместе с сессией). Пишет
  её писатель журнала, когда адаптер говорит `Event::Instructed(Held)`: новый тред начался
  с этими инструкциями, или продолженный принял изменения. Событие только для службы,
  в журнал не попадает.
- **Сравнение.** Исполнитель подготовки кладёт запись в `Config::held` (только для CLI с
  `renews_instructions() == false` и только при `resume`). Адаптер, у которого инструкции уже
  окончательные (встроенный текст Диспетчера, полный доступ и тетрадь вкуса добавляет
  `main.rs` после подготовки), считает `nova_agent::renew::of(config)`:
  - ничего не изменилось (или только порядок абзацев) — ничего не говорит, контекст не растёт;
  - изменилось немного — абзацы «No longer in force» (что они разрешали, больше не разрешено)
    и «Now in force»;
  - изменилось больше половины, записи нет (тред начат до этой сборки) или запись другого
    треда — весь текст с пометкой, что он целиком заменяет прежний.
- **Доставка.** Codex — `thread/inject_items` с ролью `developer`. Сообщения, сказанные до
  ответа, ждут его. Отказ: `Event::Error` с причиной (`words::agents::not_renewed`), без
  `Instructed`. Запись не меняется, и следующий запуск скажет снова. ACP — блоком
  `<instructions>` первого сообщения, `Instructed` — когда агент ответил на него.
- **Сжатие CLI.** `Event::Compacted` стирает запись: Codex 0.164 сохраняет сообщения
  developer от клиента через своё сжатие только с `retain_client_developer_messages` (выкл.).
  Следующий запуск скажет инструкции целиком в уже маленький контекст.
- **Примеры души** у таких CLI выбираются по папке, а не по минутам (`apply.rs`, `seed`):
  иначе каждый resume находил бы «изменённый» блок души.

Полномочия от этого не меняются. Автопилот и ответы на карточки служба проверяет сама в
момент запроса (#1783, #1791). Старое «AUTOPILOT IS ON» в истории треда снимается явным
«No longer in force», а не правом.
