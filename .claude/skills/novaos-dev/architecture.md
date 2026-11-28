# NovaOS: карта для того, кто дорабатывает

Сжатая карта, чтобы найти место изменения и документ подсистемы. Подробности и
«почему» — по ссылкам; если карта разошлась с кодом, прав код, а карту поправь.

## Процессы: что где живёт и почему

Главный замысел: **в компоновщике только то, без чего нет экрана**; всё, что ходит в
сеть, на диск или может зависнуть, — отдельный процесс, его падение не роняет сеанс.
Таблица процессов — `ARCHITECTURE.md` «Процессы».

```
greetd → /usr/local/bin/novaos → nova-hold → nova-comp
         (сокет Wayland и seat держит nova-hold; крах nova-comp → перезапуск, окна ждут и возвращаются)

nova-comp ── службы-потомки по stdin/stdout (nova-child): nova-voxd, nova-sysd, nova-trayd, nova-mediad, nova-recd
          ── сокет управления comp.sock (nova-ipc): nova-ctl, nova-mcp, свои приложения
          ── Xwayland по первому X-клиенту, гаснет через 10 с без них
приложения NovaOS (nova-files, nova-brain, nova-settings, nova-editor, nova-view, …) — клиенты Wayland на nova-app
nova-agentd (служба systemd пользователя) → claude / codex / ACP CLI в клетке bubblewrap (nova-cage) → MCP nova-mcp
root для агентов: nova-sudo → nova-rootd (D-Bus система) → polkit → окно пароля nova-polkit-agent
терминалы: foot над nova-keeper (переживает перезапуск оболочки)
```

- Службы стартуют при первой надобности и гаснут без работы (сроки — `CLAUDE.md`
  правило 2). Новая служба делает так же: `nova-child` (`Link<P>`, `Restarts`,
  `bind_to_parent`) или служба шины с уходом по простою.
- Процесс, который можно перезапустить отдельно, обновляется без перезапуска
  сеанса: как именно — его строка в `scripts/apply-table`.

## Крейты: слои

Зависимости направлены внутрь, домен не знает Wayland и GPU. Таблица всех крейтов —
`ARCHITECTURE.md` «Слои кода», подробнее — `docs/SHELL.md` §4.

| Слой | Крейты | Чего не знает |
|---|---|---|
| домен | `nova-core` (`Command → Effect`: столы, фокус, раскладки) | Wayland, GPU, I/O |
| данные отрисовки | `nova-paint` (`Prim`, `Measure`, `wrap`, `Ids`), `nova-anim` (пружины, `Role` — `docs/MOTION.md`), `nova-theme` (`design/tokens.json`) | GPU |
| хром как данные | `nova-shell-ui` (сцена + зоны клика + роль/подпись), `nova-settings` (модели и действия разделов), `nova-apps` (что за приложение по app id) | Smithay |
| GPU | `nova-render` (`Canvas` — один путь `Prim → GPU` для компоновщика и приложений; кэши с вытеснением), `nova-render-wgpu` (тот же `Prim` через wgpu — клиент Remote Navision) | что за приложение |
| пиксели на CPU | `nova-raster` (текст, иконки, шар — одни байты для обоих рендеров) | GPU, Wayland |
| адаптер | `nova-comp` (бэкенды udev/headless/winit/remote, протоколы, ввод, кадр, IPC) | сеть и диск в главном потоке |
| приложения | `nova-app` (тулкит: окно, рамка через `nova-frame-v1`, `Canvas`, клавиатура, прокрутка, пружины нажатий) + пара «модель / окно» на программу | — |
| протоколы | `nova-ipc`, `nova-voice`, `nova-agent`, `nova-tray`, `nova-media`, `nova-system`, `nova-wifi`, `nova-root`, `nova-pick` — типы, `#[serde(default)]` | — |
| стороны оболочки без Wayland | `nova-voice-shell`, `nova-agent-shell`, `nova-screenshot`, `nova-game` | Wayland |
| Remote Navision | `nova-remote-protocol` (провод: CBOR-кадры, рукопожатие, ввод, плитки окон, блобы), `nova-remote-tiles` (кодек плиток), `nova-remote-link` (QUIC обеих сторон), `nova-remote-feed` (компоновщик ↔ служба), `nova-remoted` + `nova-remote attach` (служба-дверь) — `docs/REMOTE.md` | сеть, GPU, Wayland |

