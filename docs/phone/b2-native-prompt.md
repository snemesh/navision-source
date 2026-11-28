# B2: isolated native protected Prompt

> **2026-11-17: retired.** The compositor/polkit-agent fixture code and `scripts/check-phone-native-prompt`
> described here were removed from the branch before review (the compositor's own layout tests refuse fixture
> hooks, and the production human gate is polkit through `nova-phone-authd`, see
> [b2-production-plan.md](b2-production-plan.md) D-A). The code is in git history `155b2e731..96b770948`;
> the evidence below stays as recorded then.

Продолжение `455b295a8`, 2026-11-16. Проверяется native GUI/lifecycle, **не человек**.
Production HOLD и клиентский Vendor `4b454aa79` сохраняются. Этот документ и
fixture JSON не являются canonical release, signing codec или разрешением mutations.

## Что реализовано

- `nova-phone/fixture-prompt`: strict bounded synthetic transcript/completion,
  явный fixture origin, digest всего transcript. Модуль выключен по умолчанию;
  text/lists v1 и его VERSION/операции не меняются. SHA-256 используется только
  для fixture equality: подписей, реальных ключей и peer authentication здесь нет.
- `nova-polkit-agent` example `phone-prompt-fixture`, доступный только с feature:
  existing secret-free NovaOS window показывает весь transcript, read-only grant,
  placeholders ключей и comparison code. Native helper принимает данные и отвечает
  через private unnamed Unix channel, а не argv/открытый listener.
- `nova-comp/phone-prompt-fixture`: compile-time opt-in startup hook. При наличии
  fixture FD Udev/Winit/Remote отвергаются **до** init backend. Default binary
  проверен на отсутствие fixture entry. Headless подтверждение всегда synthetic.
- Композитор выбирает только absolute sibling example, без PATH/installed fallback,
  очищает environment, проверяет/CLOEXEC-ит FD до запуска потомков. Helper получает
  private channel как stdio; остальные descriptors закрыты на exec через общий
  `nova_child::bind_to_parent`. Он же закрывает parent-death race.
- Точный child PID помещается в protected ask slot до следующего dispatch input.
  Используется существующая проверка kernel Wayland credentials, не app ID.
  `pidfd` + `waitid(WNOWAIT)` удерживают child до очистки matching slot callback;
  затем child reap. `ChildGuard` закрывает также failed waiter spawn.
- Lock отменяет только fixture child через cfg-only hook; owner EOF/extra input,
  Cancel/Esc/crash отменяют helper/pending. Parent compositor death обрывает helper.
  Owner принимает только exact frame + EOF + успешный child/routing outcome и
  актуальный immutable pending. Routing report/exit 0 сами по себе ничего не дают.

Native owner сохраняет write half после первого frame: EOF означает отмену.
Это отличается от старого Python fake Prompt, которому supervisor после запроса
посылал SHUT_WR. Completion пишется непосредственно в UnixStream до shutdown:
line-buffered stdout терял JSON без newline, что обнаружил и поймал end-to-end тест.

В общем окне исправлена только навигация длинного secret-free transcript:
PageUp/PageDown теперь прокручивают command box, Enter по-прежнему не подтверждает.
Регрессионный тест падал до исправления. Пароль/PAM не вызывается и не меняется;
политика задач/Диспетчера не затронута. Новые бинарники не устанавливаются.

## Проверки и evidence

Сохранённый набор evidence,
точные binary hashes,
полный native log,
контрольные суммы файлов.
Сводка validation отдельно сохраняет
непройденный strict compositor clippy и границы положительного результата.
Все состояния/сокеты/шина/окна — собственные headless fixtures. Службы, PAM,
занавес, physical seat, настоящие approvals и ключи не использовались.

55 native assertions — PASS:

- default entry отсутствует; Udev/Winit/Remote и invalid/closed/non-socket FD отказаны;
- bad JSON/oversize/digest/human origin и disconnect до transcript не открывают GUI;
- AT-SPI Allow отказан, Cancel работает; реальные AT-SPI round trips в private bus;
- agent gesture после map и уже запущенная до map очередь останавливаются;
- то же app ID другого PID не получает protection настоящего helper; его private
  completion не подходит genuine pending и не завершает настоящее окно;
