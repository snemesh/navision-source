# P0 «Протокол и вложения» Пульта: письменная проработка (2026-11-16)

Часть [`docs/PHONE.md`](../../PHONE.md), к `план разработки` §2, §4, §8. Только чтение и
письменная проработка. Документы прочитаны в ветке PR 1776 (`805ed4ce5`), код — на `origin/main
b7c0e367`.

Обозначения: **[Ф]** — факт, прочитан в коде или документе, рядом ссылка; **[П]** — предложение,
ждёт согласия; **[?]** — не проверено.

---

## 0. Что есть в коде сейчас

| # | Факт | Где |
|---|---|---|
| Ф1 | Протокол службы — строки JSON. У запроса тег `op`, у ответа `kind`, имена в snake_case. Новые поля `#[serde(default)]`, незнакомый ответ читается как `Message::Unknown` | `crates/nova-agent/src/wire.rs:1-37, 629` |
| Ф2 | `Say { id, text, attachments: Vec<String>, follow, aside, reaction }`. `attachments` — абсолютные пути. **Ключа идемпотентности нет** | `wire.rs:141-161` |
| Ф3 | В журнале вложения хранятся путями к копиям: `Item::User.attachments: Vec<String>`. У `Item` и `Event` serde «closed»: запись незнакомого вида клиент пропускает целиком | `wire.rs:821-842`, `event.rs:9` |
| Ф4 | Снимки, которые вернул инструмент (`screenshot`, снимок браузера), попадают в журнал как `Event::Shots { id, shots: [Shot { path, media_type }] }`. Байты в журнал не пишутся, хэша нет | `nova-agent/src/shot.rs:1-29`, `event.rs:130`, `nova-agentd/src/shots.rs` |
| Ф5 | `files.rs` копирует файлы в `<state>/<id>/files/` по принципу «все или ничего» на потоке клиента. Пределы: 50 МБ на файл (`FILE_MAX`), 200 МБ на сообщение (`MESSAGE_MAX`), картинка до 5 МБ (`INLINE_PICTURE_MAX`) идёт внутри сообщения. Тип картинки определяется по первым байтам: PNG, JPEG, WebP, GIF | `nova-agentd/src/files.rs:27-34`, `nova-agent/src/picture.rs` |
| Ф6 | Сообщение с `Follow::Queue` сначала лежит в `SessionInfo::queued`, а не в журнале; переживает перезапуск службы. Значит, у «принято» две формы: запись журнала с `seq` или место в очереди | `nova-agent/src/follow.rs:1-16` |
| Ф7 | `Decisions` — список того, что ждёт человека. `Source` (open, `#[serde(other)] Unknown`) = permission / question / words. В элементе есть `approval`, `since`, `yours`, `deferred`, `unheard` | `nova-agent/src/decisions.rs` |
| Ф8 | `Answer { id, approval, decision }`: в запросе нет ни `seq`, ни хэша, ни подписи | `wire.rs:167` |
| Ф9 | `Subtask { parent, task, … }` (за ним стоит `start_task`) не умеет передавать вложения | `wire.rs:92-109` |
| Ф10 | У `nova-voxd::Transport` есть `microphone`, `sample`, `play_file`, `player`, `canceller`, `on_air`, а также `speakers` и `held_microphone` (они возвращают `Option`). `sample` и `play_file` возвращают `Command` **без** `Option`. Удалённый адаптер в комментарии назван «вторым адаптером» | `nova-voxd/src/transport/mod.rs` |
| Ф11 | `desk_use("user")` спрашивает согласие **окном на мониторе компьютера** (`nova-polkit-agent --ask`). **Таймаута нет** — «the user decides when they are back». Спрашивает, только если за столом сидит человек | `nova-comp/src/agent/ask.rs:1-20` |
| Ф12 | GUI-инструменты `nova-mcp` (в том числе `screenshot`) по умолчанию работают в «Столе агента»; к столу пользователя ведёт только `desk_use` | `nova-mcp/src/tools/routing.rs:1`, описание инструментов nova |
| Ф13 | По плану `nova-phoned` работает в клетке: видит только дверь телефона, дверь экрана входа, свой каталог и реестр (на чтение). Папки сессий ей не видны | `service.md` «Дверь телефона», `transport.md` §9 |

---

## 1. Схема типов `nova-phone` v1 [П]

