# B2: минимальный контракт доверия (семантика до wire)

Статус: review draft, **не production wire и не разрешение реализации production**.
Gate и findings — the trust review (not kept in the public tree).
Backend/canonical writer — задача 544, клиент — задача 541. Test wire `4b454aa79`
не меняется. Ниже согласована с клиентом локальная семантика identity/outbox;
signing bytes, алгоритмы, encodings и production Path ещё не заморожены.

## 1. Identity, epoch и outbox

- `computer_identity`: отпечаток корневого публичного ключа **владельца данных**.
  Не hostname, IP, путь, отображаемое имя или произвольная строка из QR. Алгоритм
  fingerprint и key encoding определит единственный canonical module. До этого
  клиент хранит bounded opaque String и не вычисляет fingerprint самостоятельно.
  Корневой ключ живёт за границей phoned. Замена root означает другую computer
  identity и новую явную привязку; произвольного «доверять новому ключу» нет.
- `device_identity`: owner-issued уникальная идентичность **регистрации** устройства.
  Имя телефона не identity. Повторное pairing создаёт новую регистрацию, даже с
  тем же названием/ключом. Нельзя переиспользовать отозванный device id.
- `key_epoch`: owner-issued неповторяемое opaque поколение полного зарегистрированного
  набора ключей привязки. Смена device/link/decision keys или доверенных peer keys
  требует новой epoch. Reconnect, IP, relay, сон приложения и token refresh её
  не меняют. Это не часы, локальный счётчик и не transport session id. Отдельная
  `grant_revision` меняется при правах; она не подменяет key epoch.
- Owner root подписывает binding регистрации с fingerprint всех ключей/ролями,
  epoch и текущими grants. QR лишь переносит candidate root, который человек
  подтверждает защищённой церемонией; парсер QR не создаёт TrustedIdentity.
- Outbox bound к точной тройке `{computer_identity, device_identity, key_epoch}`
  плюс op/project/session/payload digest/client message id. Mismatch → quarantine
  **до сети**, без sign/send/new id/автоматической миграции. Legacy device-only
  store, corruption, пропавший key handle и rollback → fail closed с видимой
  причиной и явным recovery. Идентичности не выводятся из адреса.
- Выбор другого адресата/перепривязка — новое явное действие человека, не retry.
  Исходный uncertain item сохраняется: новая отправка может дублировать прежний
  эффект, поэтому интерфейс должен объяснить риск до нового действия.

## 2. Минимальные порты клиента

Domain не зависит от SwiftUI, Apple, транспорта или crypto encodings.

`Path::connect(expected)` возвращает `PathPeer<Connection>` только после проверенного
адаптером handshake. Peer содержит opaque verified remote identity, binding context
и negotiated protocol. `open_checked` проверяет полноту context, expected peer и
binding; при mismatch закрывает/дропает peer до выдачи канала. Адрес лишь route hint.
Никаких TOFU, accept-any certificate, trust по строке или production fallback в test.
Конструкторы verified peer закрыты в reviewed adapter; mock доступен только test.

Path отвечает за transport peer, но не доказывает owner authority через compromised
phoned. Client core отдельно проверяет root-signed binding/challenge/response.
Owner не доверяет forwarded `peer_verified=true` или exporter от phoned как
самостоятельному полномочию. Как exporter криптографически связывается с owner
challenge, обязан определить canonical codec review; отсутствие такого механизма
закрывает production Path, а не разрешает пустой binding.

`DeviceKeyPort` принимает opaque handle + canonical signing request; возвращает
public key с binding и signature с явно привязанными purpose/key id/algorithm.
Domain может использовать associated type `CanonicalRequest`, не задавая bytes.
Canonical Rust core создаёт request и его подписываемые данные; Swift не собирает
JSON/preimage, не дописывает nonce/проект и не делает собственную канонизацию.
Bound signer проверяет полную тройку/public key перед sign; Apple adapter повторно
проверяет handle/binding/доступность ключа в момент подписи, возвращает отказ при
инвалидации/отмене/lock, без software fallback или скрытого создания ключа.

Link/auth/decision key имеют разные purpose. Наличие public key не доказывает
hardware backing. Успешный LAContext/Face ID bool не является серверным proof.
Для decision purpose trusted UI должен показать точную цель и ответ, а key policy
потребовать человеческую авторизацию конкретной подписи. Политика ключа и возможное
повторное использование authentication context проверяются отдельно на устройстве.
Ни реальные ключи, ни production factories на этапе local prep не создаются.

## 3. Pairing state machine и authority

