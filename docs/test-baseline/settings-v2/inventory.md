# Опись Настроек

Снята `scripts/check-settings-inventory --record` на headless NovaOS. Раздел — ключ раздела
(`settings_model`), элемент — роль и подпись из `nova-ctl hits`, действие — что он делает
(`SettingsAction`, как его видит компоновщик). Данные разделов из исходников — внизу.

## Настройки

### appearance

Поля модели: `theme`, `accent`, `sliding`, `app_look`, `glass`, `desk_look`, `solid`.

| Элемент | Роль | Действие |
|---|---|---|
| Растворение | radio button | `Settings(Appearance(DeskLook(3)))` |
| Обзор | radio button | `Settings(Appearance(DeskLook(2)))` |
| Глубина | radio button | `Settings(Appearance(DeskLook(1)))` |
| Сдвиг | radio button | `Settings(Appearance(DeskLook(0)))` |
| Размытие | slider | `Slide(Blur, RectF { x: 623.0, y: 460.0, w: 331.0, h: 22.0 })` |
| Прозрачность | slider | `Slide(Transparency, RectF { x: 264.0, y: 460.0, w: 331.0, h: 22.0 })` |
| Уменьшить прозрачность (выкл) | toggle button | `Toggle(Solid)` |
| Оформлять другие приложения (вкл) | toggle button | `Toggle(AppLook)` |
| Акцент 6 | radio button | `Settings(Appearance(Accent(5)))` |
| Акцент 5 | radio button | `Settings(Appearance(Accent(4)))` |
| Акцент 4 | radio button | `Settings(Appearance(Accent(3)))` |
| Акцент 3 | radio button | `Settings(Appearance(Accent(2)))` |
| Акцент 2 | radio button | `Settings(Appearance(Accent(1)))` |
| Акцент 1 | radio button | `Settings(Appearance(Accent(0)))` |
| Тёмная | radio button | `Settings(Appearance(Theme(2)))` |
| Светлая | radio button | `Settings(Appearance(Theme(1)))` |
| Системная | radio button | `Settings(Appearance(Theme(0)))` |
| Поиск | entry | `SettingsNav(Search(0))` |

### wallpaper

Поля модели: `wallpaper`, `motion`, `dust`, `screen`.