Общие правила v1:
- ALPN `nova-phone/1`, в `hello` передаются `protocol: 1` и `features: [..]`. Новое в рамках v1 — только поля с `default` и `features`.
- Как в `wire`: у запроса тег `op`, у ответа и события `kind`, snake_case. У каждого открытого перечисления есть `Unknown` через `#[serde(other)]`.
- Время — Unix ms (`i64`). Хэш — SHA-256 строчными hex. Идентификаторы, которые создаёт телефон, — UUID v4 строкой. **Пути компьютера в протокол телефона не попадают никогда.**

### 1.1 Потоки

| Поток | Открывает | Заголовок (одна строка JSON ≤ 4 КиБ, затем сырые байты) |
|---|---|---|
| `control` | телефон | `{"stream":"control"}`, дальше строки JSON |
| `upload` | телефон | `{"stream":"upload","upload":"<id>","offset":N}` → байты до `size` |
| `blob` | компьютер (в ответ на `blob_get`) | `{"stream":"blob","blob":"<sha>","variant":"thumb\|model\|original","size":N,"offset":N,"mime":"image/png"}` → байты |
| `mic` / `voice` | как в transport.md §5 | вне этой проработки (B1, S2) |

### 1.2 Attachment (одна модель для обоих направлений)

```rust
struct Attachment {
    id: String,                 // to_computer: UUID телефона; to_phone: "s<session>.<seq>.<n>"
    kind: Kind,                 // photo | screenshot | video | file | Unknown
    origin: Origin,             // phone_camera | phone_library | phone_screenshot | phone_share
                                // | novaos_window | novaos_desk | novaos_file | agent_output | Unknown
    direction: Direction,       // to_computer | to_phone
    name: String, mime: String, size: u64,
    sha256: String,             // это же ключ blob
    #[serde(default)] taken_at: Option<i64>,
    #[serde(default)] place: Option<Place>,        // только по согласию; по умолчанию None
    #[serde(default)] derived: Vec<Derived>,       // { role: model_copy|frames|transcript|thumb, sha256, mime, size }
    #[serde(default)] refers_to: Option<String>,   // «обсуждение»: ссылка на sha исходника, без повторной загрузки
}
```

`direction` можно вывести из `origin`, но он оставлен явно, как в план разработки §2: его проще читать в Swift и в фильтре прав.

### 1.3 Запросы `control`

Новое — для вложений и доставки, остальное как в transport.md §5:

```
hello      { protocol, features, device, app, resume?: {ticket, events_seq} } → welcome { server, resume: ticket, now, features }
say        { session, client_msg_id, text, attachments: [AttachmentRef], follow? } → accepted { client_msg_id, at: Delivery }
upload_begin { upload: <uuid>, name, size, sha256, kind, origin, meta } → upload { upload, offset }   | error
upload_state { upload }                         → upload { upload, offset, done }
blob_get   { blob: sha256, variant, offset }    → ok (дальше поток blob)                              | error
delivery   { client_msg_id }                    → delivery { … }   // спросить состояние после обрыва
```

`AttachmentRef` — одно из двух:
- `{ upload: <uuid> }` — свежая загрузка;
- `{ blob: <sha256> }` — ссылка на то, что уже есть на компьютере: «обсуждение» снимка без повторной загрузки.

### 1.4 События `control`

У каждого события есть `seq` соединения-сеанса для resume:

```
upload_progress { upload, offset, size }
uploaded        { upload, sha256 }                       // хэш сверен на компьютере
delivery        { client_msg_id, state, session, seq?, queue_n?, error? }
entry           { session, seq, at, item }               // проекция записи журнала, attachments: [Attachment]
gone            { why }
```

### 1.5 Статусы доставки

Машина состояний `Delivery.state`:

```
queued(phone) ──► uploading ──► uploaded ──► accepted{seq | queue_n} ──► read
     │                │             │               │
     └──── failed{code, words, retry, retarget} ◄───┘
```

| Состояние | Кто знает | Где берётся |
|---|---|---|
| `queued` | только телефон | outbox `nova-phone-core` на диске приложения, переживает перезапуск |
| `uploaded` | `nova-phoned` | SHA-256 всего файла совпал |
| `accepted` | `nova-agentd` | `Ok` на `Say` + `Item::User{client_id}` с `seq`. Если сообщение встало в очередь сессии (Ф6), то `queue_n` — подсостояние «ждёт конца хода агента» |
| `read` | `nova-agentd` | первый `Event::TurnStarted` после этого `seq` |

