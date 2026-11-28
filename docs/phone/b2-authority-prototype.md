# B2 authority prototype: C1/C2 после review 3bf74925b

2026-11-16. Только isolated code, без production factories, реальных ключей,
регистраций, approvals, Диспетчера, PAM, системных служб или интернет-listener.

Следующий native этап выполнен и описан отдельно:
[b2-native-prompt.md](b2-native-prompt.md). Ниже сохранён результат исходного
Python prototype; новый headless GUI результат также не является human provenance.

## C1: минимальная практически проверенная изоляция

Supervisor владеет synthetic owner state и private human channel. Bridge запускается
rootless `bwrap` с whitelist filesystem: read-only `/usr`, private `/dev`, `/proc`,
`/tmp`, `/run`. Нет home/session bus/Wayland/TTY/input devices. Общая клетка CLI
`nova-cage::Cage` с bind всего `/` для этой границы слишком широка.

Отдельные user/PID/network/IPC/UTS namespaces, dropped capabilities, no-new-privs,
запрет nested userns, new session, clean env. Если kernel не даёт создать namespace,
тест падает; fallback/skip не маскирует отсутствие изоляции.

`close_fds=True` оставляет только явные capabilities: fd0 — подключённая узкая owner
door, fd1 — заранее открытый UDP socket, fd2 — report pipe. Probe проверяет точный
allowlist номеров, идентичности socket fd и тип report fd. Реальная production
раскладка FD может быть другой; важно отсутствие ambient authority.

**Переданный UDP fd сохраняет host-network capability**, включая произвольные
назначения. Private netns не ограничивает этот fd. Новые AF_UNIX abstract sockets
принадлежат private netns, поэтому не достигают host trap socket. Не утверждается,
что bridge лишён сети или UDP ограничен одним destination.

Kernel probe сохраняет тот же UID, но не может читать synthetic keys/registry,
symlink и `/proc/{1,self}/root` aliases, писать registry, открыть full pathname
socket/host abstract socket, дотянуться до host PID или private completion FD.
Нет input/TTY/session bus; известные private descriptors не унаследованы. Заранее
переданный UDP fd доставляет свой datagram собственному loopback receiver.
Поддельные human_complete/register/answer по owner door получают unsupported.

Это доказательство выбранной namespace/fd recipe, не deployment настоящего phoned,
не проверка iroh/NAT и не containment произвольного executable по всем syscalls/DoS.
Resource budgets остаются H5. Проверки всех proofs у owner остаются H1/H2:
сама клетка не делает данные bridge достоверными. Root/full unrestricted same-UID
код вне клетки по исходной модели владеет машиной; `0600` стеной не называется.

## C2: runnable fixture Supervisor + Prompt port

`scripts/phone_authority_fixture/prompt.py` теперь содержит supervisor, который
единолично создаёт immutable transcript, pending, child, socketpair и pidfd.
Transcript включает computer/device/epoch, public key placeholders с purposes,
nonce, peer binding, grant revision и project/operation grants. Его SHA-256 digest
имеет отдельный fixture domain: **это не production codec/signing bytes**.

Child получает private completion channel. Приём требует exact bounded frame без
duplicate/extra keys, актуальный pending snapshot, срок, EOF и normal exit именно
этого child. Exit 0 без frame и frame без normal exit не являются подтверждением.
`waitid(P_PIDFD, WNOWAIT)` удерживает PID от переиспользования до group cleanup/reap.
Cancel/error/expiry и exception гасят pending. Timeout очищает свою fixture group;
fork, удерживающий FD в той же группе, проверен. Произвольный потомок с `setsid`
может покинуть group: общий containment произвольного Prompt этим не доказывается.

У сетевой двери нет completion operation. In-process caller supervisor считается
доверенным; поле `origin` само по себе не trust boundary. Boundary — наследование
private fd и изоляция bridge. Все положительные результаты имеют fixture origin
и отдельный fixture store. Production store/заявленное human provenance всегда
отказаны. Это не реальное человеческое подтверждение и не production enrollment.

## Неактивный compositor adapter: конкретный механизм