| Элемент | Роль | Действие |
|---|---|---|
| Звёздная пыль (выкл) | toggle button | `Toggle(Dust)` |
| Движение (выкл) | toggle button | `Toggle(Motion)` |
| Обои 5 | radio button | `Settings(Wallpaper(Pick(4)))` |
| Обои 4 | radio button | `Settings(Wallpaper(Pick(3)))` |
| Обои 3 | radio button | `Settings(Wallpaper(Pick(2)))` |
| Обои 2 | radio button | `Settings(Wallpaper(Pick(1)))` |
| Обои 1 | radio button | `Settings(Wallpaper(Pick(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### dock

Поля модели: `dock`, `bar`, `music_bar`, `autotile`, `claude_shared_sessions`, `magnify`, `magnify_size`.

| Элемент | Роль | Действие |
|---|---|---|
| Общие диалоги (вкл) | toggle button | `Toggle(ClaudeSharedSessions)` |
| Тайлинг для новых окон (выкл) | toggle button | `Toggle(Autotile)` |
| Управление музыкой (вкл) | toggle button | `Toggle(MusicBar)` |
| Минимальная | radio button | `Settings(Dock(Bar(1)))` |
| Полная | radio button | `Settings(Dock(Bar(0)))` |
| Размер увеличения | slider | `Slide(DockMagnify, RectF { x: 714.0, y: 189.0, w: 240.0, h: 22.0 })` |
| Увеличение (вкл) | toggle button | `Toggle(DockMagnify)` |
| Выкл. | radio button | `Settings(Dock(Dock(2)))` |
| Автоскрытие | radio button | `Settings(Dock(Dock(1)))` |
| Всегда | radio button | `Settings(Dock(Dock(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### mouse

Поля модели: `natural_scroll`, `pointer_speed`, `scroll_speed`, `acceleration`, `tap_to_click`, `two_finger_click`, `typing_rests_trackpad`.

| Элемент | Роль | Действие |
|---|---|---|
| Трекпад молчит при наборе (вкл) | toggle button | `Toggle(TypingRestsTrackpad)` |
| Правый клик двумя пальцами (вкл) | toggle button | `Toggle(TwoFingerClick)` |
| Касание как нажатие (выкл) | toggle button | `Toggle(TapToClick)` |
| Естественная прокрутка (выкл) | toggle button | `Toggle(NaturalScroll)` |
| Скорость прокрутки | slider | `Slide(ScrollSpeed, RectF { x: 714.0, y: 225.0, w: 240.0, h: 22.0 })` |
| Ускорение указателя (вкл) | toggle button | `Toggle(PointerAcceleration)` |
| Скорость указателя | slider | `Slide(PointerSpeed, RectF { x: 714.0, y: 77.0, w: 240.0, h: 22.0 })` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### wifi

Поля модели: `wifi`, `list`.

| Элемент | Роль | Действие |
|---|---|---|
| Скрытая сеть: Подключить… | button | `JoinHidden` |
| Кафе Север: Подключить | list item | `JoinNetwork("Кафе Север")` |
| Гость: Подключить | list item | `JoinNetwork("Гость")` |
| Дом‑5G: Подключить | list item | `JoinNetwork("Дом‑5G")` |
| Обновить | button | `System(WifiScan(true))` |
| Мои сети · 2 | radio button | `Settings(Wifi(List(1)))` |
| Поблизости · 4 | radio button | `Settings(Wifi(List(0)))` |
| Wi‑Fi (вкл) | toggle button | `System(Wifi(false))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### bluetooth

Поля модели: `bluetooth`.

| Элемент | Роль | Действие |
|---|---|---|
| Колонка JBL: Подключить | button | `System(Pair { address: "00:00:00:00:00:0C" })` |
| AirPods: Подключить | button | `System(Pair { address: "00:00:00:00:00:0B" })` |
| Magic Keyboard: Подключить | button | `System(Pair { address: "00:00:00:00:00:0A" })` |
| Мышь MX: Забыть | button | `System(Forget { address: "00:00:00:00:00:03" })` |
| Мышь MX: Отключить | button | `System(Device { address: "00:00:00:00:00:03", connect: false })` |
| Клавиатура K3: Забыть | button | `System(Forget { address: "00:00:00:00:00:02" })` |
| Клавиатура K3: Отключить | button | `System(Device { address: "00:00:00:00:00:02", connect: false })` |
| Наушники Sails: Забыть | button | `System(Forget { address: "00:00:00:00:00:01" })` |
| Наушники Sails: Отключить | button | `System(Device { address: "00:00:00:00:00:01", connect: false })` |
| Bluetooth (вкл) | toggle button | `System(Bluetooth(false))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### keyboard

Поля модели: `layouts`, `active_layout`, `switches`, `switch`, `langs`, `mac_layout`, `iso_swap`, `auto_layout`, `double_shift`.

| Элемент | Роль | Действие |
|---|---|---|
| Поменять § и ` (выкл) | toggle button | `Toggle(IsoSwap)` |
| Как в macOS (выкл) | toggle button | `Toggle(MacLayout)` |
| Двойной левый Shift (вкл) | toggle button | `Toggle(DoubleShift)` |
| Исправлять раскладку (вкл) | toggle button | `Toggle(AutoLayout)` |
| Super + Пробел | radio button | `Settings(Keyboard(Switch(3)))` |
| Ctrl + Пробел | radio button | `Settings(Keyboard(Switch(2)))` |
| Ctrl + Shift | radio button | `Settings(Keyboard(Switch(1)))` |
| Alt + Shift | radio button | `Settings(Keyboard(Switch(0)))` |
| Русский | radio button | `Settings(Keyboard(Layout(1)))` |
| English | radio button | `Settings(Keyboard(Layout(0)))` |
| Français | toggle button | `Settings(Keyboard(Lang(4)))` |
| Deutsch | toggle button | `Settings(Keyboard(Lang(3)))` |
| Українська | toggle button | `Settings(Keyboard(Lang(2)))` |
| Русский | toggle button | `Settings(Keyboard(Lang(1)))` |
| English | toggle button | `Settings(Keyboard(Lang(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### shortcuts

Поля модели: `shortcuts`.

| Элемент | Роль | Действие |
|---|---|---|
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### assistant

Поля модели: `assistant`, `assistants`, `roles`, `role_menu`, `autonomy`, `follow`, `lang`, `full_access`, `notices`, `guard`, `limit_resume`, `servers`, `testing`.

| Элемент | Роль | Действие |
|---|---|---|
| Задачи голоса — усилие: По умолчанию | button | `Settings(Assistant(RoleMenu(3, Effort)))` |
| Задачи голоса — модель: По умолчанию | button | `Settings(Assistant(RoleMenu(3, Model)))` |
| Диспетчер — усилие: Как у голоса | button | `Settings(Assistant(RoleMenu(2, Effort)))` |
| Диспетчер — модель: Как у голоса | button | `Settings(Assistant(RoleMenu(2, Model)))` |
| Голос — усилие: По умолчанию | button | `Settings(Assistant(RoleMenu(1, Effort)))` |
| Голос — модель: Быстрая | button | `Settings(Assistant(RoleMenu(1, Model)))` |
| Чаты — усилие: По умолчанию | button | `Settings(Assistant(RoleMenu(0, Effort)))` |
| Чаты — модель: По умолчанию | button | `Settings(Assistant(RoleMenu(0, Model)))` |
| Добавить сервер… Локальная машина, DemoAI, Ollama, OpenRouter — по адресу и ключу | button | `Settings(Assistant(AddServer))` |
| Codex ChatGPT | radio button | `Settings(Assistant(Subscription(1)))` |
| Claude max · check@example.com | radio button | `Settings(Assistant(Subscription(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### voice

Поля модели: `enabled`, `configured`, `editing`, `has_input`, `busy`, `status`, `trigger_label`, `capturing`, `hands_free`, `hold_ms`, `pause_s`, `engines`, `engine`, `engine_note`, `dict`.

| Элемент | Роль | Действие |
|---|---|---|
| Добавить ключ | entry | `Settings(Voice(EditKey))` |
| Ключа ещё нет Хранится в системной связке ключей Добавить ключ | entry | `Settings(Voice(EditKey))` |
| Словарь Свои слова и как они слышатся: названия, имена, термины Открыть | button | `Settings(Voice(Dict(Open)))` |
| 10 | radio button | `Settings(Voice(Pause(4)))` |
| 7 | radio button | `Settings(Voice(Pause(3)))` |
| 5 | radio button | `Settings(Voice(Pause(2)))` |
| 4 | radio button | `Settings(Voice(Pause(1)))` |
| 3 | radio button | `Settings(Voice(Pause(0)))` |
| 400 | radio button | `Settings(Voice(Hold(5)))` |
| 300 | radio button | `Settings(Voice(Hold(4)))` |
| 250 | radio button | `Settings(Voice(Hold(3)))` |
| 200 | radio button | `Settings(Voice(Hold(2)))` |
| 160 | radio button | `Settings(Voice(Hold(1)))` |
| 120 | radio button | `Settings(Voice(Hold(0)))` |
| OpenAI | radio button | `Settings(Voice(Engine(1)))` |
| Soniox | radio button | `Settings(Voice(Engine(0)))` |
| Без рук (вкл) | toggle button | `Toggle(VoiceHandsFree)` |
| Клавиша диктовки Нажмите, чтобы выбрать другую Правый Win | button | `Settings(Voice(CaptureTrigger))` |
| Голосовой ввод Vox (вкл) | toggle button | `Toggle(VoiceEnabled)` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### voice/Voice(Dict(Open))


| Элемент | Роль | Действие |
|---|---|---|
| Добавить | button | `Settings(Voice(Dict(Add)))` |
| Как слышится: на Vision, нова вижн | entry | `Settings(Speech(Caret(DictHeard, 0)))` |
| Поле | entry | `Settings(Speech(Caret(DictWord, 0)))` |
| ‹ Голосовой ввод | button | `Settings(Voice(Dict(Close)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### speech

Поля модели: `providers`, `provider`, `tabs`, `tab`, `panel`, `phrase`, `playing`, `note`, `note_tone`.

| Элемент | Роль | Действие |
|---|---|---|
| Прослушать | button | `Settings(Speech(Preview))` |
| Привет! Так звучит голос NovaOS. | entry | `Settings(Speech(Caret(SpeechPhrase, 0)))` |
| Добавить ключ | button | `Settings(Speech(GoKey))` |
| Голос | button | `Settings(Speech(Refresh))` |
| Ключ | page tab | `Settings(Speech(Tab(3)))` |
| Звучание | page tab | `Settings(Speech(Tab(2)))` |
| Мои голоса | page tab | `Settings(Speech(Tab(1)))` |
| Голоса | page tab | `Settings(Speech(Tab(0)))` |
| X Grok Голоса xAI, 20 языков Нужен ключ | button | `Settings(Speech(Provider(2)))` |
| O OpenAI Манера речи по описанию Нужен ключ | button | `Settings(Speech(Provider(1)))` |
| S Soniox Свои голоса, 60+ языков Нужен ключ | button | `Settings(Speech(Provider(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### speech/Ключ


| Элемент | Роль | Действие |
|---|---|---|
| Прослушать | button | `Settings(Speech(Preview))` |
| Привет! Так звучит голос NovaOS. | entry | `Settings(Speech(Caret(SpeechPhrase, 0)))` |
| Вставить | button | `Settings(Speech(KeyPaste))` |
| Вставьте ключ API | entry | `Settings(Speech(Caret(SpeechKey, 0)))` |
| Ключ | page tab | `Settings(Speech(Tab(3)))` |
| Звучание | page tab | `Settings(Speech(Tab(2)))` |
| Мои голоса | page tab | `Settings(Speech(Tab(1)))` |
| Голоса | page tab | `Settings(Speech(Tab(0)))` |
| X Grok Голоса xAI, 20 языков Нужен ключ | button | `Settings(Speech(Provider(2)))` |
| O OpenAI Манера речи по описанию Нужен ключ | button | `Settings(Speech(Provider(1)))` |
| S Soniox Свои голоса, 60+ языков Нужен ключ | button | `Settings(Speech(Provider(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### speech/Звучание


| Элемент | Роль | Действие |
|---|---|---|
| Прослушать | button | `Settings(Speech(Preview))` |
| Привет! Так звучит голос NovaOS. | entry | `Settings(Speech(Caret(SpeechPhrase, 0)))` |
| Агентам можно говорить (вкл) | toggle button | `Toggle(AgentsSpeak)` |
| Сильно | button | `Settings(Speech(Duck(2)))` |
| Слегка | button | `Settings(Speech(Duck(1)))` |
| Нет | button | `Settings(Speech(Duck(0)))` |
| Скорость речи | slider | `Slide(SpeechSpeed, RectF { x: 714.0, y: 285.0, w: 240.0, h: 22.0 })` |
| ES | button | `Settings(Speech(Choice(Language, 5)))` |
| FR | button | `Settings(Speech(Choice(Language, 4)))` |
| DE | button | `Settings(Speech(Choice(Language, 3)))` |
| UK | button | `Settings(Speech(Choice(Language, 2)))` |
| EN | button | `Settings(Speech(Choice(Language, 1)))` |
| RU | button | `Settings(Speech(Choice(Language, 0)))` |
| Ключ | page tab | `Settings(Speech(Tab(3)))` |
| Звучание | page tab | `Settings(Speech(Tab(2)))` |
| Мои голоса | page tab | `Settings(Speech(Tab(1)))` |
| Голоса | page tab | `Settings(Speech(Tab(0)))` |
| X Grok Голоса xAI, 20 языков Нужен ключ | button | `Settings(Speech(Provider(2)))` |
| O OpenAI Манера речи по описанию Нужен ключ | button | `Settings(Speech(Provider(1)))` |
| S Soniox Свои голоса, 60+ языков Нужен ключ | button | `Settings(Speech(Provider(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### speech/Мои голоса


| Элемент | Роль | Действие |
|---|---|---|
| Прослушать | button | `Settings(Speech(Preview))` |
| Привет! Так звучит голос NovaOS. | entry | `Settings(Speech(Caret(SpeechPhrase, 0)))` |
| Новый голос | button | `Settings(Speech(CloneNew))` |
| Ключ | page tab | `Settings(Speech(Tab(3)))` |
| Звучание | page tab | `Settings(Speech(Tab(2)))` |
| Мои голоса | page tab | `Settings(Speech(Tab(1)))` |
| Голоса | page tab | `Settings(Speech(Tab(0)))` |
| X Grok Голоса xAI, 20 языков Нужен ключ | button | `Settings(Speech(Provider(2)))` |
| O OpenAI Манера речи по описанию Нужен ключ | button | `Settings(Speech(Provider(1)))` |
| S Soniox Свои голоса, 60+ языков Нужен ключ | button | `Settings(Speech(Provider(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### speech/Голоса


| Элемент | Роль | Действие |
|---|---|---|
| Прослушать | button | `Settings(Speech(Preview))` |
| Привет! Так звучит голос NovaOS. | entry | `Settings(Speech(Caret(SpeechPhrase, 0)))` |
| Добавить ключ | button | `Settings(Speech(GoKey))` |
| Голос | button | `Settings(Speech(Refresh))` |
| Ключ | page tab | `Settings(Speech(Tab(3)))` |
| Звучание | page tab | `Settings(Speech(Tab(2)))` |
| Мои голоса | page tab | `Settings(Speech(Tab(1)))` |
| Голоса | page tab | `Settings(Speech(Tab(0)))` |
| X Grok Голоса xAI, 20 языков Нужен ключ | button | `Settings(Speech(Provider(2)))` |
| O OpenAI Манера речи по описанию Нужен ключ | button | `Settings(Speech(Provider(1)))` |
| S Soniox Свои голоса, 60+ языков Нужен ключ | button | `Settings(Speech(Provider(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### screenshots

Поля модели: `folders`, `folder`, `path`, `copy`, `thumbnail`, `editor`, `cursor`, `timer`, `record`.

| Элемент | Роль | Действие |
|---|---|---|
| 60 | radio button | `Settings(Screenshots(RecFps(1)))` |
| 30 | radio button | `Settings(Screenshots(RecFps(0)))` |
| 10 с | radio button | `Settings(Screenshots(RecTimer(2)))` |
| 5 с | radio button | `Settings(Screenshots(RecTimer(1)))` |
| Нет | radio button | `Settings(Screenshots(RecTimer(0)))` |
| Оба | radio button | `Settings(Screenshots(RecSound(3)))` |
| Система | radio button | `Settings(Screenshots(RecSound(2)))` |
| Микрофон | radio button | `Settings(Screenshots(RecSound(1)))` |
| Без звука | radio button | `Settings(Screenshots(RecSound(0)))` |
| Другая… | radio button | `Settings(Screenshots(RecFolder(3)))` |
| Рабочий стол | radio button | `Settings(Screenshots(RecFolder(2)))` |
| Снимки экрана | radio button | `Settings(Screenshots(RecFolder(1)))` |
| Видео | radio button | `Settings(Screenshots(RecFolder(0)))` |
| Курсор на снимках (выкл) | toggle button | `Toggle(ShotCursor)` |
| Сразу в Разметку (выкл) | toggle button | `Toggle(ShotEditor)` |
| Миниатюра в углу (вкл) | toggle button | `Toggle(ShotThumbnail)` |
| В буфер обмена (вкл) | toggle button | `Toggle(ShotCopy)` |
| 10 с | radio button | `Settings(Screenshots(Timer(2)))` |
| 5 с | radio button | `Settings(Screenshots(Timer(1)))` |
| Нет | radio button | `Settings(Screenshots(Timer(0)))` |
| Другая… | radio button | `Settings(Screenshots(Folder(3)))` |
| Загрузки | radio button | `Settings(Screenshots(Folder(2)))` |
| Рабочий стол | radio button | `Settings(Screenshots(Folder(1)))` |
| Снимки экрана | radio button | `Settings(Screenshots(Folder(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### monitors

Поля модели: `displays`.

| Элемент | Роль | Действие |
|---|---|---|
| Адаптивная частота (выкл) | toggle button | `Toggle(Vrr)` |
| 175 % | radio button | `Settings(Monitors(Scale(3)))` |
| 150 % | radio button | `Settings(Monitors(Scale(2)))` |
| 125 % | radio button | `Settings(Monitors(Scale(1)))` |
| 100 % | radio button | `Settings(Monitors(Scale(0)))` |
| 60 Гц | radio button | `Settings(Monitors(Refresh(1)))` |
| 144 Гц | radio button | `Settings(Monitors(Refresh(0)))` |
| 960×540 | radio button | `Settings(Monitors(Resolution(1)))` |
| 1920×1080 | radio button | `Settings(Monitors(Resolution(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### terminal

Поля модели: `fonts`, `font`, `size`, `cursor`, `spacing`, `blink`, `typing`, `typing_speed`.

| Элемент | Роль | Действие |
|---|---|---|
| Вариант | radio button | `Settings(Terminal(Choose(Font, 4)))` |
| JetBrains Mono NL | radio button | `Settings(Terminal(Choose(Font, 3)))` |
| IBM Plex Mono | radio button | `Settings(Terminal(Choose(Font, 2)))` |
| DejaVu Sans Mono | radio button | `Settings(Terminal(Choose(Font, 1)))` |
| JetBrains Mono | radio button | `Settings(Terminal(Choose(Font, 0)))` |
| Быстро | radio button | `Settings(Terminal(Choose(TypingSpeed, 2)))` |
| Обычно | radio button | `Settings(Terminal(Choose(TypingSpeed, 1)))` |
| Медленно | radio button | `Settings(Terminal(Choose(TypingSpeed, 0)))` |
| Печать по буквам (выкл) | toggle button | `Toggle(TermTyping)` |
| Мигающий курсор (вкл) | toggle button | `Toggle(TermBlink)` |
| Свободно | radio button | `Settings(Terminal(Choose(Spacing, 2)))` |
| Обычно | radio button | `Settings(Terminal(Choose(Spacing, 1)))` |
| Плотно | radio button | `Settings(Terminal(Choose(Spacing, 0)))` |
| Подчёркивание | radio button | `Settings(Terminal(Choose(Cursor, 2)))` |
| Блок | radio button | `Settings(Terminal(Choose(Cursor, 1)))` |
| Черта | radio button | `Settings(Terminal(Choose(Cursor, 0)))` |
| 16 | radio button | `Settings(Terminal(Choose(Size, 6)))` |
| 14 | radio button | `Settings(Terminal(Choose(Size, 5)))` |
| 13 | radio button | `Settings(Terminal(Choose(Size, 4)))` |
| 12 | radio button | `Settings(Terminal(Choose(Size, 3)))` |
| 11 | radio button | `Settings(Terminal(Choose(Size, 2)))` |
| 10,5 | radio button | `Settings(Terminal(Choose(Size, 1)))` |
| 9,5 | radio button | `Settings(Terminal(Choose(Size, 0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### sounds

Поля модели: `on`, `volume`, `hover`, `typing`, `typing_out`, `theme`, `sounds`, `choices`, `sets`, `menu`, `reassigned`, `tab`, `library`.

| Элемент | Роль | Действие |
|---|---|---|
| Прослушать | button | `Settings(Sounds(Play(1)))` |
| Нажатие | button | `Settings(Sounds(Menu(1, Sound)))` |
| Общий набор | button | `Settings(Sounds(Menu(1, Set)))` |
| Прослушать | button | `Settings(Sounds(Play(0)))` |
| Наведение | button | `Settings(Sounds(Menu(0, Sound)))` |
| Общий набор | button | `Settings(Sounds(Menu(0, Set)))` |
| Звук печати системы (выкл) | toggle button | `Toggle(SoundsTypingOut)` |
| Печать в терминале (выкл) | toggle button | `Toggle(SoundsTyping)` |
| Щелчки при наведении (вкл) | toggle button | `Toggle(SoundsHover)` |
| Громкость звуков | slider | `Slide(SoundsVolume, RectF { x: 714.0, y: 241.0, w: 240.0, h: 22.0 })` |
| Стекло | radio button | `Settings(Sounds(Theme(2)))` |
| Лёгкий | radio button | `Settings(Sounds(Theme(1)))` |
| Мягкий | radio button | `Settings(Sounds(Theme(0)))` |
| Звуки интерфейса (вкл) | toggle button | `Toggle(Sounds)` |
| Библиотека | page tab | `Settings(Sounds(Tab(1)))` |
| События | page tab | `Settings(Sounds(Tab(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### sounds/Библиотека


| Элемент | Роль | Действие |
|---|---|---|
| Просто слушаю | button | `Settings(Sounds(LibMenu(Event)))` |
| Открыть папку библиотеки | button | `Settings(Sounds(LibFolder))` |
| Библиотека | page tab | `Settings(Sounds(Tab(1)))` |
| События | page tab | `Settings(Sounds(Tab(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### sounds/События


| Элемент | Роль | Действие |
|---|---|---|
| Прослушать | button | `Settings(Sounds(Play(1)))` |
| Нажатие | button | `Settings(Sounds(Menu(1, Sound)))` |
| Общий набор | button | `Settings(Sounds(Menu(1, Set)))` |
| Прослушать | button | `Settings(Sounds(Play(0)))` |
| Наведение | button | `Settings(Sounds(Menu(0, Sound)))` |
| Общий набор | button | `Settings(Sounds(Menu(0, Set)))` |
| Звук печати системы (выкл) | toggle button | `Toggle(SoundsTypingOut)` |
| Печать в терминале (выкл) | toggle button | `Toggle(SoundsTyping)` |
| Щелчки при наведении (вкл) | toggle button | `Toggle(SoundsHover)` |
| Громкость звуков | slider | `Slide(SoundsVolume, RectF { x: 714.0, y: 241.0, w: 240.0, h: 22.0 })` |
| Стекло | radio button | `Settings(Sounds(Theme(2)))` |
| Лёгкий | radio button | `Settings(Sounds(Theme(1)))` |
| Мягкий | radio button | `Settings(Sounds(Theme(0)))` |
| Звуки интерфейса (вкл) | toggle button | `Toggle(Sounds)` |
| Библиотека | page tab | `Settings(Sounds(Tab(1)))` |
| События | page tab | `Settings(Sounds(Tab(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### accounts

Поля модели: `welcome`, `claude`, `desktop`, `servers`, `voice`, `network`.

| Элемент | Роль | Действие |
|---|---|---|
| Подключить | button | `Settings(Accounts(Telegram))` |
| Добавить | button | `Settings(Accounts(AddServer))` |
| Открыть | button | `Settings(Accounts(OpenDesktop))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### agents

Поля модели: `rows`, `addable`, `confirm`, `error`, `page`, `adding`.

| Элемент | Роль | Действие |
|---|---|---|
| Пока нет Gemini CLI, Grok, OpenCode — «Добавить агента» → «Своя команда ACP» | button | `Settings(Agents(Add))` |
| Пока нет Ollama, vLLM, LM Studio, OpenRouter — «Добавить агента» | button | `Settings(Agents(Add))` |
| Codex: Открыть | button | `Settings(Agents(Open(1)))` |
| Claude: Открыть | button | `Settings(Agents(Open(0)))` |
| Добавить агента | button | `Settings(Agents(Add))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### roles

Поля модели: `rows`, `menu`.

| Элемент | Роль | Действие |
|---|---|---|
| По умолчанию | button | `Settings(Roles(Menu(5, Effort)))` |
| Быстрая | button | `Settings(Roles(Menu(5, Model)))` |
| Как у чата | button | `Settings(Roles(Menu(5, Agent)))` |
| По умолчанию | button | `Settings(Roles(Menu(4, Effort)))` |
| По умолчанию | button | `Settings(Roles(Menu(4, Model)))` |
| По умолчанию | button | `Settings(Roles(Menu(3, Effort)))` |
| По умолчанию | button | `Settings(Roles(Menu(3, Model)))` |
| По умолчанию | button | `Settings(Roles(Menu(3, Agent)))` |
| Как у голоса | button | `Settings(Roles(Menu(2, Effort)))` |
| Как у голоса | button | `Settings(Roles(Menu(2, Model)))` |
| Как у голоса | button | `Settings(Roles(Menu(2, Agent)))` |
| По умолчанию | button | `Settings(Roles(Menu(1, Effort)))` |
| Быстрая | button | `Settings(Roles(Menu(1, Model)))` |
| По умолчанию | button | `Settings(Roles(Menu(1, Agent)))` |
| По умолчанию | button | `Settings(Roles(Menu(0, Effort)))` |
| По умолчанию | button | `Settings(Roles(Menu(0, Model)))` |
| По умолчанию | button | `Settings(Roles(Menu(0, Agent)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### limits

Поля модели: `rows`, `resume`.

| Элемент | Роль | Действие |
|---|---|---|
| Продолжать после лимита (вкл) | toggle button | `Settings(Assistant(LimitResume(false)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### behavior

Поля модели: `autonomy`, `follow`, `lang`, `notices`, `testing`.

| Элемент | Роль | Действие |
|---|---|---|
| novamac Свои права и входы; со следующего запуска. Оформление — как у вас | radio button | `Settings(Assistant(TestingAccount(1)))` |
| Моя учётная запись (demo) Ваши права; смена учётной записи — со следующего запуска | radio button | `Settings(Assistant(TestingAccount(0)))` |
| 20 | radio button | `Settings(Assistant(TestingWorkspace(20)))` |
| 19 | radio button | `Settings(Assistant(TestingWorkspace(19)))` |
| 18 | radio button | `Settings(Assistant(TestingWorkspace(18)))` |
| 17 | radio button | `Settings(Assistant(TestingWorkspace(17)))` |
| 16 | radio button | `Settings(Assistant(TestingWorkspace(16)))` |
| 15 | radio button | `Settings(Assistant(TestingWorkspace(15)))` |
| 14 | radio button | `Settings(Assistant(TestingWorkspace(14)))` |
| 13 | radio button | `Settings(Assistant(TestingWorkspace(13)))` |
| 12 | radio button | `Settings(Assistant(TestingWorkspace(12)))` |
| 11 | radio button | `Settings(Assistant(TestingWorkspace(11)))` |
| 10 | radio button | `Settings(Assistant(TestingWorkspace(10)))` |
| 9 | radio button | `Settings(Assistant(TestingWorkspace(9)))` |
| 8 | radio button | `Settings(Assistant(TestingWorkspace(8)))` |
| 7 | radio button | `Settings(Assistant(TestingWorkspace(7)))` |
| 6 | radio button | `Settings(Assistant(TestingWorkspace(6)))` |
| 5 | radio button | `Settings(Assistant(TestingWorkspace(5)))` |
| 4 | radio button | `Settings(Assistant(TestingWorkspace(4)))` |
| 3 | radio button | `Settings(Assistant(TestingWorkspace(3)))` |
| 2 | radio button | `Settings(Assistant(TestingWorkspace(2)))` |
| 1 | radio button | `Settings(Assistant(TestingWorkspace(1)))` |
| Уведомления (вкл) | toggle button | `Toggle(AgentNotices)` |
| Slovenčina | radio button | `Settings(Assistant(Lang(3)))` |
| Українська | radio button | `Settings(Assistant(Lang(2)))` |
| English | radio button | `Settings(Assistant(Lang(1)))` |
| Русский | radio button | `Settings(Assistant(Lang(0)))` |
| В очередь | radio button | `Settings(Assistant(Follow(1)))` |
| Поправить сразу | radio button | `Settings(Assistant(Follow(0)))` |
| Сам, кроме рискованного | radio button | `Settings(Assistant(Autonomy(1)))` |
| Спрашивать | radio button | `Settings(Assistant(Autonomy(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### security

Поля модели: `full_access`, `guard`.

| Элемент | Роль | Действие |
|---|---|---|
| Охрана (вкл) | toggle button | `Settings(Assistant(Guard(false)))` |
| Полный доступ к системе (вкл) | toggle button | `Settings(Assistant(FullAccess(false)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### summary

Поля модели: `prompt`, `own`.

| Элемент | Роль | Действие |
|---|---|---|
| Взять встроенный за основу | button | `Settings(Assistant(SummaryBuiltIn))` |
| Пусто — встроенный промпт: вводный абзац в одно–три предложения, «Сделано», «Пробле… | entry | `Settings(Speech(Caret(SummaryPrompt, 0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### assistant_look

Поля модели: `font`, `size`, `monos`, `mono`, `density`, `zoom`.

| Элемент | Роль | Действие |
|---|---|---|
| Шрифт кода | radio button | `Settings(AssistantLook(Mono(4)))` |
| JetBrains Mono NL | radio button | `Settings(AssistantLook(Mono(3)))` |
| IBM Plex Mono | radio button | `Settings(AssistantLook(Mono(2)))` |
| DejaVu Sans Mono | radio button | `Settings(AssistantLook(Mono(1)))` |
| JetBrains Mono | radio button | `Settings(AssistantLook(Mono(0)))` |
| Просторно | radio button | `Settings(AssistantLook(Density(2)))` |
| Обычно | radio button | `Settings(AssistantLook(Density(1)))` |
| Компактно | radio button | `Settings(AssistantLook(Density(0)))` |
| Размер текста | slider | `Slide(ChatTextSize, RectF { x: 694.0, y: 225.0, w: 260.0, h: 22.0 })` |
| Шрифт: Классический | radio button | `Settings(AssistantLook(Font(3)))` |
| Шрифт: Спокойный | radio button | `Settings(AssistantLook(Font(2)))` |
| Шрифт: С засечками | radio button | `Settings(AssistantLook(Font(1)))` |
| Шрифт: Обычный | radio button | `Settings(AssistantLook(Font(0)))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

### report

Поля модели: `state`, `repo`, `folder`.

| Элемент | Роль | Действие |
|---|---|---|
| Отчёт о системе: Сформировать Markdown | button | `Settings(Report(Make))` |
| Отчёт о системе: Создать issue | button | `Settings(Report(Issue))` |
| Назад | button | `SettingsNav(Back)` |
| Поиск | entry | `SettingsNav(Search(0))` |

## Настройки Помощника

### agents


| Элемент | Роль | Действие |
|---|---|---|

### roles


| Элемент | Роль | Действие |
|---|---|---|

### limits


| Элемент | Роль | Действие |
|---|---|---|

### assistant_look


| Элемент | Роль | Действие |
|---|---|---|

### behavior


| Элемент | Роль | Действие |
|---|---|---|

### summary


| Элемент | Роль | Действие |
|---|---|---|

### security


| Элемент | Роль | Действие |
|---|---|---|

### speech


| Элемент | Роль | Действие |
|---|---|---|

## Данные из `crates/nova-settings/src`

| Тип | Файл | Варианты или поля |
|---|---|---|
| `AccountsAction` | accounts.rs | SignIn, InstallClaude, OpenDesktop, Servers, AddServer, Telegram, Done |
| `AgentKind` | agents.rs | Subscription, Server, Acp |
| `AgentsAction` | agents.rs | Open, Back, SignIn, MakeMain, Remove, ConfirmRemove, CancelRemove, EditServer, Add, CloseAdd, AddSubscription, AddServer, AddAcp, SaveAcp, EffortMenu, Effort, Show, AddMenu, AddModel, RemoveModel, Rename |
| `AppearanceAction` | appearance.rs | Theme, Accent, DeskLook |
| `AssistantAction` | assistant.rs | Subscription, RoleMenu, PickRole, CloseRoleMenu, Autonomy, Follow, Lang, FullAccess, Guard, LimitResume, Agents, Server, AddServer, Reclaim, TestingWorkspace, TestingAccount, SummaryReset, SummaryBuiltIn |
| `AssistantLookAction` | assistant_look.rs | Font, Mono, Density, Zoom |
| `ChatFont` | assistant_look.rs | Default, Serif, Plex, Classic |
| `Claude` | accounts.rs | Checking, Missing, SignedOut, SignedIn, Silent |
| `CloneStep` | speech.rs | Source, Recording, Take, Working |
| `Density` | assistant_look.rs | Compact, Normal, Roomy |
| `Desktop` | accounts.rs | Checking, Missing, Installed, Opened |
| `DictAction` | voice.rs | Open, Close, Add, Remove |
| `DockAction` | dock.rs | Dock, Bar |
| `FieldId` | keys.rs | SpeechKey, SpeechPhrase, SpeechManner, CloneName, DictWord, DictHeard, AcpName, AcpCommand, SubName, SummaryPrompt |
| `KeyboardAction` | keyboard.rs | Layout, Switch, Lang |
| `LibraryMenu` | sounds.rs | Event, Kind |
| `MonitorAction` | monitors.rs | Monitor, Resolution, Refresh, Scale, Keep, Flip, Revert |
| `Network` | accounts.rs | Unknown, Missing, Off, Disconnected, Connected |
| `PressKey` | keys.rs | Escape, Backspace, Delete, Enter, Home, End, Up, Down, Left, Right, Char, Other |
| `ReportAction` | report.rs | Make, Issue, Show, Open |
| `ReportState` | report.rs | Idle, Making, Done, Failed |
| `RolePick` | assistant.rs | Model, Effort, Agent, Fallback |
| `RolesAction` | roles.rs | Menu, Pick, CloseMenu |
| `SectionId` | registry.rs | — |
| `SectionModel` | registry.rs | — |
| `SettingKey` | keys.rs | VoiceEnabled, Solid, Motion, Dust, Autotile, MacLayout, IsoSwap, NaturalScroll, ClaudeSharedSessions, AutoLayout, DoubleShift, VoiceHandsFree, ShotCopy, ShotThumbnail, ShotEditor, ShotCursor, RecCursor, RecFrames, AppLook, Vrr, VrrAlways, TermBlink, TermTyping, AgentsSpeak, MusicBar, DockMagnify, PointerAcceleration, TapToClick, TwoFingerClick, TypingRestsTrackpad, AgentNotices, Sounds, SoundsHover, SoundsTyping, SoundsTypingOut |
| `SettingsAction` | registry.rs | Open, OpenAt, Close, Section, Toggle, Set, Let, System, JoinNetwork, JoinHidden, Key, Zoom |
| `ShotAction` | screenshots.rs | Folder, Timer, RecFolder, RecSound, RecTimer, RecFps, RecCodec, FramesEvery, FramesSize |
| `SliderKey` | keys.rs | Transparency, Blur, Volume, Brightness, MusicPosition, MusicVolume, SpeechSpeed, PointerSpeed, ScrollSpeed, DockMagnify, SoundsVolume, ChatTextSize, Stream |
| `SoundMenu` | sounds.rs | Sound, Set |
| `SoundsAction` | sounds.rs | Play, Theme, Menu, Assign, AssignSet, CloseMenu, ResetAll, Tab, LibPlay, LibStar, LibGive, LibFilter, LibMenu, LibPick, LibLen, LibFade, LibFolder |
| `SpeechAction` | speech.rs | Provider, Tab, Voice, Play, Filter, Page, Refresh, Choice, Duck, Caret, KeyPaste, KeySave, KeyCheck, KeyDelete, GoKey, Preview, CloneNew, CloneRecord, CloneStop, CloneHear, CloneFile, CloneConsent, CloneUpload, CloneCancel, CloneUse, ClonePlay, CloneDelete |
| `SpeechPanel` | speech.rs | Voices, Mine, Tune, Key |
| `Step` | accounts.rs | Claude, Desktop, Voice, Network |
| `Sure` | report.rs | Fact, Likely, Note |
| `TermChoice` | terminal.rs | Font, Size, Cursor, Spacing, TypingSpeed |
| `TerminalAction` | terminal.rs | Choose |
| `Tone` | keys.rs | Muted, Good, Warn, Bad |
| `TuneKey` | speech.rs | Language, Model |
| `TuneRow` | speech.rs | Choice, Speed, Manner |
| `VoiceAction` | voice.rs | EditKey, PasteKey, SaveKey, DeleteKey, CaptureTrigger, Hold, Pause, Engine, Dict |
| `WallpaperAction` | appearance.rs | Pick |
| `WifiAction` | network.rs | List |
| `AccountsModel` | accounts.rs | welcome, claude, desktop, servers, voice, network |
| `Adding` | agents.rs | acp, name, command |
| `AgentPage` | agents.rs | row, facts, name, models, efforts, effort_menu, addable, add_menu, has_models |
| `AgentRow` | agents.rs | kind, title, line, status, tone, roles, main, own, sign_in, limits |
| `AgentsModel` | agents.rs | rows, addable, confirm, error, page, adding |
| `AppearanceModel` | appearance.rs | theme, accent, sliding, app_look, glass, desk_look, solid |
| `AssistantLook` | assistant_look.rs | font, size, mono, density |
| `AssistantLookModel` | assistant_look.rs | font, size, monos, mono, density, zoom |
| `AssistantModel` | assistant.rs | assistant, assistants, roles, role_menu, autonomy, follow, lang, full_access, notices, guard, limit_resume, servers, testing |
| `BehaviorModel` | assistant_pages.rs | autonomy, follow, lang, notices, testing |
| `BluetoothModel` | network.rs | bluetooth |
| `Choice` | roles.rs | items, chosen, fixed |
| `CloneRow` | speech.rs | name, line, tone, chosen, playing, ready |
| `CutModel` | sounds.rs | lens, len, fade |
| `DictModel` | voice.rs | open, rows, word, heard, note |
| `DisplaysModel` | monitors.rs | monitors, monitor, title, subtitle, sizes, size, refreshes, refresh, hz_note, scales, scale, vrr, vrr_note, vrr_always, size_colors, refresh_colors, trial, trial_before, trial_other |
| `DockModel` | dock.rs | dock, bar, music_bar, autotile, claude_shared_sessions, magnify, magnify_size |
| `Field` | keys.rs | text, caret, anchor, focused, masked, placeholder |
| `FullAccess` | assistant.rs | on, pending |
| `KeyPanel` | speech.rs | title, field, stored, busy, status, tone, note, site |
| `KeyPress` | keys.rs | key, ctrl, logo, alt, shift |
| `KeyboardModel` | keyboard.rs | layouts, active_layout, switches, switch, langs, mac_layout, iso_swap, auto_layout, double_shift |
| `LibraryModel` | sounds.rs | dir, scanning, rows, total, heard, stars, filter, kinds, kind, events, event, now, menu, cur, cut |
| `LibraryRow` | sounds.rs | name, about, secs, heard, star, given |
| `LimitRow` | assistant_pages.rs | title, line, limits |
| `LimitsModel` | assistant_pages.rs | rows, resume |
| `MinePanel` | speech.rs | list, busy, error, wizard |
| `ModelRow` | agents.rs | id, label, effort, shown, own |
| `MonitorsModel` | monitors.rs | displays |
| `MouseModel` | mouse.rs | natural_scroll, pointer_speed, scroll_speed, acceleration, tap_to_click, two_finger_click, typing_rests_trackpad |
| `ProviderCard` | speech.rs | name, tagline, glyph, colors, status, tone |
| `RecordModel` | screenshots.rs | folders, folder, path, sound, timer, fps, codec, cursor, frames, every, size |
| `ReportDone` | report.rs | path, made, headline, lines, gaps, issue_url |
| `ReportLine` | report.rs | text, sure |
| `ReportModel` | report.rs | state, repo, folder |
| `RoleModel` | assistant.rs | models, model, efforts, effort |
| `RoleRow` | roles.rs | title, sub, agent, model, effort, fallback |
| `RolesModel` | roles.rs | rows, menu |
| `SecurityModel` | assistant_pages.rs | full_access, guard |
| `ServerRow` | assistant.rs | name, sub, ok, word, cli |
| `ShortcutsModel` | keyboard.rs | shortcuts |
| `ShotsModel` | screenshots.rs | folders, folder, path, copy, thumbnail, editor, cursor, timer, record |
| `SoundRow` | sounds.rs | name, about, heard, set, file |
| `SoundsModel` | sounds.rs | on, volume, hover, typing, typing_out, theme, sounds, choices, sets, menu, reassigned, tab, library |
| `SpeechModel` | speech.rs | providers, provider, tabs, tab, panel, phrase, playing, note, note_tone |
| `SummaryModel` | assistant_pages.rs | prompt, own |
| `TerminalModel` | terminal.rs | fonts, font, size, cursor, spacing, blink, typing, typing_speed |
| `Testing` | testing.rs | workspace, user |
| `TestingModel` | testing.rs | workspace, accounts, account |
| `TunePanel` | speech.rs | rows, agents, duck, hint |
| `VoiceModel` | voice.rs | enabled, configured, editing, has_input, busy, status, trigger_label, capturing, hands_free, hold_ms, pause_s, engines, engine, engine_note, dict |
| `VoiceTile` | speech.rs | name, line, chosen, playing |
| `VoicesPanel` | speech.rs | tiles, filters, filter, page, summary, empty, fix, busy, refresh |
| `WallpaperModel` | appearance.rs | wallpaper, motion, dust, screen |
| `WifiModel` | network.rs | wifi, list |
| `Wizard` | speech.rs | step, error |