`Unpaired → Candidate → AwaitingHuman → Registered`, отказ/timeout → `Unpaired`.
Только local pairing authority создаёт pending pairing и фиксирует регистрацию.
QR содержит version, candidate computer root/peer material, pair id, случайный
одноразовый token и routing hints; никакие grants из QR не исполняются сами.
Одна попытка с token резервирует pending transcript, чтобы второй телефон не мог
сменить ключи под уже открытым диалогом. Снимок QR может сорвать попытку: нужен
новый QR; это не обход human confirmation.

Обе стороны доказывают владение candidate keys и сравнивают код, derived из полного
transcript (обе identity, обе randomness, fingerprints/roles, epoch, version, grants).
Короткий код не MAC, не подпись и не единственное доказательство доверия.
Доверенный локальный human adapter подтверждает digest **этого** transcript и
выбранные минимальные права, после чего owner атомарно расходует pairing intent и
пишет регистрацию. Ответ клиенту подписан owner root и повторяет тот же binding.
Pairing/rekey не может делать уже привязанный телефон, bridge или агент.
Точный protected input path отсутствует: C2 остаётся открыт, реальная регистрация
не включается. Пароль Linux не проходит через phoned/модель/логи.

## 4. Challenge, signatures и replay

Минимальные семантические поля подписываемого intent:

`protocol + purpose/role + computer_identity + device_identity + key_epoch +`
`grant_revision + owner_boot_generation + connection_binding + challenge_id +`
`nonce + deadline + operation + project + session_incarnation + request_id +`
`client_msg_id? + payload_hash + decision_binding?`.

Login, pairing, request, decision, receipt и owner response — отдельные domains;
одна подпись никогда не принимается в другой роли. Owner challenge подписан root
и включает свежий client nonce, полный binding и digest intent. Request proof
включает digest этого challenge. Server time/deadline проверяется owner clock,
а не часами телефона. Вход по ключу не выдаёт bridge bearer-полномочие подписывать
последующие read/Say/decision. Каждый intent проверяется владельцем данных.

До завершения owner auth нет overview, lists, Entries, Watch или сведений о
проектах; допускаются только bounded protocol negotiation/pairing challenge.
Owner response подписывает request digest, обе randomness/connection context,
trust binding, grant generation и точный payload digest. Stream frames дополнительно
связаны с subscription id, порядком/seq и cutoff generation; старый подписанный
ответ не становится свежим ответом другого запроса. Проверка выполняется Rust core
до обновления UI/outbox. Иначе compromised phoned мог бы менять ответы и receipts,
даже не умея подделать device signature.

Client core сверяет challenge intent digest со своим локально подготовленным
intent, не подписывает произвольный payload, присланный сервером. До успешного
owner proof доступны только bounded hello/challenge/pairing сообщения, не overview,
списки, journal, receipts или названия проектов. Ответ owner связан с protocol,
обеими identity/epoch, challenge, request digest, connection context, payload hash
и порядком stream событий; клиент проверяет эту связь до UI/outbox transitions.
Подмена Accepted, cursor, last_seq или snapshot compromised bridge должна давать
отказ. Конкретная схема аутентификации stream chunks (подписи или отдельный
end-to-end session key, недоступный bridge) — открытая часть C1/H1 до wire freeze.

Canonical module задаст один versioned preimage codec, digest, алгоритмы, public
key/signature encoding и vectors. Обязательны reject ambiguous/duplicate JSON keys,
invalid Unicode/oversize, unknown critical fields/algorithm/version; нет floats,
нормализации текста перед hash или двух различных bytes для одного intent.
Обычное serde serialize и Swift JSONEncoder не назначаются схемой подписи.
Неподдерживаемая security version → explicit отказ без downgrade к test v1.

Nonce/challenge — CSPRNG, one-use, owner authoritative ledger. Consume и admission
сериализуются с revoke; crash после intent, до доказанного durable admission →
`uncertain`, без нового запуска. Новый boot generation инвалидирует все старые
challenges/tickets. Резюмированный transport проходит свежий owner proof;
0-RTT для приложения отключён. TTL challenge не отменяет долгую задачу или вопрос:
по истечении клиент получает новый challenge **без** автоматического решения.

Replay ledger и idempotency ledger различаются: первое запрещает повтор proof;
второе позволяет новым proof получить прежний результат **того же** request digest.
Same message id + changed payload/recipient → conflict. Новый proof не отменяет
прежний uncertain receipt. Dedup namespace включает полную trust тройку; receipts
должны переживать restart и не разрешать молча «забытое» исполнение после compaction.
Owner signed receipt связывает namespace, op, target, payload hash и durable outcome;
`accepted` означает admission, не успешное завершение хода.

## 5. Права и немедленный отзыв