| Примитив NovaOS | Проверенное место |
|---|---|
| Композитор запускает helper и удерживает child | `crates/nova-comp/src/session/polkit_agent.rs:89` |
| Protected window сравнивается по kernel Wayland PID | `crates/nova-comp/src/session/polkit_agent.rs:75` |
| Agent gestures блокируются около protected ask | `crates/nova-comp/src/agent/hands/mod.rs:153` |
| Allow у secret-free ask недоступна accessibility bus | `crates/nova-polkit-agent/src/window/app/access.rs:56` |
| Headless/Winit/test override не доказывают человека | `crates/nova-comp/src/agent/ask.rs:104` |
| Виртуальные devices не разрешены агентской двери | `crates/nova-comp/src/ipc/agent.rs:70` |

Следующий native Prompt adapter использует существующее protected окно, но должен
иметь отдельный typed pairing transcript/completion. Generic `--ask` exit code
недостаточен. Helper — фиксированный absolute installed binary, без PATH fallback
или writable worktree; environment чистый. Bridge не получает comp/Wayland/AT-SPI,
input, owner keys или private completion endpoint.

Композитор локального Udev seat регистрирует точный protected PID до обработки
подтверждающего input. Pairing adapter отдельно отвергает Headless/Winit/Remote и
`NOVA_ASK_PERSON`: общий `Asking::person()` допускает Remote/test override и поэтому
не подходит как provenance. App ID не является authentication окна.

Окно получает owner-authenticated полный transcript по private fd, показывает обе
identity, fingerprints/comparison code и точные grants. Completion включает
ceremony id и digest; только owner атомарно consume-and-enroll актуальный pending.
Lock, requester disconnect, cancel, helper crash и смена keys/grants отменяют его.
Registry не пишет ни UI, ни bridge. Secret-free protected confirmation не является
выполненной проверкой Linux password, предложенной старым Reference; PAM не нужен
этому прототипу и не изменялся. Native adapter пока спецификация, а не реализация.

## Проверки и повторное review

```
python3 -B scripts/check-phone-authority
cargo test -j 4 -p nova-polkit-agent --lib window::app::access::tests -- --test-threads=4
```

12 authority tests, 26 kernel assertions — PASS. Существующие accessibility tests:
3 passed, 0 failed. Эти тесты не выполняют PAM или реальные approvals.
Логи: `target/check-phone-authority/` (генерируемые local evidence, не wire).

Покрыты mutation каждого pending/transcript поля, старое окно, replay,
malformed/duplicate/extra/oversize completion, cancel/expiry, exit 0 без frame,
frame + fail/death, EOF, зависший child/fork-hold, exception при spawn/pidfd,
неизменность registry, отказ production store и network-forged approval.
Два последовательных независимых read-only review проверили boundary и lifecycle.
Замечания о точном FD allowlist, терминальности exception и PID reuse исправлены;
ограничения inherited UDP и process groups явно сохранены.

| Finding | Повторный результат |
|---|---|
| C1 | Минимальная isolation recipe выполнима и проверена kernel negatives; перенос на настоящий phoned/deployment ещё не сделан |
| C2 | Transcript/private-channel/lifecycle спроектированы и проверены synthetic supervisor; native protected GUI adapter/human gate ещё не проверены |
| H1–H5 | Не закрыты прототипом; canonical crypto, owner enforcement/revoke/decisions/budgets требуют реализации и negative tests |

Production gate не снимается fake prompt. Следующий доступный шаг — isolated native
Prompt adapter с этим lifecycle и protected-window routing. Он не требует
изменения служб или PAM, поэтому карточка системного разрешения сейчас не нужна.
Для системного deployment/реального seat понадобятся отдельный конкретный сценарий
и разрешение, если сценарий затронет систему. Не просить принять абстрактный риск.

## Точный сигнал снятия HOLD для клиента541

Клиент продолжает local-only port negatives; Vendor остаётся `4b454aa79`.
Fixture digest не импортируется в canonical и не используется для реальной подписи.
Разрешение импортировать новый canonical выдаёт backend owner через Диспетчера,
только с полным набором:

- immutable canonical commit SHA (не SHA этого документа/клиентского prep);
- revision повторного review без открытых критичных design findings;
- SHA-256 canonical signing/verification vectors и точный exporter command;
- backend revision + isolated fixture с verified peer/proof outcomes и allowlist ops.

Нет любого поля — HOLD. Этот сигнал разрешает импорт и isolated Rust/Simulator
integration, не production activation, не включение human mutations и не утверждения
о physical Face ID/cellular. Публикация, listener, PAM/занавес остаются закрытыми.
