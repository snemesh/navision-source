# Backend настроек Диспетчера · контракт интеграции s488

Backend сведён с согласованной нативной формой и маршрутом
Настройки → System Brain → Диспетчер. Устройство UI и актуальные контракты:
[форма Диспетчера](../brain-ui/dispatcher-settings.md). Ниже сохранён отчёт
backend-этапа; его ограничения по ещё не подключённому виду относятся к тому этапу.
Модель, усилие, права, роли и автономность узкие настройки не изменяют.

## Общий wire и MCP

`Request::DispatcherSettings { command: Box<Command> }` →
`Message::DispatcherSettings { snapshot }` либо русскоязычный `Error`.
Новых вариантов Request для продолжения backend нет; двери сводной ветки уже
пропускают этот запрос к дополнительной авторизации handler.
MCP `dispatcher_settings(command: JSON string)` отправляет тот же Command.

Области: `{"kind":"defaults"}`, `{"kind":"system"}`,
`{"kind":"project","id":"p1"}`. Диспетчер обращается только к своей System
или Project; Defaults меняет пользователь (Door::Full). Task получает отказ.

| action | Параметры кроме scope | Результат |
|---|---|---|
| get | — | record без history, effective, saved, running, built_in_manager |
| save | expected_revision, settings, reason | такой же снимок после долговечной записи |
| history | after_revision, max_bytes? | history: {items, next_revision}, без текущих текстов |
| project_get | — | project: {project, history: отсутствует} |
| project_save | expected_revision, edit, reason | точный сохранённый снимок project |
| project_history | after_revision, max_bytes? | project.history: {items, next_revision} |

Settings: инструкции **только роли** `instructions`, `inherit_defaults`,
`skill_roots`, `manager_additions`. System независим от Defaults; Project может
наследовать общие значения. Manager встроен, его полный текст read-only;
пользовательское дополнение хранится отдельно и не затирается unpack.

Примеры узких правок (revision берётся из последнего project_get/project_save):

```json
{"action":"project_save","scope":{"kind":"project","id":"p1"},"expected_revision":4,"edit":{"field":"knowledge","auto":false,"paths":[]},"reason":"Базу подключаем вручную"}
```

```json
{"action":"project_save","scope":{"kind":"project","id":"p1"},"expected_revision":5,"edit":{"field":"instructions","text":"Сверяй изменения с архитектурой."},"reason":"Урок приёмки задачи"}
```

`Project.instructions` получают все агенты проекта; это не role-only Settings.
`Project.knowledge_auto: Option<bool>`: None сохраняет legacy empty=auto,
Some(true) включает поиск, Some(false) выбирает ручной Project.knowledge,
включая пустой список. Узкое изменение не нормализует и не заменяет чужие поля
проекта (даже пробелы в выборе усилия сохраняются).

## Ревизии, атомарность, согласованность

`Project.revision` относится ко всем полям проекта, не только к настройкам.
Все операции projects.json — новый project_save, старые SaveProject,
ProjectInstructions и DeleteProject — идут через одну очередь project_io.
Сначала worker читает последний каталог и проверяет revision, затем строит
кандидат и пишет его атомарно. Hub получает только Vec<Project>, публикует его
в кеше/Slot.project, после этого отвечает клиенту и запускает следующий job.
Полная устаревшая форма SaveProject не может отменить новую узкую правку.
Текущая форма проекта сохраняет базовый Project целиком и переносит revision.
Старый клиент, не переносящий revision, получает конфликт на обновлённом проекте.
DeleteProject и старый ProjectInstructions используют revision кеша в момент
приёма запроса; более новая запись впереди них тоже вызывает конфликт.

ProjectGet загружает committed-каталог на worker и публикует тот же снимок до
ответа. Старый Projects читает только последний опубликованный кеш, без I/O.
Снимки роли и проекта имеют разные домены revision: project-ответ содержит
project-блок и пустую оболочку role-полей. Нельзя принимать эту оболочку за
сохранённые правила роли. Controller учитывает различие, не стирает черновик роли
при обновлении проекта/страницы истории. Так два файла не притворяются одной
атомарной транзакцией и их большие тексты не складываются в один кадр.

В projects.json аудит лежит в Catalog.instruction_history[id], отдельно от
Project. Каждая запись: revision, at_ms, reason, author, before, after.
`InstructionChange::diff()` использует общий FileDiff. Правка текста и её аудит
попадают в один атомарный файл; история не копируется в Slot.project/startup.
При удалении проекта аудит на диске сохраняется. project_history доступен для
существующего проекта; аудит удалённого остаётся в файле для восстановления.

Новые project_save требуют reason. Старый ProjectInstructions требует why при
реальной правке (no-op не добавляет аудит). Для старого SaveProject, у которого
нет поля причины, аудит честно фиксирует технический источник «Изменение через
форму проекта (SaveProject)», а при создании — «Создание проекта пользователем»;
содержательную причину передаёт новый узкий protocol. Автор — user либо dispatcher:id.

## История и большие тексты