Owner registry хранит live registration, ключи, epoch, явные project ids и operation
grants; неизвестный проект/op запрещён, wildcard по умолчанию отсутствует.
Для первого узкого B2 scope допустимы лишь overview/tasks/questions/entries/watch
и отдельно разрешённый Say. Overview тоже ограничен grant. Say может запустить
полномочный существующий Диспетчер: это mutation, не «обычное чтение».

Owner actor проверяет актуальный grant и session membership при admission, а перед
release данных — grant generation. Grants из клиента/bridge только пожелание.
Permission reduction/revoke сериализуется с admission, отменяет все idle streams,
pending challenges, новые releases и resumptions. Owner ACK содержит cutoff после
отключения подписок; уже admitted Say не обещается отменить. Уже выпущенные байты
не отзываются из сети и plaintext не стирается у противника. Offline cached данные
на потерянном телефоне сервер удалить гарантированно не может.

Нет polling registry в простое: revoke — отдельное событие владельца данных.
Нужна проверка queued writer/revoke race и запрета post-cutoff owner releases.
Чужой/отозванный клиент не получает receipt/history ради recovery.

## 6. Exact decision binding (закрыто до отдельной реализации)

Decision target: computer/device/epoch/grant + project + session incarnation +
question/approval kind/id + owner-issued durable revision + hash полного snapshot.
Snapshot включает prompt, tool/command/arguments/target, варианты/их порядок,
масштаб разрешения, risk class и эффект; hash одного отображаемого текста мало.
Answer digest включает точный enum решения или упорядоченные ответы/free text,
scope и target digest. Всё это связано с one-use owner challenge/deadline/domain.

Owner атомарно сверяет живой snapshot, текущие права, proof purpose и pending state,
расходует nonce, записывает intent и вызывает существующий consumer. Параллельный
локальный ответ/смена карточки/restart id reuse даёт stale/conflict. Нет default
revision=0, hash пустой строки, подстановки read-only Question или seq из UI.
Один exact decision применяется максимум один раз; ambiguous crash → uncertain,
не новая попытка исполнения. Audit содержит binding/digests/outcome, не секреты.
Read-only lists не расширяются этим документом; Answer/Reply/archive/autopilot
остаются unsupported, как и media/voice/login/curtain.

## 7. Limits, recovery и приёмка

Начальный **предлагаемый** профиль isolated security tests (не wire constants):

| Ресурс | Бюджет и обработка |
|---|---|
| JSON frame | 256 KiB encoded, bounded parser до allocation; oversize закрывает stream |
| History page | максимум 128 entries и 512 KiB; opaque scoped cursor, snapshot too large → явный отказ |
| Connections | 8 на registration, 32 суммарно; отдельный pre-auth pool максимум 8 |
| Live Watch | 4 на registration; очередь 1 MiB, overflow → gap/resync, не silent drop |
| Outstanding challenge | 4 на registration, 64 глобально; consumed/expired не переиспользуются |
| Pair token / auth challenge | 120 s / 60 s owner monotonic deadline; после истечения новый intent/challenge |
| Pre-auth parsing | 10 s idle frame budget, max nesting 16; закрыть peer, permit освободить |
| Handshake admission | не более 4 новых pre-auth attempts/s глобально, burst 8; overflow отвергнуть |
| Durable receipt storage | конечная квота; при заполнении отказ новым mutations, compaction сохраняет tombstones |

Значения требуют frozen config и isolated boundary tests до canonical release;
не объявляются подобранными для сотовой сети. Короткие deadlines ограничивают
unauthenticated resource occupancy/срок доказательства, не время исполнения
пользовательской задачи. Уже работающий long-lived Watch не закрывается по idle
таймеру; его будят данные, revoke или disconnect. Clock anomaly/challenge-state
corruption → invalidate challenges, не принятие истёкших proofs.

Recovery: auth/version/scope mismatch не ретраится скрыто; transport retry только
с ограниченным backoff пока клиент активен; uncertain отображается человеку.
Outbox corrupt не удаляется и не превращается в пустую очередь. Backup rollback
owner state требует новой trust generation/привязки, freeze прежних mutations и
явного восстановления: старые receipt ids нельзя снова считать неиспользованными.
Не журналировать private keys, token, raw proofs или pairing QR; секреты не попадают
в previews/settings/chat. Telemetry имеет конечные бюджеты и redaction.

До снятия gate нужны isolated проверки: wrong peer/owner/device/epoch, token race,
human refusal/forged confirmation, mutation каждого signed поля/domain, nonce reuse,
restart/clock/ledger corruption, foreign scope/op, idle revoke с blocked writer,
stale decision/двойной ответ, same-id retries/uncertain и каждый budget boundary.
Apple key policy и физические свойства Face ID, сеть/фон проверяются устройством
отдельно. Чистый simulator/синтетический key fixture этого не доказывает.