## Внутри `nova-comp`

- Состояние — `NovaState` (`state.rs`): подсистемы с приватными полями и методами;
  карта полей и инварианты — `docs/shell/state.md`.
- `src/` разложен по подсистемам: 28 записей, их держит тест
  `src_stays_laid_out_by_subsystem`. Новый модуль — в каталог подсистемы
  (`windows/`, `chrome/`, `top_bar/`, `pointer/`, `keyboard/`, `agent/`, `session/`,
  `programs/`, `screen/`, `frame/`, …; таблица — `docs/shell/state.md` «Каталоги»).
  `mod.rs` каталога-пространства имён — только `//!` и строки `mod`.
- Узкие порты: модуль получает нужную часть (`&WindowManager`, `&Window` + `Look`,
  `&Settings`, `Handler<S>`), а не `&mut NovaState`. Суженные модули — список `NARROW`
  в тесте `narrow_modules_do_not_see_the_whole_state`.
- Сокет управления: `ipc/handle.rs` (`View`), обработчики подсистем —
  `ipc/handlers/*.rs` (`Handler<S>`); протокол — `nova-ipc`, описание — `docs/shell/socket.md`.
- Чужие программы: `docs/shell/foreign.md`, `docs/FOREIGN-APPS.md`; X11 —
  `xwayland/` и `docs/shell/x11.md`; configure/ack окон — `windows/wm/answer.rs`.

## Путь кадра, damage и планы

Как устроено сейчас — `docs/FRAME-PACING.md` «Как устроено сейчас» (11 шагов), журнал
решений — `docs/frame-pacing/`. Главное для того, кто трогает отрисовку:

1. Кадр рисуется только при уроне и не чаще vblank, по плану `vblank − бюджет`
   (`frame/clock/`). Анимация сообщает о движении (`FrameClock::animate`); ничего не
   движется — цикл спит.
2. Сцена оболочки собирается заново, только если её пометили; окна, обои и стекло
   держатся между кадрами и меняются **по урону** (`render/keep.rs`).
3. Компоновка `Layered` (`render/compose/`): неподвижный низ сцены — один плоский
   слой, сверху отдельными элементами — только движущееся; срез поднимается обратно
   после 12 спокойных кадров. Урон слоя останавливается у непрозрачного над ним.
4. Элементы хрома кэшируются по **стабильному id** (`Painter` в `nova-render`): один id —
   один элемент GPU. Изменение, о котором трекер урона не узнал (только uniform, альфа,
   непрозрачная область), на мониторе не перерисуется — а в скриншоте будет видно.
5. Стекло держит размытие по подписи того, что под ним (`nova-render/src/backdrop/`).
6. Закрытые окна не получают frame callbacks (`frame/occlusion.rs`).
7. Только на мониторе (udev): курсор двигается вне кадров (`backend/udev/cursor_move.rs`,
   поток `nova-cursor`, патч Smithay в `vendor/smithay/`); окна могут уйти на overlay
   plane — прямой scan-out (`backend/udev/scanout/`): `lift.rs` уводит тени хрома под окно,
   `pointer.rs` не пускает окно под указателем на план (на amdgpu курсор пропадает над
   планом). Возраст буфера на мониторе 2–3, в headless всегда 1.

Чем смотреть: `nova-comp --frames DIR` (каждый кадр в PNG), `NOVA_SCENE=compare`
(каждый кадр против собранного заново; `most>8` в логе — баг урона), `scripts/check-hitch`
(цена кадра), `scripts/check-kms` (настоящий DRM на vkms: планы, flip, scan-out через
writeback), `nova-ctl profile`, `scripts/gpu-who` (кто грузит GPU, а не `gpu_busy_percent`).

## Приложения на `nova-app`