`read` означает «агент начал ход с этим сообщением», а **не** «модель поняла». Так это и называть в UI.

### 1.6 Ошибки

```rust
struct Error {
    code: Code,      // открытое перечисление
    words: String,   // фраза для человека, по-русски
    retry: bool,
    #[serde(default)] until: Option<i64>,
}
```

| `code` | Повтор | Когда |
|---|---|---|
| `no_space` | нет | ответ на `upload_begin`, не обрыв на середине (media.md §5) |
| `too_large` | нет | |
| `hash_mismatch` | да, заново с 0 | |
| `upload_unknown` | нет | истекло или устройство отвязано |
| `target_gone` | **retarget** | сессия закрыта или удалена |
| `not_allowed` | нет | у устройства нет нужного права (`device.rights`) |
| `proof_required` / `proof_invalid` | нет | |
| `no_desktop` | да | нет графического сеанса — снимок невозможен (service.md §4) |
| `desk_locked` | да | |
| `user_desk_needs_consent` | нет | |
| `busy` | да | |
| `version` | нет | |
| `Unknown` | по `retry` | `words` показывать как есть |

Ошибки сети (`offline`) телефон ставит себе сам — с компьютера они не приходят.

### 1.7 Resume

- `welcome.resume` — билет только в памяти `nova-phoned`, новый на каждый `hello` (как в transport.md §5).
- С билетом телефон называет последний принятый `events_seq`, и `nova-phoned` досылает события из кольца в памяти. Кольцо ограничено, правило §2 CLAUDE.md. **[П]** 1000 событий или 4 МБ: этого хватает, чтобы пережить переход Wi-Fi ↔ сотовая; больше — уже не «заминка».
- Билет устарел или кольцо переполнено — полный путь: `overview` и `attach { session, after: last_seq }` по каждой открытой сессии. Журнал службы — источник истины, кольцо — только ускорение.
- Загрузки возобновляются через `upload_state`.
- Сообщения переотправляются тем же `say` с тем же `client_msg_id` (идемпотентно, §1.8).
- Blob возобновляется через `blob_get { offset }`.

### 1.8 Идемпотентность: корень проблемы и защита

**Корень.** Доставка идёт через два перехода «хотя бы один раз»: телефон → `nova-phoned` и `nova-phoned` → `nova-agentd`. Обрыв после того, как служба записала сообщение, но до того, как ответ `Ok` дошёл обратно, неотличим от «не дошло». У `Say` нет ключа (Ф2), поэтому любой повтор продублирует ход агента. С картинкой это ещё и двойная цена токенов.

**Защита.**
1. `client_msg_id` доходит **до самой службы**: в `wire::Request::Say` и `wire::Follow`-очереди добавляется `client_id: Option<String>` (`#[serde(default)]`), и `Item::User` хранит его в журнале.
2. Повторы `nova-agentd` отсекает по журналу и очереди этой сессии. Повтор с известным `client_id` отвечает тем же `accepted { seq | queue_n }` и ничего не делает.
3. Индекс в памяти ограничен. **[П]** Последние 1000 `client_id` на сессию, восстанавливаются из хвоста журнала при загрузке: память на клиента имеет предел, а 1000 сообщений с одного телефона в одну сессию за время обрыва нереальны.
4. Дедупликация **не** в `nova-phoned`: её память теряется при перезапуске, и это та же дыра, только реже.
5. Для `upload` ключ — `upload` UUID плюс `sha256`. Повтор `upload_begin` с тем же UUID отвечает текущим `offset`.

Тест, который без защиты падает (`check-phone-upload`, media.md §9): обрыв `nova-phoned` ↔ `nova-agentd` ровно после записи в журнал → повтор → у `fake-acp-agent` ровно один ход.

---

## 2. Как это ложится на существующий код

