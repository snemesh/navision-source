# Чужие приложения: что NovaOS включает для плавности и почему

Наши приложения на `nova-app` прокручивают как macOS сами (`nova_app::scroll`).
Чужие — Chrome, Electron (Claude Desktop), Telegram (Qt), GTK-программы, foot —
прокручивают своим кодом. Со стороны системы можно сделать две вещи: запустить их
родными клиентами Wayland (тогда кадры идут по нашим frame callback и
`wp_presentation` на частоте монитора, а масштаб ×1.5 точный, без растяжения
Xwayland) и не мешать их собственной плавной прокрутке. Этот документ — что из
этого сделано, что сознательно не сделано и чем это проверено.

Код: таблица — `crates/nova-launch/src/toolkit.rs`, применение — `nova_launch::launch`
(Док, сочетания, `nova-ctl spawn`, автозапуск, `nova-open`); то же окружение
компоновщик отдаёт в окружение сеанса (`nova-comp/src/programs/launch/mod.rs`,
`export_default_env`) для программ, которые запускает D-Bus или systemd
(Telegram — `DBusActivatable`). Проверка — `scripts/check-foreign-scroll`.

## Правило таблицы

Каждая строка — переменная окружения и причина рядом в коде. Значение ставится,
только если у пользователя (в окружении компоновщика) этой переменной нет: своё
пользователя всегда побеждает. Новая настройка для чужих — новая строка таблицы, а
не ветка в запуске (правило 3 `CLAUDE.md`). Флаги командной строки конкретных
программ таблица не дописывает: их задают команды Дока (`nova-comp/src/main.rs`,
`scripts/nova-browser`) — переписывать чужой argv по имени программы хрупко, и
ни один нужный флаг не оказался таким, что его нельзя задать там.

## Что включено

| Переменная | Значение | Кому | Зачем |
|---|---|---|---|
| `XDG_SESSION_TYPE` | `wayland` | всем, кто запущен на нашем сокете | По ней Chromium 140+ и Electron 38+ (`--ozone-platform-hint=auto` по умолчанию), Qt 5.11+/6 и GTK выбирают Wayland. Компоновщик, запущенный не из `nova-session` (с консоли, в проверках), видит `tty` — и Chrome без `--ozone-platform` ищет X-дисплей и не запускается вовсе (замерено). Ставится всегда, когда `WAYLAND_DISPLAY` — наш: приложение на нашем сокете в Wayland-сеансе, откуда бы ни запустили компоновщик. |
| `ELECTRON_OZONE_PLATFORM_HINT` | `auto` | Electron 28–37 | Без неё они идут через Xwayland: нет `wp_presentation`, масштаб ×1.5 растягивается. Electron 38+ сам выбирает Wayland и переменную больше не читает — им она ничего не стоит. |
| `QT_SCALE_FACTOR_ROUNDING_POLICY` | `PassThrough` | Qt | Точный дробный масштаб (PR 321; Telegram без неё округляет 1.5 до 1). |
| `QT_LINUX_ACCESSIBILITY_ALWAYS_ON` | `1` | Qt | Дерево доступности для агентов (`ui_tree`). |
| `ACCESSIBILITY_ENABLED` | `1` | Chrome, Chromium, Electron | Дерево страниц на шине доступности: агент находит кнопку на сайте пользователя по словам (`ui_find`, `ui_act`), а не по картинке. Без него в вечер с LinkedIn (16.11) клики по пересчитанным координатам попадали мимо. Цена — страница держит дерево в актуальном виде на каждом изменении; `ACCESSIBILITY_ENABLED=0` у пользователя выключает. |

## Главный рычаг плавности — системные анимации, и он уже включён

