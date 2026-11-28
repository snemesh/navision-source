# Установка NovaOS на другую машину

NovaOS ставится на **Ubuntu 26.04 (x86_64)** одной командой, а на **Ubuntu 24.04 и 22.04** —
сборкой из исходников (`install-system --build`, таблица ниже): Ubuntu Server
(как build-node) или Ubuntu Desktop. Установщик сам смотрит машину, ставит
недостающие пакеты, релиз, службы и вход, а человеку остаётся войти и ввести
свои аккаунты и ключи.

## Одна команда

```sh
curl -fsSL https://github.com/snemesh/navision/releases/download/latest-main/install.sh | sh
```

Исходники доступны в [snemesh/navision-source](https://github.com/snemesh/navision-source) по [FSL-1.1-ALv2](LICENSING.md). Публичные релизы и установщик находятся в [snemesh/navision](https://github.com/snemesh/navision/releases).
 
Команда спросит пароль `sudo` и в конце скажет, что делать дальше: обычно
перезагрузиться и войти. Повторный запуск той же команды обновляет NovaOS.

Машина без интернета: скачайте `novaos-x86_64.tar.gz` и `install.sh` со страницы
релиза `latest-main` на другой машине, перенесите их и запустите
`sh install.sh --file novaos-x86_64.tar.gz` (пакеты Ubuntu всё равно ставятся
через apt).

## Выкладка для всех

Открытый [snemesh/navision](https://github.com/snemesh/navision) обновляется одной
командой из клона NovaOS, и только по просьбе человека (CI сам туда ничего не кладёт):

```sh
scripts/publish-public              # сборки: релизы latest-main и remote-navision-latest
scripts/publish-public --site       # и сайт (site/, public/README.md и LICENSE)
scripts/publish-public --dry-run    # всё проверить и показать, ничего не отправляя
scripts/publish-public --only ubuntu --expect SHA   # только Navision для Ubuntu и только с проверенного commit (Mac не трогается)
```

Нужны `gh` с правом записи в оба репозитория и `7z` (`sudo apt install 7zip`: dmg
читается изнутри). Перед отправкой команда:

1. **Берёт только прошедшее CI на main.** Сборки — из релизов `latest-main`
   (`headless.yml`) и `remote-navision-latest` (`remote.yml`) этого репозитория, сайт —
   `git archive` коммита `latest-main`, а не рабочая папка. Коммит релиза должен быть в
   main, а `ci.yml` и собравший его workflow — зелёными на нём на push в main; иначе отказ.
2. **Скачивает и сверяет** суммы, архив должен быть собран из того же коммита;
   в `install.sh` все ссылки ведут на navision, и он не предлагает собрать из исходников
   (`PUBLIC=1`: в navision лежат только сборки, исходники — в navision-source).
3. **Проверяет всё, что уйдёт** — `scripts/check-public`: каждый файл архива (скрипты,
   конфиги, `design/`, `packages`), dmg изнутри, строки в программах, тексты релизов и
   сайт. Ищет адреса локальной сети (`192.168.*`, `10.*`, `172.16–31.*`), имена машин,
   домашние папки (`/home/<кто-то>`, `/Users/<кто-то>`), имена и почты людей, ключи и
   токены, закрытые репозитории (`demo/<не navision>`), личные папки настроек
   (`~/.config/Claude`, `~/.claude`, `~/.ssh` с чужим домом), отладочные секции с путями
   сборки, владельца файлов архива. Любая находка — отказ: ничего не отправлено.
4. **Показывает сводку** — что, из какого коммита main, дата, размер, файлы, что
   публично сейчас — и спрашивает «Выложить это публично? [y/N]». `--yes` — без вопроса
   (сводка всё равно печатается); без терминала и без `--yes` — отказ.

То, что уже публично на том же коммите, не выкладывается заново (`--force` — выложить).
Большие файлы уходят частями в ветку `drop` navision, её workflow `Publish builds` собирает
их, сверяет суммы, кладёт в релизы и удаляет ветку. Команда ждёт, пока закончится прошлая
выкладка (второй `drop` во время первой пропал бы вместе с её веткой), потом ждёт свой прогон,
сверяет, что релиз теперь на нужном коммите, и снимает-возвращает публикацию релиза: иначе
GitHub так и показывал бы дату первой выкладки (1 ноября у сборки 24-го).

Лицензии едут внутри сборок: `scripts/third-party-licenses` кладёт `LICENSE` NovaOS и
`THIRD-PARTY-LICENSES.txt` (каждый крейт программ, его лицензия и тексты уведомлений, foot)
в `licenses/` архива (`scripts/pack-release`) и в `Contents/Resources/licenses` приложения
для Mac (`scripts/remote-mac-app`): MIT, Apache и BSD требуют уведомление в каждой копии.
Mac-сборка CI не называет машину, на которой собрана: домашняя папка в путях исходников
подменяется на `/Users/runner`, карта отладки срезается, и `remote.yml` проверяет
приложение `scripts/check-public` до того, как оно станет релизом.

`scripts/check-public` можно гонять и без выкладки: `scripts/check-public FILE|DIR|*.tar.gz|*.dmg…`
читает артефакты, `scripts/check-public --tree` — то, что выкладка берёт из этого клона
(`scripts/`, `session/`, `design/`, `site/`, `public/` и код крейтов без тестов и
комментариев). `--tree` идёт в `scripts/check-hygiene` на каждой пачке поезда, поэтому личное
останавливается ещё в PR, а не в день выкладки. Короткие строки компилятор вшивает в код
программы, и в её строках их не видно — их ловит как раз `--tree` по исходникам.

Исходники открыты целиком, с тестами, комментариями, доками и фикстурами, и для них есть
своя проверка: `scripts/check-public --source` читает каждый файл клона и ищет то, что
выглядит как ключ, токен, закрытый ключ или пароль (`scripts/secret_shapes.py`: известные
префиксы сервисов, заголовок `PRIVATE KEY`, пароль в адресе, `Authorization`, случайное
значение под именем `token`/`secret`/`password`/`api_key`). Придуманный ключ от настоящего
на вид не отличить, поэтому целиком не пишут никакой: свои ключи каждый подставляет сам, а
тест, которому нужен образец для фильтра, собирает его из частей
(`format!("ghp_{}", "0123…")`, `concat!("AKIA", "QWERTZ…")`), так что в тексте файла целой
строки нет. Проверка идёт в `scripts/check-hygiene` (`hygiene.d/secret_literals.py`) на
каждой пачке и называет место и правило, но не само значение.

Что публично нарочно, — строка в `scripts/public-allow` с причиной (`правило  путь  текст  # почему`).
Имена людей правило ищет по хешам слов (`scripts/public_audit.py`, `PERSONAL`): сам
сканер уходит в релиз, и список имён в нём был бы тем, что он прячет; строку для нового
имени печатает `scripts/check-public --hash СЛОВО`. Снимки сайта (`site/shots/`) текстом не
читаются — их смотрят глазами.

## Что делает установщик

`install.sh` — это `scripts/get-novaos`. Он скачивает архив последнего main,
сверяет сумму и запускает от root `scripts/install-system` из архива:

1. **Осмотр** (`scripts/machine-detect`, без root, ничего не меняет): версия
   Ubuntu, видеокарты и их драйверы (на каком мониторе), `nvidia-drm.modeset`,
   Secure Boot, экран входа (GDM, SDDM, LightDM или нет), кто ведёт сеть
   (networkd или NetworkManager), Wi‑Fi, Bluetooth, звук, счётчик энергии
   процессора, диски SATA. Посмотреть заранее: `scripts/install-system detect`.
2. **Пакеты**: то, что запускает сеанс (`scripts/session-packages`: PipeWire,
   Xwayland, порталы, связка ключей, bubblewrap, bluez, шрифты Inter и JetBrains
   Mono…), и библиотеки программ релиза — их список CI пишет в каждый архив
   (`packages`). Уже стоящие не трогаются; что поставлено, записано в
   `/var/lib/novaos/install.env`.
3. **Видеокарта** — `scripts/install-gpu` (его же запускает «Починить», см. ниже):
   каждый шаг сначала смотрит и меняет только недостающее.
   - NVIDIA без драйвера NVIDIA (nouveau, прошивочный, никакого) — `ubuntu-drivers
     install`; пакет есть, а модуля для этого ядра нет (DKMS не собрал его после
     обновления ядра) — `dkms autoinstall`; Secure Boot и сборка DKMS — напоминание
     подтвердить ключ (MOK) при перезагрузке.
   - Драйвер старше 560.35.03 (GBM — с 495, explicit sync — с 555, fence в KMS — с
     560.35.03) — более новый, если `ubuntu-drivers list` его знает, иначе — сказать.
   - `nvidia-drm.modeset=1` — `/etc/modprobe.d/nova-nvidia-drm.conf`.
   - `libnvidia-egl-wayland1`: без неё программы под Wayland на драйвере NVIDIA рисуют
     процессором, даже когда компоновщик на карте.
   - Сон: `nvidia-suspend`, `nvidia-resume`, `nvidia-hibernate` включены и
     `NVreg_PreserveVideoMemoryAllocations=1` (`/etc/modprobe.d/nova-nvidia-sleep.conf`,
     копия видеопамяти в `/var`: `/tmp` часто маленький tmpfs), иначе после сна окна
     теряют изображение.
   - Intel и AMD: `libgl1-mesa-dri`, `libegl-mesa0`, `libgbm1` (без них EGL и GBM не
     заводятся).
   - `nomodeset` в параметрах ядра — убрать из `/etc/default/grub` (копия рядом,
     `.nova-backup`) и `update-grub`; задан в другом месте — сказать, где убрать руками.

   Последняя строка — `reboot=yes|no`, строки с «!» — что не вышло и что сделать руками.
   `--no-gpu-driver` оставляет карту NVIDIA на её драйвере. Пакеты Ubuntu 26.04
   (`nvidia-driver-580`) сами ставят modeset, сохранение видеопамяти, службы сна и
   `libnvidia-egl-wayland1` (`libnvidia-egl-gbm1` с ним конфликтует: GBM в драйвере);
   шаги нужны для старых веток, установки `.run` и ручных правок.
4. **Релиз**: `scripts/install-base --archive` кладёт его в
   `/usr/lib/novaos/releases/<commit>` (root, только чтение), `current` и
   `/usr/local/bin/novaos` — так же, как `scripts/promote` на build-node
   (`docs/ROOT.md`, этап 3): откат, запасная сборка, «Перезапустить NovaOS».
   `sudo novaos-setup` — этот же установщик из установленной версии.
5. **Службы root**, каждая своим `scripts/install-*`: брокер root для агентов
   (`install-root`), Wi‑Fi пункта управления (`install-wifi`, только под networkd),
   SMART дисков SATA (`install-disks`), ватты в пункте управления
   (`install-power`, если есть RAPL).
6. **Вход** (`--login`, по умолчанию выбирается сам):
   - нет экрана входа (Ubuntu Server) — `greeter`: экран входа NovaOS на tty1
     (`install-greeter`, greetd) и связка ключей, открываемая паролем входа
     (`install-keyring`); появится после перезагрузки;
   - есть GDM, SDDM или LightDM (Ubuntu Desktop) — `session`: NovaOS в списке их
     сеансов (`/usr/share/wayland-sessions/novaos.desktop`; в GDM — шестерёнка под
     полем пароля). Экран входа остаётся их;
   - `tty` — текстовый вход на tty1 запускает NovaOS (`install-novaos --autostart`).
   - `remote` — на мониторе ничего: NovaOS только для Remote Navision на Mac
     (`docs/REMOTE.md`). Стол поднимает `nova-remote attach` при подключении;
     пользователю включается `loginctl enable-linger`, иначе его службы (D-Bus,
     PipeWire) гаснут вместе с SSH-входом, из которого стол запущен.
7. **Программы**, которых нет в Ubuntu (`--no-extras` — без них): Google Chrome,
   Claude Desktop (`install-claude-desktop`, пакет Anthropic), Claude Code
   (официальный установщик, пользователю в `~/.local/bin`) и инструменты NovaOS в
   нём (`install-mcp`).

## Что остаётся человеку

Только своё, в пакете этого нет и быть не должно. При первом входе NovaOS сама
открывает Настройки → Аккаунты с приветствием: у каждого пункта видно, готов ли
он, и кнопка, которая его делает. «Позже» закрывает окно до следующего входа,
«Готово» — насовсем; сам раздел всегда в Настройках.

- **Claude Code**: в Терминале `claude` — вход в аккаунт Anthropic. Помощник и
  агенты работают через него.
- **Claude Desktop**: вход при первом запуске.
- **Свои серверы моделей** (локальная LLM): Помощник → Серверы моделей, адрес и
  ключ. Ключи живут в связке ключей пользователя.
- **Диктовка**: Настройки → Голос, ключ Soniox или OpenAI.
- **Wi‑Fi, Bluetooth**: пункт управления в верхней панели.

## Будет ли работать как на build-node

Почти всё определяется само: мониторы, их режимы и масштаб, звук, Bluetooth,
диски. От машины зависит:

| | Что будет |
|---|---|
| AMD, Intel | Mesa, работает сразу |
| NVIDIA | нужен проприетарный драйвер с `modeset=1` и GBM (`libnvidia-egl-gbm1`); установщик ставит драйвер сам (`ubuntu-drivers`: GTX 9xx/10xx — только ветка 580, не `-open`; на 26.04 к ней есть готовые подписанные модули ядра, MOK не нужен). Явная синхронизация (linux-drm-syncobj), без которой окна на NVIDIA показывают недорисованные кадры, есть и проверена на AMD (`scripts/check-explicit-sync`), но на настоящей NVIDIA NovaOS ещё не проверяли — возможны ошибки плоскостей и курсора; `NOVA_EXPLICIT_SYNC=0` выключает её |
| Карта без своего драйвера (не перезагрузились после установки, модуль не загрузился) | монитор ведёт `simpledrm`, рисует процессор (llvmpipe): всё работает, но медленно, стекло без размытия. На чём рисует NovaOS — в начале `~/.local/state/nova/nova-comp.log`, строка `gpu: drawing with` (и предупреждение `gpu:`); у NVIDIA до RTX 20 под nouveau то же предупреждение — нужен драйвер NVIDIA (GTX 10xx — `nvidia-driver-580`). Всё это разом и с причинами — Настройки → «Отчёт о системе» или `nova-report` в консоли (`docs/REPORT.md`) |
| Две видеокарты (ноутбук) | рисует та, к которой подключён монитор; переключение между ними не настраивается (#1626). Программы на NVIDIA — через PRIME (`prime-run`, `__NV_PRIME_RENDER_OFFLOAD=1`). Если встроенная рисует, а у NVIDIA нет драйвера (`prime-select intel`), проверка при входе молчит — это только пункт «Отчёта о системе» |
| Без GPU, виртуальная машина | только с virtio-gpu (virgl) или своим DRM; без `/dev/dri` NovaOS на монитор не выйдет |
| Wi‑Fi под NetworkManager (Ubuntu Desktop) | пункт управления NovaOS сетями пока не управляет: `nmcli` или Помощник |
| Secure Boot и драйвер NVIDIA | при перезагрузке подтвердить ключ драйвера (MOK) |
| Ubuntu 24.04 | готовый архив собран под 26.04, поэтому только сборка из исходников: `install-system --build` или «Развернуть» в Remote Navision (`docs/REMOTE.md`). Весь workspace собирается и проходит тесты на 24.04 в CI (`ci.yml`); терминал — системный foot (fcft 3.1 старше нужной 3.3). Клетке агентов нужен bubblewrap 0.10+, а здесь 0.9: установщик собирает свой (`vendor/bubblewrap`, `scripts/build-bwrap`) в `/usr/local/libexec/nova-bwrap` и даёт ему профиль AppArmor на user namespaces (`scripts/install-bwrap`) |
| Ubuntu 22.04 | так же, только сборка из исходников. Собирается весь workspace (FFmpeg 4.4: запись экрана берёт старый вид раскладки каналов, `crates/nova-recd/build.rs`); проверено установкой с `--login remote` в контейнере 22.04. Bubblewrap 0.6 тоже заменяется своим, как на 24.04 (профиль AppArmor здесь не нужен) |
| Другая Ubuntu, не x86_64 | архив собран под 26.04 x86_64; `--any-os` пускает, но библиотеки могут не найтись — тогда только сборка из исходников |

Только для build-node и в установку не входят: `claude-remote@.service` (Remote
Control), `install-uinput` (синтетическая мышь живых проверок), игровой режим —
его можно поставить отдельно: `sudo /usr/lib/novaos/current/scripts/install-game-mode`.

## Обновить, откатить, убрать

```sh
curl -fsSL https://github.com/snemesh/navision/releases/download/latest-main/install.sh | sh   # обновить
sudo /usr/lib/novaos/current/scripts/install-base --rollback                 # прежняя версия
sudo novaos-setup remove              # убрать NovaOS: релиз, службы, вход
sudo novaos-setup remove --packages   # и пакеты, которые поставил установщик
```

`remove` запускают с текстовой консоли (Ctrl+Alt+F2), не из NovaOS. Настройки и
данные пользователя (`~/.config/nova`, `~/.local/state/nova`, `~/.local/share/nova`)
остаются. Состояние root в `/var/lib/novaos` уходит целиком, вместе с ключом компьютера
и реестром телефонов, — и служба телефона (`nova-phone-authd`) убирается с ним (#2504).

## Из исходников

Тот же установщик собирает сам, без релиза CI:

```sh
git clone https://github.com/snemesh/navision-source NovaOS && sudo NovaOS/scripts/install-system --build
```

Он ставит пакеты сборки (`scripts/ci-packages`), Rust той версии, что в CI
(`RUST_TOOLCHAIN` в `ci/reference/workflows/ci.yml`, через rustup пользователю), собирает
workspace, модуль GTK и foot (`scripts/build-foot`; первая сборка — от получаса до
часа) и дальше идёт так же, как с архивом. Ставится только чистый клон с HEAD на
`origin/main` (`install-base`).

Чтобы менять NovaOS под себя, установленную версию не трогают, а работают в
рабочей папке, как на build-node:

- `scripts/install-novaos` — команда `novaos-dev`: сеанс прямо из рабочей папки,
  с меткой «dev» в верхней панели;
- своё влитое в свой `origin/main` ставит `scripts/promote` (`docs/ROOT.md`);
- правила кода — `CLAUDE.md`, устройство — `ARCHITECTURE.md`, навык
  `.claude/skills/novaos-dev`.

## Как устроен релиз

Каждый пуш в main собирает release-сборку в контейнере Ubuntu 26.04
(`ci/reference/workflows/headless.yml`, `scripts/ci-container`), `scripts/pack-release`
упаковывает её, а задача `release` того же workflow кладёт в GitHub Release
`latest-main` три файла:

- `novaos-x86_64.tar.gz` — папка `novaos-<commit>/`: `scripts/`, `session/`,
  `design/` из commit, все программы workspace в `target/release/`, `RELEASE`,
  `SHA256SUMS` и `packages` (пакеты библиотек, найденные `ldd` и `dpkg -S`);
- `novaos-x86_64.tar.gz.sha256`;
- `install.sh` (`scripts/get-novaos`).

Релиз собран без LTO и с 16 единицами кодогенерации (как headless-сценарии CI):
чуть медленнее сборки `promote`, на глаз не заметно. Архив проверяется по сумме из
того же релиза — это защита от порчи при скачивании, а не подпись: доверие к нему —
доверие к GitHub и к доступу в репозиторий. `install-base --archive` всё равно
распаковывает только файлы и папки на местах релиза и сверяет каждую программу с
`SHA256SUMS`.

## Проверка видеокарты при входе

Драйвер ломается и после установки: обновление ядра без собранного модуля NVIDIA,
новая карта, `nomodeset`. Поэтому один раз за сеанс на мониторе (не в headless, не во
вложенном и не в «Стенде») компоновщик запускает в своём потоке `nova-report
--gpu-check --json --driver … --renderer …` — те же правила, что у «Отчёта о системе»
(`crates/nova-report/src/fix.rs`), только части «Система», «Оборудование» и
«Графика». Если есть то, что чинит `install-gpu`, справа вверху появляется баннер
«Видеокарта — <что не так>», под ним — что будет сделано:

- щелчок — «Починить»: `nova-sudo …/scripts/install-gpu` (окно пароля показывает
  команду); баннер пересказывает строки, пока идёт работа (apt и DKMS — минуты, их
  никто не обрывает), потом — «готово» (перезагрузка, ключ MOK) или «не получилось»;
  весь вывод — `~/.local/state/nova/gpu-fix.log`;
- крестик — «Не сейчас»: ключ проблемы (`nvidia-driver+sleep`) запоминается в
  `~/.local/state/nova/gpu-check.json`, и при следующих входах баннер молчит, пока
  проблема не изменится.

После проверки ничего не работает и не тикает. В виртуальной машине и там, где всё в
порядке, баннера нет. Без экрана: `nova-report --gpu-check` пишет то же словами, а
`sudo /usr/lib/novaos/current/scripts/install-gpu` чинит. Проверка в копии —
`scripts/check-gpu-notice` с заглушками `NOVA_GPU_CHECK`/`NOVA_GPU_FIX` (только для
проверок; без `NOVA_GPU_FIX` «Починить» ничего не запускает, до настоящего
`nova-sudo` копия не доходит).

## Проверка

- `scripts/check-install` (в CI, без root): осмотр машины на подставных `/sys` и
  `/etc` (сервер с AMD, рабочая станция с GDM и NVIDIA, машина без GPU), установка
  архива в `--dry-run` и отказ от испорченного (чужая сумма, лишняя программа,
  ссылка, путь вне релиза, другой commit, нет компоновщика), запись сеанса для GDM;
  `install-gpu --dry-run` на подставных машинах (nouveau, старый драйвер, нет EGL для
  Wayland и сна, `nomodeset` в GRUB, Mesa на AMD, машина в порядке).
- Целиком — на чистой Ubuntu 26.04 в контейнере с systemd (`/sbin/init`,
  `--privileged`, cgroup v2 в `/sys/fs/cgroup`) и пользователем с `sudo`:
  `sh install.sh --file novaos-x86_64.tar.gz` с архивом из `scripts/pack-release`;
  затем компоновщик установленной версии headless (`nova-comp --backend headless
  --screenshot`) на одних пакетах установщика; то же с подставным GDM
  (`display-manager.service` → `gdm3.service`) — запись сеанса вместо экрана входа;
  `sudo NovaOS/scripts/install-system --build` в клоне; `sudo novaos-setup remove
  --packages`.