| Слой | Что есть | Что меняется [П] | Чего не трогаем |
|---|---|---|---|
| `nova-agent::wire` | `Say`, `Item::User.attachments: Vec<String>`, `Event::Shots` | `Say.client_id`, `Item::User.client_id`. В журнал идёт типовая запись `Attached { name, mime, size, sha256, origin, path }` рядом со старыми путями: старые поля остаются, и старое окно читает их как раньше. В `Shot` добавляются `sha256` и `size` (`default`). Запрос двери `Blob { id, sha256, variant }` → `Message::Blob { size, mime }` | формат строк, старые варианты, окно «Помощник» |
| `nova-agentd/files.rs` | копирование «все или ничего», пределы | хэш считается **во время** копирования (один проход, без второго чтения). Источник — `~/.local/state/nova/phone/inbox/<устройство>/` — обычный абсолютный путь, так что `Say.attachments` подходит как есть | `FILE_MAX` 50 МБ. Для фото и скриншотов MVP этого хватает; предел 2 ГБ для видео — потом, решением двери (media.md §7) |
| `nova-agentd/shots.rs` | пишет байты снимка до записи в журнал | хэш по байтам в памяти (они уже там) | путь, вид журнала |
| Новый `hub/blob.rs` (agentd) | — | `Blob { id, sha256 }`: ищет хэш **только среди вложений и снимков журнала этой сессии** и сверяет права устройства по `origin`. Затем делает жёсткую ссылку (иначе копию) в `~/.local/state/nova/phone/blobs/<sha>`, единственное место, которое клетка `nova-phoned` видит на чтение. Работа с диском — на потоке клиента, как в `files.rs` | — |
| `nova-phoned` | — | проекция `Entry` → `nova-phone::entry`: пути выбрасываются, вместо них `Attachment`. Миниатюры делает `nova-media-prep` (отдельный процесс, работа блокирующая) из `blobs/` в `blobs/<sha>.thumb` | — |
| `Decisions` | Ф7 | ничего для вложений. Для согласия на стол пользователя — §3 | — |
| `Subtask` / `start_task` | Ф9 | `attachments: Vec<String>` — имена файлов из сообщений самого Диспетчера, служба копирует через `files.rs` (media.md §7) | — |
| `nova-voxd::Transport` | Ф10 | **для вложений не меняется ничего**: вложения идут только через дверь службы, voxd несёт лишь звук. Адаптер `transport/phone.rs` — забота B1: мост `nova-phone-bridge`, эхо гасит дальний конец, `on_air` — пустышка. Шероховатость: `sample` и `play_file` не `Option`, так что адаптеру придётся вернуть программу, которая честно выходит с ошибкой, или менять трейт (вопрос В6) | `local.rs`, путь кадра |

Почему отдельная запись `Attached` в `nova-agent`, а не та же `Attachment` из `nova-phone`. В журнале есть путь, в протоколе телефона пути быть не должно. А `nova-phone` уходит в xcframework iOS, и тянуть туда `nova-agent` нельзя. Это два типа с разной ответственностью, а не копия. Сопоставление — одна функция в `nova-phoned`. Проверка `check-hygiene` на общий код для двух крейтов — вопрос В5.

---

## 3. «Покажи окно или экран»: путь через границы и граница приватности

```
Пульт ──say{text:"покажи, что на экране", client_msg_id}──► nova-phoned ──(дверь телефона)──► nova-agentd
                                                                                           │ ход Диспетчера
                                                         nova-mcp screenshot (по умолчанию «Стол агента», Ф12)
                                                                                           │
                                          Event::Shots{shot{path,sha256}} ◄── shots.rs (хэш, запись на диск)
Пульт ◄─ entry{attachments:[{origin:agent_output, sha, derived:[thumb]}]} ◄─ проекция в nova-phoned
Пульт ──blob_get{sha, thumb}──► nova-phoned ──Blob{id, sha}──► agentd (hub/blob: хэш из журнала? право?) ──ссылка──► blobs/
Пульт ◄── поток blob (миниатюра сразу, оригинал по нажатию; offset при обрыве)
```

**Граница приватности держится кодом, а не текстом инструкции.** Корень риска: модель может «решить» снять стол пользователя, а инструкции Диспетчера — не охрана. Поэтому граница стоит в трёх местах:

1. **Куда смотрит инструмент.** `nova-mcp` по умолчанию снимает «Стол агента» (Ф12). Стол пользователя доступен только через `desk_use("user")`, а это согласие на уровне компоновщика (Ф11).
2. **Что отдаётся телефону.** Только хэши, которые названы в журнале этой сессии (`hub/blob.rs`), с проверкой прав устройства по `origin`. Произвольный файл компьютера через `blob_get` не достать. Отвязка устройства → `blobs/` этого устройства удаляется, а запрос с отозванным ключом не проходит дверь.
3. **Запертый монитор и стол без графического сеанса.** `no_desktop` / `desk_locked` словами (service.md §4). Снимок стола пользователя под занавесом — только этап 3.