Chromium на Linux решает, анимировать ли прокрутку колесом, по одной системной
настройке: `gfx::Animation::ScrollAnimationsEnabledBySystem()` в
`ui/gfx/animation/animation_linux.cc` возвращает «анимации включены» из `LinuxUi`,
а `LinuxUi` (GTK) читает `gtk-enable-animations`, то есть
`org.gnome.desktop.interface enable-animations`. Electron — тот же Chromium.
Ключ по умолчанию `true`, у пользователя он `true`. Явный `--enable-smooth-scrolling`
NovaOS **не** добавляет: он перебил бы выбор человека, который выключил анимации
(«уменьшить движение»), а при включённых анимациях ничего не меняет.

Замер (headless NovaOS, 60 Гц, один щелчок колеса, кадры = `wl_surface.commit`
после события колеса, из `WAYLAND_DEBUG` приложения):

| Приложение | Кадров на щелчок | Как |
|---|---|---|
| Chrome 156, по умолчанию | 12–13 за ~220 мс | плавная анимация на каждый vblank |
| Chrome 156, `--disable-smooth-scrolling` | 1 | скачок |
| GTK 3.24 (`GtkScrolledWindow` + `GtkTextView`) | 1 | скачок |
| foot 1.25 | 1 (два commit в одну мс) | скачок на `multiplier` строк |

На мониторе 120 Гц Chrome рисует те же ~220 мс анимации кадрами по 8,3 мс:
он рисует по frame callback и `wp_presentation`, и наш компоновщик сообщает ему
период монитора (`presented(…, refresh, …)` в логе).

Если когда-нибудь в NovaOS появится «Уменьшить движение», оно должно писать этот
ключ (`InterfaceSettings` в `nova-comp/src/programs/look/gtk.rs`), а не флаги программ.

## Что сознательно не включено и почему

- **`--enable-smooth-scrolling` для Chrome/Electron** — см. выше: уже включено
  системой и перебило бы выбор человека.
- **«Windows Scrolling Personality» / процентная прокрутка / impulse-анимация
  Chromium** — убраны из Chromium в 2024–2025 (около M133) из-за расхода батареи;
  флага больше нет.
- **`QT_QPA_PLATFORM=wayland;xcb`** — Qt 6 сам выбирает `wayland;xcb` в Wayland-сеансе,
  Qt 5.11+ — `wayland` по `XDG_SESSION_TYPE`. Глобальная переменная отняла бы у
  приложений, которые сами выбирают xcb, когда переменная не задана, их выбор.
- **`QT_QUICK_FLICKABLE_WHEEL_DECELERATION`** — меняет только длину выбега колеса в
  Qt Quick (по умолчанию 15000), плавности не добавляет; Telegram — Qt Widgets.
- **`MOZ_ENABLE_WAYLAND=1`** — Firefox 121+ выбирает Wayland сам, плавная прокрутка в
  нём включена по умолчанию; Firefox на машине нет.
- **`SDL_VIDEODRIVER=wayland,x11`** — SDL2 до 2.0.22 читает строку как одно имя
  драйвера и не запускается; игры идут в игровом режиме (gamescope), где своё.
- **`GDK_BACKEND`** — GTK и так пробует Wayland первым; жёсткое значение ломает
  программы, которым нужен X11.
- **GTK: `gtk-kinetic-scrolling`** — включено по умолчанию, но относится к сенсорному
  экрану (GTK 4) и тачпаду; колесо мыши GTK 3/4 прокручивает скачком, и настройки,
  которая это меняет, нет.
- **foot** — прокручивает строками (`[scrollback] multiplier`, по умолчанию 3),
  попиксельной прокрутки у него нет; NovaOS оставляет его как есть.
- **Telegram** — прокрутка своим кодом (lib_ui); кинетическая через QScroller пока
  экспериментальна и относится к тачпаду; переменной для колеса нет.
- **`chrome-flags.conf` / `electron-flags.conf`** — это обёртки Arch Linux; пакет
  Google Chrome для Ubuntu и Claude Desktop их не читают.

## Колесо по кадрам: компоновщик дотягивает тех, кто прыгает