`docs/shell/apps.md`. Окно рисует теми же `Prim` и `Canvas`, что хром; рамку рисует
компоновщик или приложение забирает полосу заголовка (`nova-frame-v1`, `Config::strip`).
Кадры — только по frame callback и только пока `App::animating` (образцы:
`nova_app::press`, `slide`, `scroll`). Тяжёлое (диск, декодирование, раскладка большого
текста) — в рабочих потоках, в окно приходит готовое. Окно переживает перезапуск
компоновщика само. Доступность: зоны клика → узлы `nova_app::access` (AT-SPI), по ним
работают `ui_*` агентов и `/check-live`.

## Настройки

`docs/shell/settings.md`. Раздел — три места: модель и действия (`nova-settings/src/<раздел>.rs`
+ строка реестра `sections!`), вид (`nova-shell-ui/src/chrome/settings/<раздел>.rs`, строка
`pages!`), данные и действия на деле (`nova-comp/src/settings_page/<раздел>.rs`). Окно
Настроек — отдельный процесс `nova-settings`, модель ходит по сокету (`settings_model` с
`watch`). Хранилище — `settings.json` (`nova_paths::xdg::settings()`).

## Помощник (System Brain)

`docs/SYSTEM-BRAIN.md`, окно — `docs/BRAIN-UI.md`.
- `nova-agentd` — сессии агентов вне окон, журнал, продолжение после перезапуска,
  Диспетчер и повторяющиеся задачи (`hub/`). Переживает перезапуск оболочки; новый
  бинарник берёт, только когда ни один агент не работает.
- `nova-agent` — CLI как адаптеры (`providers/`: claude, codex, acp), единый поток событий,
  протокол службы; очередь событий с обратным давлением.
- `nova-mcp` — инструменты ОС для агентов (`tools/`); запускается установленный
  релиз (`scripts/nova-mcp`), сборка из checkout — только с `NOVA_DEV_BUILD`.
- `nova-brain` (модель) + `nova-brain-app` (окно). Серверы моделей (свои LLM, профили
  `llm-profiles.json`, ключи в keyring) — `nova-agent::probe`, страница в окне Помощника.
- Агент — второй пользователь машины с полным доступом через инструменты; root — только
  через `nova-sudo` с паролем в окне, где команда видна целиком (`docs/ROOT.md`).

## Установка: как изменение доходит до сеанса

`docs/ROOT.md` этап 3, `docs/UPDATES.md`.
1. PR → метка `train` → пачка поезда проверена → merge в main (`docs/TRAIN.md`).
2. `scripts/promote` на build-node: читает `origin/main` один раз, собирает его в своём
   worktree `~/.local/state/nova/promote` и ставит через `nova-sudo` в `/usr/lib/novaos`
   (релизы, `current`). `~/projects/NovaOS` — рабочая папка владельца, её не трогают и не
   используют для сборок и замеров.
3. `scripts/apply-release` применяет, что можно, без перезапуска и говорит, что ждёт
   перезапуска (`scripts/apply-table`). `scripts/check-releases`: установка не удаляет
   версию, из которой работает сеанс.
4. Перезапуск NovaOS (`restart_novaos`) делает тред-владелец сам, по правилам проекта.
   Сборка из рабочей папки (`novaos-dev`) носит в панели метку «dev».

Другая машина (`docs/INSTALL.md`): каждый пуш в main упаковывает сборку headless
(`scripts/pack-release`) в GitHub Release `latest-main`; `install.sh` (`scripts/get-novaos`)
скачивает его и запускает `scripts/install-system` — осмотр (`scripts/machine-detect`),
пакеты (`scripts/session-packages` + `packages` архива), NVIDIA, `install-base --archive`,
службы `install-*`, вход (greetd, сеанс GDM `session/novaos.desktop` или tty), Chrome и
Claude; `novaos-setup remove` убирает. Проверка — `scripts/check-install`.

## CI

`ci/reference/workflows/ci.yml`: сборка `--all-targets --locked`, clippy `-D warnings`,
`cargo test` затронутых крейтов (`scripts/ci-affected`), `scripts/check-hygiene`,
`scripts/check-releases`, `scripts/check-ci --lint`. `headless.yml`: сценарии на llvmpipe в
контейнере Ubuntu 26.04 (`scripts/ci-container`) против базы `docs/test-baseline/ci/`
(красная проверка в базе — только со ссылкой на issue) и `check-kms` на vkms. `done.yml`:
`scripts/check-done`. Тест-план по областям — `docs/test-plan/`.