**Найденная дыра (Ф11, нигде в плане не названа).** Если человек на телефоне, а Диспетчер вызывает `desk_use("user")`, окно согласия появляется на мониторе, где никого нет. Таймаута нет, поэтому ход Диспетчера ждёт бесконечно, а человек видит только «снимаю…».

Варианты исправления [П]:
- **(а) MVP.** Пока у разговора телефонный «пол» (`floor { owner: phone }`), `desk_use("user")` сразу отказывает словами («стол пользователя покажу только с подтверждения на телефоне»). Диспетчер передаёт это человеку.
- **(б) Этап 2+.** Согласие на стол пользователя становится `Decision` с новым `Source::Desk` (перечисление открыто, Ф7, старые клиенты увидят `Unknown`). Ответ — только нажатием с подписью ключом решений (Face ID), голосовое «да» не принимается (transport.md §7).

Это код `nova-comp/src/agent/ask.rs` и `nova-mcp` — вне областей P0, B1, B2 и B3 (вопрос В1).

Агентские тесты и проверки остаются на «Столе агента» и стол пользователя не открывают.

**Таймауты в этом сценарии.** Своего срока у снимка нет: ход Диспетчера виден («снимаю…»), человек может прервать его через `interrupt`. Blob ждёт, пока живо соединение, и продолжается с `offset`. Единственный короткий срок — простой QUIC 10 с с keep-alive 3 с (transport.md §5): это потеря связи, а не «долгая работа».

---

## 4. Риски и вопросы

| # | Риск или вопрос | Предложение |
|---|---|---|
| R1 / В1 | Согласие на стол пользователя спрашивается на пустом мониторе без таймаута (§3) | (а) в MVP, (б) потом. Нужен владелец `nova-comp/src/agent/ask.rs` и `nova-mcp/routing.rs` — отдельная задача или issue `bug` |
| R2 | Дубль хода при повторе `say` | §1.8: `client_id` до журнала и очереди службы |
| R3 | Снимки браузера и окон могут содержать чужие данные (почта, tg), а `agent_output` уходит на телефон автоматически, как в окно | права по `origin` в `hub/blob.rs`. В2: нужен ли отдельный флажок «снимки агента на телефон»? |
| R4 | Сообщение в очереди сессии (Ф6): «прочитано» может прийти через часы | подсостояние `accepted{queue_n}`; таймаута нет — это законное ожидание |
| R5 | `MESSAGE_MAX` 200 МБ и `FILE_MAX` 50 МБ для 4K PNG хватает, для видео нет | MVP без видео (план разработки §4); предел двери — с видео |
| R6 | `hub/blob.rs` делает жёсткую ссылку из папки сессии в каталог клетки. Если это разные ФС, получится копия и удвоение места | предел `blobs/` на устройство и вытеснение старого; S4 мерит |
| R7 | Миниатюры: `nova-media-prep` пока не существует, а без миниатюры сценарий A гонит 4K-оригинал по сотовой сети | в MVP миниатюра — уменьшенный JPEG тем же процессом. Без `ffmpeg` для фото хватит кода на Rust [?] |
| R8 | Подпись `proof` с «сроком» — это окно действительности, а не таймаут ожидания | [П] 120 с: ответ должен быть свежим против повтора; человек подписывает сразу после показа. Просрочка → `proof_invalid` словами, карточка остаётся |
| В3 | Достаточно ли `read` = `TurnStarted`, или нужно «ход с этим сообщением закончен»? | достаточно: конец хода и так виден в журнале |
| В4 | Нужен ли в MVP прямой `snapshot` (план разработки §2, таблица) мимо Диспетчера? | нет, в MVP только через Диспетчера (сценарий A). Прямой `snapshot` — после (б) из R1 |
| В5 | Пропустит ли `check-hygiene` два типа (`nova-agent::Attached` и `nova-phone::Attachment`)? | проверить до кода; если нет — общий тип в крошечном крейте без зависимостей |
| В6 | Трейт `Transport`: `sample` и `play_file` без `Option` | B1 решает: программа-отказ или правка трейта (тогда по `local.rs` — ноль изменений поведения) |
| В7 | Владение `hub/phone_door.rs`: план разработки §4 отдаёт `nova-agentd` целиком B1, а по смыслу дверь — B2 | разделение — в таблице §6 |

---

## 5. Образцы JSON для Rust и Swift [П]