GTK, foot и Qt Widgets прокручивают щелчок колеса за один кадр, и со стороны их
настроек это не изменить. Поэтому щелчок раскладывает компоновщик
(`nova-comp/src/input/wheel/`): одно событие колеса становится ~18 событиями — по
одному на vblank в течение 150 мс, ease-out (кубическая), как macOS плавно
прокручивает «строку» колеса в `NSScrollView` для приложений, которые сами не
анимируют.

**Как делится щелчок.** Расстояние (`axis`) и счёт щелчков (`axis_value120`) идут
вместе и в одной пропорции, как их шлёт мышь с колесом высокого разрешения:
в каждом кусочке оба, сумма `value120` — ровно 120 на щелчок (целыми шагами,
остаток не теряется). Старые клиенты (`wl_seat` < 8) получают `axis_discrete` 1,
когда накопится 120, — это делает smithay. Xwayland так же копит до 120 и жмёт
кнопку 4/5. Значит, кто считает щелчки (громкость, выбор в списке), по-прежнему
насчитает ровно один.

**Почему не «весь `value120` в первом кадре, остальное — только `axis`».** Так
просили в задаче, но исходники клиентов показывают, что тогда щелчок прокрутится
дважды:

| Клиент | Что берёт из кадра | С `value120=120` + хвост из одних `axis` |
|---|---|---|
| foot (`input.c`) | `value120`, копит и крутит по строке на `120/multiplier`; `axis` — только в кадрах без `value120` | 3 строки сразу + ещё 3 из хвоста |
| GTK 4 (`gdkseat-wayland.c`) | кадр с `value120` — дискретное событие, `axis` в нём игнорируется; кадр без — гладкое событие в пикселях | щелчок + хвост в пикселях |
| GTK 3 (`gdkdevice-wayland.c`) | гладкое событие из `axis`/10; дискретное помечено эмулированным, гладкий виджет его не берёт | работало бы |
| Qt (`qwaylandinputdevice.cpp`) | `angleDelta` из `value120`, а в кадре без него — из `axis`×12 | 120 + ещё ~180 из хвоста |

Деление обоих в одной пропорции все четыре суммируют верно: это обычный поток
hi-res колеса (Logitech MX и подобные шлют 8–16 событий на щелчок).

**Кому не раскладываем** (`input/wheel/rules.rs`, таблица данных):
- приложения, которые анимируют колесо сами: Chromium и браузеры на нём, Electron
  (VS Code, Discord, Slack, Obsidian, Claude…), Firefox и его родня, наши `nova-*`
  (`nova_app::scroll`) — им вторая анимация только добавит задержку;
- X11-окна: Xwayland всё равно превратит щелчок в одно нажатие кнопки, как только
  наберётся 120, — раскладка только опоздала бы;
- полноэкранное окно — игры считают щелчки и ждут их сразу;
- источник не колесо (тачпад, `continuous`) или у события нет `value120` — у них
  своя плавность;
- выключено «Движение» (`settings.motion`, то же, что гасит анимации оболочки).

**Ресурсы.** Будит цикл только тикер `wheel` (`tick/table.rs`), и только пока у
раскладки что-то осталось: `At(next_vblank)`, как у голоса. Сцену компоновщика
он не помечает — меняются только кадры приложения, а они идут как content-only.
`FrameClock::animate` не используется намеренно: он перерисовывал бы сцену на
каждом vblank, хотя на экране двигается только содержимое окна. В покое — ничего.

**Края.** Указатель ушёл с поверхности посреди раскладки — остаток уходит ей
сразу, до движения (`wheel_before_motion`). Фокус сменился сам (окно закрылось,
захват) — остаток выбрасывается, чтобы не прокрутить чужое. Новый щелчок во время
раскладки складывается с остатком и запускает кривую заново.

**Что рассматривали и отклонили.**
- *Только `axis`, без `value120`.* foot и GTK 4 перешли бы на гладкий путь, но
  Qt, игры и всё, что считает щелчки, потеряли бы их.
- *Слать хвост как `source=continuous`.* GTK 3 сочтёт это тачпадом и включит свой
  кинетический выбег после `axis_stop`; foot всё равно удвоит.