- synthetic headless-device click принимается fixture store ровно один раз;
  replay проверяет **те же completion bytes**, не пустое второе чтение сокета;
- cancel/lock/disconnect/crash/extra input/stale epoch и смерть compositor не
  создают enrollment; private completion и routing metadata сохранены отдельно;
- светлый/тёмный вид, PageDown и изменившийся transcript body проверены на снимках.

Снимки просмотрены: начало transcript,
полный digest после PageDown,
тёмное окно,
закрытие после synthetic completion.

Дополнительно PASS: 42 library tests `nova-polkit-agent`, 4 `nova-phone` с fixture
feature и 2 default contract tests, 2 example tests, 2 compositor fixture tests;
прежние 12 authority tests с 26 kernel assertions. Hygiene и diff-check проходят.
Независимое review сделано отдельным агентом только чтением; он проверил исходники,
не выдавал собственное чтение за повторный runtime прогон. Blockers для isolated
prototype не найдено; physical human gate и H1–H5 им не закрыты.

**Ограничение validation:** strict compositor clippy падает на существующем
`clippy::large_enum_variant` в `chrome/command_bar/nova.rs:25`, воспроизведено и
без fixture feature на Rust 1.99.1. Строгий clippy `nova-phone`/`nova-polkit-agent`
проходит. Scoped compositor clippy проходит с единственным command-line exception
`-A clippy::large_enum_variant`; source suppression не добавлялся. Это не полный
зелёный strict compositor/workspace check и не готовность к merge/deployment.

## Воспроизведение в своём worktree

Только jobs <= 4, никаких install/systemctl/sudo. Сначала сохранить default baseline,
затем собрать экспериментальный feature; иначе baseline preparation откажет.

```sh
cargo build -j 4 -p nova-comp -p nova-ctl
python3 -B scripts/check-phone-native-prompt --save-default-baseline
cargo build -j 4 -p nova-comp --features phone-prompt-fixture --bin nova-comp --example shell_client
cargo build -j 4 -p nova-polkit-agent --features phone-prompt-fixture --example phone-prompt-fixture
python3 -B scripts/check-phone-native-prompt
```

Runner сам создаёт private dbus session/HOME/runtime/config/state и уникальный
evidence run под `target/check-phone-native-prompt/`. Невозможность запустить
fixture не считается PASS. Для тестов с software renderer используется llvmpipe;
действия пользователя на его рабочем столе не воспроизводятся.

## Точный статус findings и gate

| Finding | Статус после native prototype |
|---|---|
| C1 | Kernel isolation recipe проверена на synthetic bridge; настоящий phoned/deployment в эту клетку ещё не перенесён |
| C2 | Native protected routing/private transcript/lifecycle и negatives подтверждены в headless fixture; physical human confirmation не подтверждён |
| H1 | Production peer/key/epoch, challenge signatures/domain separation/replay и canonical codec/vector review открыты |
| H2 | Production atomic device grant/revision + operation/project checks у owner открыты; имеющийся test scope не заменяет их |
| H3 | Production idle stream revoke/cutoff и race с writer открыты |
| H4 | Production exact decision/revision/target/answer binding открыты; Answer/Reply по phone по-прежнему unsupported |
| H5 | Native frame bounds проверены; production quotas/paging/replay-ledger/recovery budgets открыты |

Для клиента541 это результат прототипа, **не сигнал снятия HOLD**. Vendor остаётся
`4b454aa79`. Не создавать auth/signature bytes из fixture module. Canonical release
возможен только после codec/vector review с полным набором сигнала из
[b2-authority-prototype.md](b2-authority-prototype.md): immutable canonical SHA,
review revision, vectors SHA/exporter, backend revision/isolated verified fixture и
allowlist ops. Native seat/системный опыт — отдельный сценарий и согласование.