Get/Save **не содержат весь Record.history**. В файле сохраняется полный аудит.
Первый запрос истории: after_revision=0. Следующий — next_revision полученной
страницы; null означает конец. Курсор эксклюзивный: элементы с revision больше
курсора, по возрастанию. Новые записи могут добавиться между страницами;
прочитанный префикс неизменен, дублей из-за добавления нет.

max_bytes — необязательный бюджет JSON именно Page (items+next_revision).
Служба ограничивает его оставшимися байтами реального wire MAX_LINE после
сериализации оболочки ответа; это не квота на число записей и не срок работы.
Одна слишком большая для выбранного бюджета запись даёт понятный Error с
предложением увеличить max_bytes. Пустой бюджет меньше заголовка Page — Error.
Ничего из аудита не обрезается. UI хранит страницу и явный next cursor;
можно начать заново с 0. Для сравнения before/after доступны общие diff-методы.

У настроек нет нового произвольного предела в символах. Защита выводится из
существующего MAX_LINE nova-agent: сериализованный ответ обязан помещаться в
кадр. Save проверяет будущий Get **до записи**, с учётом JSON-экранирования,
record/effective и встроенного manager. Save Defaults проверяет также Get всех
известных проектных настроек с наследованием. Одна новая запись аудита также
обязана помещаться в history-only ответ. ProjectSave/SaveProject/ProjectInstructions
проверяют свои ответы и новый элемент аудита до записи проекта. Ошибка объясняет,
что надо уменьшить текст настройки; исходный файл и аудит остаются прежними.
Динамический running-список не может сделать валидную проекцию нечитаемой:
если он не помещается в оставшиеся байты, ответ сохраняет все настройки/аудит,
а running очищается с явным running_unavailable=true. Controller обязан показывать
Unknown и не доверять кешированному ack в этом случае. Флаг false уже входит в
исходный расчёт размера; true на байт короче, поэтому fallback всегда помещается.
Это не удаление аудита и не утверждение, что все агенты применили настройки.
У MCP есть собственный входной лимит строки: особо большие допустимые внутренним
wire команды могут не пройти его транспорт. max_bytes позволяет клиенту выбрать
меньшую страницу, без изменения полного аудита.

## Исполнение и отказы

В hub/paint нет нового дискового I/O. Проверка папок, чтение, CAS, сериализация,
история и запись идут на worker. Hub::set_projects — прежняя блокирующая
**bootstrap-функция до запуска actor**, request-пути её не вызывают.
Настройки по умолчанию не запускают polling/таймеры; worker существует только
пока выполняет конкретную операцию. Искусственных production timeout нет.

Ошибка load/broken JSON не перезаписывает файл. Ошибка save не публикует кандидат;
клиент видит Error, кеш остаётся на durable-версии. Как у write_atomic вообще,
ошибка после rename может означать неопределённую долговечность: клиенту следует
обновить снимок, а не повторять устаревшую запись вслепую. Panic worker даёт Error;
spawn failure отвечает ожидающему клиенту и не оставляет очередь занятой.
После остановки службы неотвеченный запрос может требовать повторного чтения;
успех до завершения записи не выдаётся.

Один service-writer — явное ограничение. Ручной сторонний процесс, который меняет
файл без протокола и без обновления revision, не участвует в CAS. Полный JSON-аудит
читается/пишется на worker; при очень больших объёмах потребуется другой адаптер
хранилища. Его размер не урезается молча.

## Hooks запуска агенту487

Файлы agents/preparing/dispatch/world и applied-hook в этом продолжении не менялись.

На hub: `let store = hub.dispatcher_settings_store();` — только Arc clone.
На worker исходный Store поддерживает `store.startup(scope, now_ms)?`.
Текущий Tracked-handle 487 сначала делает execute(Get), вычисляет Fresh, затем
`let settings_before = settings_before.map(|s| s.startup());` — дальнейшие
сравнения effective/saved и configure остаются прежними.
Тип Startup содержит **только effective и saved**, без Record/history/built-in.
После обычного configure: `startup.configure(&mut config, is_dispatcher)`.
Корни добавляются в Config.skills.roots; role-only текст — только диспетчеру.
После успешного старта остаётся прежний
`hub.dispatcher_settings_applied(id, generation, revision)`.
При ошибке/устаревшей generation подтверждать применение нельзя.
Старый Snapshot::configure оставлен совместимым, но Prepared следует хранить Startup.

## Точки UI/MCP

Controller: load/save правил, load_project, knowledge(auto, paths, reason),
instructions(text, reason), history_page(project, after_revision, max_bytes).
History.next_role/next_project дают продолжение; полученная страница не заменяет
несохранённый draft. Четыре Tab уже есть. Transport работает на Worker InTurn,
возвращает ответы через wake/pump вне paint. Дифф нужно готовить вне paint,
используя Change::diff или InstructionChange::diff.
Журнал целей по-прежнему читает hub, не копируется в хранилище настроек.
Ledger/Goal Open+note, MCP reopen_goal/goal_history остаются прежними.