- *Опыт других компоновщиков.* KWin, Mutter, wlroots/Sway, Hyprland, niri колесо
  не раскладывают: плавность — забота тулкита (KDE Frameworks и Qt Quick
  анимируют сами, GTK — нет; запросы в GTK про плавное колесо открыты).
  NovaOS делает это на своей стороне, как macOS, где плавность «строки» обеспечивает
  система, а не приложение.
- *Узнавать Chromium по процессу* (`/proc/<pid>/exe`) вместо таблицы app id —
  надёжнее для любых Electron-приложений, но это чтение диска на каждый новый
  клиент; оставлено следующим шагом, если таблица окажется неполной.

Замер (headless, 60 Гц, `scripts/check-foreign-scroll`, один щелчок):

| Приложение | Событий колеса | Кадров | Сумма |
|---|---|---|---|
| GTK 3.24 | 9, по одному на vblank | 9 за ~130 мс (было 1) | `axis` 15, `axis_discrete` 1 |
| foot 1.25 | 9 | 3 строки в трёх кадрах: 15, 48, 131 мс (было 3 строки разом) | `value120` −120 |
| Chrome 156 | 1 (не раскладывается) | 13 своих | `value120` 120 |

## Источники

- Chromium, `ui/gfx/animation/animation_linux.cc` — анимации прокрутки по системной
  настройке: <https://chromium.googlesource.com/chromium/src/+/HEAD/ui/gfx/animation/animation_linux.cc>
- Chromium Ozone, `--ozone-platform-hint`: <https://chromium.googlesource.com/chromium/src/+/HEAD/docs/ozone_overview.md>;
  `auto` по умолчанию с Chrome 140: <https://www.phoronix.com/news/Chrome-Auto-Ozone-Platform>,
  <https://www.omgubuntu.co.uk/2025/08/chrome-140-wayland-auto-detection-linux>
- Удаление Windows Scrolling Personality: <https://windowsreport.com/chrome-is-ditching-microsofts-scrolling-improvements-due-to-battery-performance-issues/>,
  <https://forum.vivaldi.net/topic/106460/chrome-flags-windows-scrolling-personality-gone>
- Electron 38: `ELECTRON_OZONE_PLATFORM_HINT` убран, `--ozone-platform=auto` по умолчанию:
  <https://electronjs.org/blog/electron-38-0>
- Qt, выбор платформы и `QT_QPA_PLATFORM`: <https://doc.qt.io/qt-6/qpa.html>; выбор по
  `XDG_SESSION_TYPE` с Qt 5.11: <https://blog.martin-graesslin.com/blog/2018/03/>
- Qt Quick Flickable, `QT_QUICK_FLICKABLE_WHEEL_DECELERATION`:
  <https://codebrowser.dev/qt6/qtdeclarative/src/quick/items/qquickflickable.cpp.html>
- GTK 4, `kinetic-scrolling` только для сенсорного ввода:
  <https://docs.gtk.org/gtk4/property.ScrolledWindow.kinetic-scrolling.html>;
  ступенчатое колесо в GTK 4: <https://discourse.gnome.org/t/better-support-for-an-inertia-wheel-mouse-smooth-scroll/34007>
- foot, `[scrollback] multiplier`: `man foot.ini`; как foot читает `axis` и
  `axis_value120`: <https://codeberg.org/dnkl/foot/src/branch/master/input.c>
- GTK 3 и GTK 4, разбор кадра колеса: <https://gitlab.gnome.org/GNOME/gtk/-/blob/gtk-3-24/gdk/wayland/gdkdevice-wayland.c>,
  <https://gitlab.gnome.org/GNOME/gtk/-/blob/main/gdk/wayland/gdkseat-wayland.c>
- Qt Wayland, `FrameData::angleDelta`: <https://github.com/qt/qtwayland/blob/6.8/src/client/qwaylandinputdevice.cpp>
- `wl_pointer.axis_value120`: <https://wayland.app/protocols/wayland#wl_pointer:event:axis_value120>