**Где лежат.** Один источник: `crates/nova-phone/samples/v1/`, файл на образец и `manifest.json` вида `[{ "file", "type", "roundtrip": true|false }]`.

**Набор (≈ 30 файлов):**
- рукопожатие: `hello`, `hello_resume`, `welcome`;
- сообщения: `say_text`, `say_with_upload`, `say_with_blob_ref` (обсуждение), `say_retry_same_id`;
- загрузка: `upload_begin`, `upload_state`, `upload_header`, `upload_progress`, `uploaded`;
- доставка: `delivery_queued`, `delivery_accepted_seq`, `delivery_accepted_queue`, `delivery_read`, `delivery_failed_target_gone`;
- журнал: `entry_user_with_photo`, `entry_agent_output_shot`;
- blob: `blob_get_thumb`, `blob_header`;
- ошибки — по одной на каждый `code`;
- совместимость: `forward_unknown_field` (лишнее поле игнорируется), `forward_unknown_kind` (→ `Unknown`), `forward_unknown_origin`, `old_entry_without_attachments`.

**Тест на Rust** (`nova-phone`, `#[cfg(test)]`): каждый образец разбирается в тип из манифеста. Для `roundtrip` сериализация обратно сравнивается как `serde_json::Value`, без учёта порядка ключей. Для `forward_*` — разбор успешен и `Unknown` на месте.

**Тест на Swift** (`ios/`, XCTest, владелец C1): те же файлы по относительному пути. `Codable` с ручным `init(from:)` для открытых перечислений (`unknown` по умолчанию), сравнение через `JSONSerialization`.

**Ловушки, которые фиксируют образцы:**
- `u64` → `UInt64`/`Int64` в Swift;
- у необязательных полей — `skip_serializing_if` в Rust и `decodeIfPresent` в Swift;
- snake_case явно через `CodingKeys`, без глобальной стратегии;
- sha строчными буквами;
- время в мс, не в секундах.

Это защита от повтора расхождения Rust и Swift: образцы — один набор файлов, и CI на Linux (Rust) и на Mac (Swift) читают одни и те же.

---

## 6. Владельцы файлов, без пересечений [П]

| Задача | Владеет (пишет только она) |
|---|---|
| **P0** | `crates/nova-phone/**` (с `samples/`), `crates/nova-agent/src/wire.rs`, `crates/nova-agent/src/shot.rs`, новый `crates/nova-agent/src/attached.rs`, `docs/phone/protocol-v1.md` |
| **B1** | `crates/nova-agentd/src/{dispatcher.rs, hub/floor.rs, hub/talk*}`, новые `crates/nova-talk*`, `crates/nova-brain/src/talk/` (перенос), `crates/nova-voxd/src/transport/{mod.rs, phone.rs}`, `crates/nova-voxd/src/speech/play*`, `scripts/nova-agentd`, `session/` (юнит) |
| **B2** | `crates/nova-phoned/**` (в том числе проекция и кольцо resume), `crates/nova-agentd/src/{doors.rs, hub/phone_door.rs, hub/proof.rs}`, `crates/nova-ctl/src/phone*`, клетка `nova-phoned`, `scripts/tcb-paths` |
| **B3** | `crates/nova-agentd/src/{files.rs, shots.rs, hub/say.rs, hub/blob.rs, hub/delivered.rs}`, `crates/nova-media-prep/**`, `crates/nova-mcp/src/tools/dispatch/**`, `scripts/check-phone-{upload,media,shots}` |
| **C1** | `ios/**` (в том числе Swift-тест образцов) |
| **D1** | `scripts/` сборки и подписи iOS, `.github/workflows/*phone*`, `docs/phone/delivery/` |
| **Никто из них** | `nova-comp/src/agent/ask.rs`, `nova-mcp/src/tools/routing.rs` (R1/В1), `nova-remote-*` |

Отличия от план разработки §4:
- `wire.rs` и `shot.rs` у P0 до заморозки v1, после заморозки — только через P0.
- Дверь и подписи — у B2, а не у B1.
- `say.rs` с дедупликацией и `blob.rs` — у B3, потому что это доставка.

---

Решения нужны по трём пунктам: R1 (вариант (а) или (б) и кто владеет `ask.rs`), В2 (отдельное право «снимки агента на телефон») и В4 (без прямого `snapshot` в MVP). Решать их до старта P0 не обязательно, но до заморозки v1 — нужно.
