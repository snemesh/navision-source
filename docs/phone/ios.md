# Пульт: ограничения iOS и устройство приложения

Часть [`docs/PHONE.md`](../PHONE.md). Здесь — что iOS позволяет и чего не позволяет
(по первичным источникам, проверено 2026-11-14) и как из этого следует устройство приложения.

Текущая iOS на день проверки — 27.2.1 (9 ноября 2026), последняя iOS 26 — 26.6.2
([Apple Releases](https://developer.apple.com/news/releases/)). Минимальная версия приложения —
**предложение: iOS 26.0** (ввод AirPods в полном качестве, `AVInputPickerInteraction`,
`BGContinuedProcessingTask`), с веткой кода для новой модели прерываний iOS 27.

Как читать: **«Подтверждено»** — прочитано в документации Apple или в ответе инженера Apple
(ссылка рядом). **«Не подтверждено»** — первичного источника не нашли; на это нельзя опираться,
пока не проверено на устройстве. **«Вывод»** — наше решение из этого.

Страницы документации Apple отдаются скриптом, исследование читало их JSON-форму; ссылки ниже
ведут на обычные страницы с тем же путём. Цитаты перед тем, как на них строить код, надо
открыть ещё раз глазами.

## 1. Фон, блокировка экрана, микрофон

Подтверждено:

- Режим `audio` в `UIBackgroundModes` вместе с категорией, которая пишет звук, оставляет
  приложение работать при блокировке экрана и уходе в другое приложение
  ([Configuring your app for media playback](https://developer.apple.com/documentation/avfoundation/configuring-your-app-for-media-playback)).
- Это не гарантия: «The "audio" background category allows your app to remain awake while your
  audio session is active, which isn't quite the same as guaranteeing it will not be suspended»
  (инженер DTS, [форум 764096](https://developer.apple.com/forums/thread/764096)).
- Когда приложение засыпает, система выключает его аудиосессию
  ([interruptionNotification](https://developer.apple.com/documentation/avfaudio/avaudiosession/interruptionnotification)).
- **Начать запись из фона нельзя**: ошибка `cannotStartRecording`, «It usually happens when
  trying to start a recording while the app is in the background»
  ([форум 760896](https://developer.apple.com/forums/thread/760896)).
- Общего способа работать в фоне или просыпаться по сети нет; после ухода в фон приложение
  вскоре засыпает ([форум 685525](https://developer.apple.com/forums/thread/685525)); на
  завершение дел — секунды
  ([Extending your app's background execution time](https://developer.apple.com/documentation/uikit/extending-your-app-s-background-execution-time)).
- Запись можно начать без открытия приложения через `AudioRecordingIntent` (iOS 18+), но только
  с Live Activity на всё время записи: «If you don't start a Live Activity, the audio recording
  stops» ([AudioRecordingIntent](https://developer.apple.com/documentation/appintents/audiorecordingintent)).
- App Review 2.5.4: фоновые службы — только по назначению; 2.5.14: запись — с явным согласием и
  видимым или слышимым признаком ([App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/)).

Не подтверждено:

- Пройдёт ли App Review приложение, которое часами держит микрофон в фоне. Технически сессия,
  начатая на экране и не прерывавшаяся, возможна; одобрение — суждение ревью.
- Сообщение 2026 года о приложении записи, убитом через ~50 с в фоне на iOS 26.5 (видели только
  в выдаче поиска).

Вывод:

1. **Разговор начинает человек**: нажатием в приложении, ярлыком (App Intent с Live Activity)
   или ответом на «звонок» (п. 2). Сам по себе телефон микрофон не включит. Постоянного
   фонового микрофона Пульт **не обещает**.
2. Пока разговор идёт, звук действительно идёт (ввод и вывод активны) — на этом держится работа
   при заблокированном экране. Пауза микрофона («не слушай») на телефоне — это не выключенная
   сессия, а микрофон, чей звук не уходит дальше телефона; иначе iOS усыпит приложение, и
   вернуться голосом будет нельзя. Как долго iOS держит такую сессию на практике — замер этапа 0.
3. Разговор, который iOS всё же оборвала, заканчивается честно: состояние «прервано — нажмите,
   чтобы продолжить» при следующем открытии. Уснувшее приложение само ничего показать не
   может: локальное уведомление возможно, только если iOS предупредила о прерывании, пока
   приложение ещё работало. Служба на компьютере видит обрыв
   и держит несказанное (см. [`voice.md`](voice.md), «Обрыв связи»).

## 2. Push: может ли компьютер позвать человека

Подтверждено:

- Обычный push приложение не будит так, чтобы оно включило микрофон. Тихий push
  (`content-available`) не гарантирован, «don't try to send more than two or three per hour»,
  после принудительного закрытия приложения не доставляется
  ([Pushing background updates](https://developer.apple.com/documentation/usernotifications/pushing-background-updates-to-your-app)).
- APNs — доставка «как получится»: полезная нагрузка до 4 КБ (VoIP — 5 КБ), порядок не
  гарантирован, для выключенного телефона хранится одно уведомление на приложение
  ([Sending notification requests to APNs](https://developer.apple.com/documentation/usernotifications/sending-notification-requests-to-apns)).
- VoIP-push (PushKit) будит приложение с правом на звук, но каждый такой push обязан стать
  звонком CallKit или LiveCommunicationKit, иначе система убивает приложение и перестаёт
  доставлять такие push
  ([PKPushRegistryDelegate](https://developer.apple.com/documentation/pushkit/pkpushregistrydelegate),
  [Responding to VoIP notifications](https://developer.apple.com/documentation/pushkit/responding-to-voip-notifications-from-pushkit)).
  Годится ли «звонок» для разговора не с человеком — «ultimately up to App Review»
  (инженер DTS, [форум 808951](https://developer.apple.com/forums/thread/808951)).
- Действия уведомления работают с экрана блокировки и запускают приложение в фоне; действие с
  `authenticationRequired` — только на разблокированном устройстве; есть действие с вводом
  текста ([Declaring your actionable notification types](https://developer.apple.com/documentation/usernotifications/declaring-your-actionable-notification-types),
  [UNNotificationActionOptions](https://developer.apple.com/documentation/usernotifications/unnotificationactionoptions)).
- Уровень `timeSensitive` проходит сквозь «Фокус»; `critical` требует разрешения Apple
  ([UNNotificationInterruptionLevel](https://developer.apple.com/documentation/usernotifications/unnotificationinterruptionlevel)).
- Notification Service Extension может расшифровать уведомление до показа: около 30 с, нужен
  `mutable-content` и видимый текст-запас
  ([Modifying content in newly delivered notifications](https://developer.apple.com/documentation/usernotifications/modifying-content-in-newly-delivered-notifications)).
- Live Activity обновляется и (с iOS 17.2) запускается push'ем, с почасовым бюджетом
  ([ActivityKit push notifications](https://developer.apple.com/documentation/activitykit/starting-and-updating-live-activities-with-activitykit-push-notifications)).
- App Review 4.5.4: приложение не должно требовать push для работы и не шлёт в них
  конфиденциальное.
- Push to Talk (iOS 16+) — второй разрешённый путь «проснуться по push и говорить», но это
  рация с системным интерфейсом ([PushToTalk](https://developer.apple.com/documentation/pushtotalk)).

Не подтверждено: можно ли из обработчика действия уведомления (фон, заблокировано) подписать
ответ ключом под Face ID — считаем, что нельзя.

Вывод:

1. Вопросы, разрешения и новости приходят **видимыми уведомлениями** (`timeSensitive` для того,
   что ждёт решения). В уведомлении — минимум: «Задача «Тесты» ждёт вашего решения». Подробности
   приложение берёт с компьютера по защищённой связи, а не из push.
2. **Источник правды — компьютер**: список «Ждут вас» приложение запрашивает при каждом
   открытии и подключении (`Request::Decisions` службы), push — только звонок в дверь.
   Потерянный push ничего не теряет.
3. Ответ на разрешение — в приложении (нажатие + Face ID для опасного), действие «Открыть» в
   уведомлении. Ответ прямо с экрана блокировки — не в MVP.
4. «Диспетчер звонит вам» (VoIP-push → экран звонка → разговор) — **отдельное решение
   пользователя**, не MVP: технически это единственный способ начать голос по инициативе
   компьютера, но это риск ревью и чужая для помощника метафора. Для личной сборки (не App
   Store) риск ревью не действует.
5. Тихими push ничего не управляется.

## 3. Наушники, Bluetooth, AirPods

Подтверждено:

- Микрофон Bluetooth-гарнитуры — это HFP (`allowBluetoothHFP`), и тогда звук в обе стороны идёт
  в режиме гарнитуры; A2DP — «stereo, output-only»
  ([allowBluetoothHFP](https://developer.apple.com/documentation/avfaudio/avaudiosession/categoryoptions-swift.struct/allowbluetoothhfp),
  [allowBluetoothA2DP](https://developer.apple.com/documentation/avfaudio/avaudiosession/categoryoptions-swift.struct/allowbluetootha2dp)).
- iOS 26: `bluetoothHighQualityRecording` — полная полоса с некоторых AirPods, но только в режиме
  `default`, «isn't currently supported in the European Union», и «may increase input latency…
  isn't recommended for real-time communication usage»
  ([bluetoothHighQualityRecording](https://developer.apple.com/documentation/avfaudio/avaudiosession/categoryoptions-swift.struct/bluetoothhighqualityrecording),
  [WWDC25 251](https://developer.apple.com/videos/play/wwdc2025/251/)).
- Подавление эха даёт только голосовая обработка ввода-вывода
  (`AVAudioEngine` `setVoiceProcessingEnabled`, iOS 13+); режим `voiceChat` сам её не включает
  ([voiceChat](https://developer.apple.com/documentation/avfaudio/avaudiosession/mode-swift.struct/voicechat),
  [setVoiceProcessingEnabled](https://developer.apple.com/documentation/avfaudio/avaudioionode/setvoiceprocessingenabled(_:))).
- Системный выбор микрофона — `AVInputPickerInteraction` (iOS 26)
  ([AVInputPickerInteraction](https://developer.apple.com/documentation/avkit/avinputpickerinteraction)).
- Пропавшее устройство — `oldDeviceUnavailable`; «Applications should respect this implicit
  privacy request and automatically pause playback»
  ([Responding to audio route changes](https://developer.apple.com/documentation/avfaudio/responding-to-audio-route-changes)).
- Кнопки гарнитуры в HFP приложению не приходят: «The system doesn't actual have any API an app
  can use to receive HFP commands (and never has)»
  (инженер DTS, [форум 761549](https://developer.apple.com/forums/thread/761549)).

Не подтверждено: какие модели AirPods дают полную полосу; что делает iOS, когда наушник вынули
из уха (а не отключили); доходит ли нажатие на ножку AirPods до приложения при открытом микрофоне.

Вывод — три режима звука, выбор в настройках Пульта, по умолчанию первый:

| Режим | Ввод | Вывод | Когда |
|---|---|---|---|
| **Разговор** (по умолчанию) | микрофон гарнитуры, HFP, голосовая обработка iOS | гарнитура, моно, узкая полоса | на ходу, руки свободны |
| **Качество** | AirPods в полной полосе (iOS 26+, не в ЕС), режим `default` | AirPods | где доступно и задержка устраивает — замер этапа 0 |
| **Телефон у рта** | микрофон iPhone | наушники A2DP, полное качество | телефон в руке |

- То же ограничение HFP знает и рабочий стол (`docs/VOICE.md`, «Наушники и
  Bluetooth-гарнитуры»): голос помощника в гарнитуре на ходу будет «телефонного» качества.
  Это свойство Bluetooth Classic, не Пульта.
- Наушники пропали посреди разговора — речь ставится на паузу, **на динамик телефона сама не
  переходит** (чужие уши); человек продолжает нажатием.
- Управление с гарнитуры (ножка AirPods) в MVP не обещаем.

## 4. Прерывания: звонок, Siri, будильник

Подтверждено:

- iOS 27 изменила модель: вместо пары «началось/кончилось» — события жизни сессии
  `didBecomeInactiveNotification` и `resumptionRecommendationNotification`; старое
  `interruptionNotification` остаётся для iOS 26 и ниже
  ([Handling audio interruptions](https://developer.apple.com/documentation/avfaudio/handling-audio-interruptions)).
- В старой модели конец прерывания не гарантирован, а принятый звонок может усыпить приложение
  ([Audio Session Programming Guide, архив](https://developer.apple.com/library/archive/documentation/Audio/Conceptual/AudioSessionProgrammingGuide/HandlingAudioInterruptions/HandlingAudioInterruptions.html)).
- Во время телефонного звонка сессию не включить
  ([setActive](https://developer.apple.com/documentation/avfaudio/avaudiosession/setactive(_:options:))).
- Баннер входящего звонка можно не считать прерыванием, пока звонок не принят
  (`setPrefersNoInterruptionsFromSystemAlerts`, iOS 14.5+).
- После сброса медиаслужб всё пересоздаётся, а запись возобновляется только по действию человека
  ([mediaServicesWereResetNotification](https://developer.apple.com/documentation/avfaudio/avaudiosession/mediaserviceswereresetnotification)).

Не подтверждено: сможет ли приложение в фоне само вернуть запись после конца принятого звонка.

Вывод: принятый звонок = разговор с Диспетчером **на паузе до возвращения человека**. Телефон
сразу говорит службе «прервано: звонок»; служба ведёт себя как при «выключи микрофон» — ответы
не звучат и остаются в чате, непрослушанное помечается (`Request::Unheard`). Продолжает разговор
человек, вернувшись в приложение: сможет ли приложение само вернуть запись в фоне после
звонка, не подтверждено (и начать запись из фона нельзя), поэтому на это не рассчитываем.

## 5. Сеть: Wi‑Fi ↔ сотовая, сон приложения

Подтверждено:

- Для своего протокола Apple советует QUIC и Network.framework
  ([TN3151](https://developer.apple.com/documentation/technotes/tn3151-choosing-the-right-networking-api)).
- Миграция соединения между сетями — по запросу: `multipathServiceType = .handover` в
  `NWParameters` ([WWDC22 10078](https://developer.apple.com/videos/play/wwdc2022/10078/)).
  Иначе — «try establishing a new connection. Once that new connection is ready, cancel the
  original» ([betterPathUpdateHandler](https://developer.apple.com/documentation/network/nwconnection/betterpathupdatehandler)).
- У спящего приложения система может отнять сокеты
  ([TN2277, архив](https://developer.apple.com/library/archive/technotes/tn2277/_index.html)).
- Доступ к устройству в своей сети Wi‑Fi требует разрешения «Локальная сеть»
  (`NSLocalNetworkUsageDescription`); сотовая сеть и VPN — нет; в фоне без выданного разрешения
  запрос молча отклоняется
  ([TN3179](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)).
- Встроить свой VPN в приложение — значит Packet Tunnel Provider, а он в системе один:
  «only one NEPacketTunnelProvider can run on the system at one time»
  (инженер DTS, [форум 675507](https://developer.apple.com/forums/thread/675507)).
- Режим экономии данных виден как `NWPath.isConstrained`.

Не подтверждено: мигрирует ли QUIC в Network.framework сам, без `.handover`, и нужно ли для
`.handover` отдельное разрешение (entitlement) multipath.

Вывод: связь строится в расчёте на **переподключение, а не на вечное соединение**: у разговора
есть id и счётчики принятого в обе стороны, новое соединение продолжает с них
([`transport.md`](transport.md), «Переподключение»). Миграция QUIC — ускорение, когда работает.
Свой VPN внутрь приложения не встраиваем: он вытеснил бы VPN пользователя.

## 6. Ключи и подтверждение личности

Подтверждено:

- Secure Enclave хранит только ключи P‑256 (и постквантовые ML‑KEM/ML‑DSA), ключ не извлекается,
  доступ настраивается флагами
  ([Protecting keys with the Secure Enclave](https://developer.apple.com/documentation/security/protecting-keys-with-the-secure-enclave),
  [SecureEnclave](https://developer.apple.com/documentation/cryptokit/secureenclave)).
- `userPresence` — биометрия или код; `biometryCurrentSet` — только нынешний набор лиц/пальцев
  ([SecAccessControlCreateFlags](https://developer.apple.com/documentation/security/secaccesscontrolcreateflags)).
- `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly` — доступно в фоне после первой
  разблокировки, не переносится на другое устройство
  ([документация](https://developer.apple.com/documentation/security/ksecattraccessibleafterfirstunlockthisdeviceonly)).
- LocalAuthentication сам даёт только «да/нет» — подтверждение надо привязывать к операции
  ключом ([LocalAuthentication](https://developer.apple.com/documentation/localauthentication)).
- App Attest подтверждает подлинность экземпляра приложения через серверы Apple, не переживает
  переустановку ([Establishing your app's integrity](https://developer.apple.com/documentation/devicecheck/establishing-your-app-s-integrity)).
- Passkeys требуют связанного домена — у домашнего компьютера его нет.

Вывод: у телефона три ключа. **Ключ связи** — Ed25519 для iroh, в связке iOS (в Secure
Enclave такой не положить: там только P‑256), доступен после первой разблокировки. **Ключ
устройства** — P‑256 в Secure Enclave, без биометрии: вторая подпись входа, чтобы копия
связки без самого телефона не входила. **Ключ решений** — P‑256 в Secure Enclave под Face ID /
Touch ID: им подписывается каждый ответ на опасное разрешение. Подробно —
[`transport.md`](transport.md), «Привязка телефона и ключи». App Attest и
passkeys не используем. Третье — сохранённый пароль Linux для удалённого входа: это запись
связки ключей, не ключ Secure Enclave ([`login.md`](login.md), §7).

## 7. Чего нет

- Боковая кнопка iPhone для стороннего голосового помощника — только в Японии (iOS 26.2+)
  ([Apple, Japan](https://developer.apple.com/support/app-distribution-in-japan/)). В остальных
  странах быстрый вход — ярлык на кнопке действия, виджет экрана блокировки, Live Activity.
  Работу ярлыка с кнопки действия исследование по документации не проверило — проверка этапа 0.
- CarPlay: категория голосовых разговорных приложений есть с iOS 26.4
  ([CarPlay](https://developer.apple.com/carplay/)), с правилом «микрофон только пока голос
  действительно используется». Не MVP; записано как возможное продолжение.

## 8. Устройство приложения

Предложение. Swift, SwiftUI, одна цель приложения и три расширения. Модули — пакеты Swift с
той же дисциплиной, что крейты NovaOS: один модуль — одна ответственность, чистое ядро,
ввод-вывод — тонкий адаптер.

Что где: в Swift — только то, что есть у одной iOS; связь, протокол, Opus, буфер и счёт
услышанного, очередь загрузок — в общем ядре на Rust `nova-phone-core` через UniFFI
([`transport.md`](transport.md), §4). В Swift нет ни сокетов, ни Opus.

| Модуль Swift | Что делает | Что берёт из ядра |
|---|---|---|
| `Core` | обёртка UniFFI над `nova-phone-core`: события и команды для остальных модулей | всё: соединение, вход ключами, переподключение, протокол |
| `Keys` | ключи Secure Enclave и связки, подписи (обратным вызовом для ядра), сохранённый пароль Linux | — |
| `Audio` | аудиосессия, маршруты, прерывания, голосовая обработка; `AVAudioEngine` отдаёт ядру PCM микрофона и играет PCM из ядра | Opus, буфер воспроизведения, счёт услышанного, детектор голоса |
| `Talk` | экран разговора: с кем, состояние («Слушаю», «Думаю», «Говорю», «Пауза», «Нет связи»), последние реплики | события `nova-talkd`; сам ничего не решает |
| `Login` | состояние компьютера, экран входа, «Запереть», «Завершить сеанс» | запросы `state`, `login`, `lock`, `logout` |
| `Inbox` | «Ждут вас»: разрешения, вопросы, вопросы словами; ответ с подписью | — |
| `Tasks` | задачи и чаты: список, состояние, журнал чата, текстовое сообщение | — |
| `Media` | камера, выбор из медиатеки и Файлов, экспорт видео | очередь загрузок с возобновлением |
| `Pairing` | привязка по QR, список «мои компьютеры» | — |
| `Push` | регистрация APNs, разбор уведомлений | — |

Расширения: Share Extension («Поделиться» → Диспетчеру), Notification Service Extension
(расшифровка уведомлений, этап 4), Widget/Live Activity (состояние разговора и задач).

Правило «ничего не работает вхолостую» действует и здесь: вне разговора приложение не держит
соединения в фоне и ничего не опрашивает; новости приносит push, состояние — запрос при открытии.

Где живёт код: **предложение** — каталог `ios/` в этом же репозитории (протокол и образцы рядом
с Rust-стороной, один PR меняет обе), сборка и тесты — на Mac-раннере, который уже есть
(`docs/CI-MAC.md`). Распространение для своей машины — личная сборка через Xcode или TestFlight.
Push, TestFlight и Share Extension с App Group требуют платной программы разработчиков Apple —
это внешняя платная услуга, **решение о ней за пользователем** (см. «Открытые решения» в
`docs/PHONE.md`).