## Основания решения и навыки

Области настроек и итоговый текст следуют подходу
[VS Code User / Workspace Settings](https://code.visualstudio.com/docs/configure/settings)
([исходник](https://github.com/microsoft/vscode-docs/blob/main/docs/configure/settings.md)).
Защита от lost update следует принципу
[RFC 9110 If-Match](https://www.rfc-editor.org/rfc/rfc9110.html#name-if-match),
без добавления HTTP. Атомарная запись — существующий nova_paths::file::write_atomic.
Отдельный файл роли сохраняет независимость System и проектных Defaults;
Project.instructions вместо него нарушил бы границу роли. Для проектов очередь
выбрана вместо синхронного mutex на hub: hub не ждёт файловую систему.
БД дала бы межпроцессные транзакции, но здесь один writer и уже существующий Store.

Использованы novaos-dev и прочитанные локально engineering:system-design,
engineering:architecture, engineering:testing-strategy, engineering:code-review.
Skill tool отсутствует, файлы найдены в синхронизированных plugins и прочитаны напрямую.
simplify не найден. Вид до согласования не проверялся и не устанавливался.

Уроки координатору: (1) пустой список и режим — разные данные;
(2) любой legacy whole-object writer должен участвовать в CAS узких edits;
(3) аудит хранится целиком, ответ и startup — отдельные проекции;
(4) commit → publish → reply — порядок, предотвращающий откат видимого snapshot.

## Сквозной сценарий и выполненные проверки продолжения

Новый `scripts/check-dispatcher-project-settings --bin target/debug OUT` использует
общий check-agentd-promises/check-brain-acp harness, настоящий socket/actor/worker,
свои HOME/XDG/состояние/сокеты, без модели и пользовательского сеанса.
Проверяются manual+[], обязательная причина, stale SaveProject, два конкурентных
редактора одной revision (один победитель), все страницы обоих аудитов, сохранность
моделей, restart именно тестового daemon и broken catalog без overwrite/publish.

Выполнено 51/51 проверок; отчёт этого запуска:
`/tmp/nova-s488-project-settings-proof/checks.json`, лог службы рядом.
Код сценария сохранён в репозитории, готов к включению координатором в общий план.

До свежего сведения 487 успешно прошли:
- nova-agent dispatcher_settings: 8 тестов (включая большой валидный текст,
  несколько ревизий и oversized Save с побайтной сохранностью исходного файла);
- nova-agent projects: 28 тестов совместимости модели/хранилища;
- nova-brain dispatcher_settings: 3 теста;
- nova-mcp settings::tests: 8 тестов, включая 2 теста нового protocol adapter;
- agentd project_settings: 5 тестов очереди/отказов/истории;
- agentd project_instructions: 3 теста прежнего пути с новым аудитом;
- clippy пяти затронутых крейтов со всеми targets; hygiene и diff check.

Первый широкий фильтр agentd project_ дал 11 pass / 5 fail в старых сценариях,
ожидавших синхронный fake startup. Свежий World от 487 уже влит в эту ветку.
Координатор подтвердил, что после получения результата сам добавит отказной arm
для новых Command в тестовом Memory::execute защищённого preparing/settings.rs
и переведёт settings_before в Startup после Fresh. Эти защищённые файлы здесь
не редактируются; статус финальных проверок после сведения указан в отчёте задачи.
Установленная версия, UI и поезд в этом продолжении не запускались.

### Итог после сведения fa1204285 и cold rewind

В дополнительной detached worktree от `5d432472e` применён **только** согласованный
тестовый arm `_ => Err("unsupported test command".into())` в Memory::execute
preparing/settings.rs. В исходной ветке этот защищённый файл не редактировался.
Патч проверки сохранён в `/tmp/nova-s488-project-settings-proof/integration-test-arm.patch`.

- В этой копии `cargo test -p nova-agentd --bin nova-agentd`:
  **713 passed, 5 ignored, 0 failed**, полный набор, включая ранее падавшие project_/World.
- В этой же копии `cargo clippy -p nova-agentd --all-targets -- -D warnings`: прошёл.
- В исходной worktree после добавления флага running_unavailable:
  `cargo test -p nova-agent -p nova-brain dispatcher_settings --lib`: **8 + 3 passed**;
  `cargo test -p nova-mcp tools::dispatch::settings::tests --lib`: **2 passed**.
- В исходной worktree clippy nova-agent/nova-brain/nova-brain-app/nova-mcp
  со всеми targets и отдельный clippy production nova-agentd: прошли.
- Настоящая отдельная служба: `check-dispatcher-project-settings`: **51/51**;
  журналы и checks.json лежат в указанном выше proof-каталоге.

Этим закрыты backend/protocol/controller/MCP для knowledge, общих инструкций,
CAS всех project writers, согласованных снимков и постраничного аудита.
Оговорённые тестовый arm и лёгкий startup внутри защищённых файлов включает
координатор. Согласованный UI, общий CI/поезд/установка и проверка установленного
применения остаются общей интеграцией, а не утверждением этого отчёта.
