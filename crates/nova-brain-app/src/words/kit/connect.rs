// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Настроить» says about «Подключения»: Telegram's row and its steps.

nova_words::phrases! {
    pub fn group() { ru: "Подключения", en: "Connections", uk: "Підключення", sk: "Pripojenia" }
    pub fn telegram() { ru: "Telegram", en: "Telegram", uk: "Telegram", sk: "Telegram" }
    pub fn about() {
        ru: "ваш аккаунт: читать чаты, отвечать с подтверждением",
        en: "your account: read chats, reply after you confirm",
        uk: "ваш акаунт: читати чати, відповідати з підтвердженням",
        sk: "váš účet: čítať chaty, odpovedať po potvrdení",
    }
    pub fn checking() { ru: "Проверяю…", en: "Checking…", uk: "Перевіряю…", sk: "Kontrolujem…" }
    pub fn connected_as(who: &str) { ru: "Подключено: {who}", en: "Connected: {who}", uk: "Підключено: {who}", sk: "Pripojené: {who}" }
    pub fn connected() { ru: "Подключено", en: "Connected", uk: "Підключено", sk: "Pripojené" }
    pub fn connect() { ru: "Подключить", en: "Connect", uk: "Підключити", sk: "Pripojiť" }
    pub fn sign_in() { ru: "Войти", en: "Sign in", uk: "Увійти", sk: "Prihlásiť" }
    pub fn disconnect() { ru: "Отключить", en: "Disconnect", uk: "Відключити", sk: "Odpojiť" }
    pub fn really_disconnect() { ru: "Точно отключить?", en: "Disconnect it?", uk: "Точно відключити?", sk: "Naozaj odpojiť?" }
    pub fn also_connected(names: &str) {
        ru: "Подключено через claude.ai: {names}.",
        en: "Connected through claude.ai: {names}.",
        uk: "Підключено через claude.ai: {names}.",
        sk: "Pripojené cez claude.ai: {names}.",
    }
    pub fn via_account() { ru: "через claude.ai", en: "through claude.ai", uk: "через claude.ai", sk: "cez claude.ai" }
    pub fn cancel() { ru: "Отмена", en: "Cancel", uk: "Скасувати", sk: "Zrušiť" }
    pub fn next() { ru: "Дальше", en: "Next", uk: "Далі", sk: "Ďalej" }
    pub fn done() { ru: "Готово", en: "Done", uk: "Готово", sk: "Hotovo" }
    pub fn again() { ru: "Ещё раз", en: "Try again", uk: "Ще раз", sk: "Znova" }
    pub fn starting() { ru: "Запускаю tg…", en: "Starting tg…", uk: "Запускаю tg…", sk: "Spúšťam tg…" }
    pub fn checking_answer() { ru: "Проверяю в Telegram…", en: "Checking with Telegram…", uk: "Перевіряю в Telegram…", sk: "Overujem v Telegrame…" }

    pub fn sign_title() {
        ru: "Вход в вашу базу знаний",
        en: "Sign in to your knowledge base",
        uk: "Вхід у вашу базу знань",
        sk: "Prihlásenie do vašej databázy",
    }
    pub fn sign_lead(at: &str) {
        ru: "Открылся браузер: войдите в {at} и нажмите «Разрешить». Приложение tg получит там свой ключ Telegram, и сразу появится QR-код.",
        en: "The browser opened: sign in to {at} and press «Allow». The tg app gets its Telegram key there, and the QR code comes at once.",
        uk: "Відкрився браузер: увійдіть у {at} і натисніть «Дозволити». Застосунок tg отримає там свій ключ Telegram, і одразу з'явиться QR-код.",
        sk: "Otvoril sa prehliadač: prihláste sa do {at} a stlačte «Povoliť». Aplikácia tg tam dostane svoj kľúč Telegramu a hneď príde QR kód.",
    }
    pub fn sign_once() {
        ru: "Нужно один раз на этом компьютере. Это не вход в Telegram: в Telegram вы войдёте телефоном по QR-коду.",
        en: "Needed once on this computer. This is not the Telegram sign-in: that is your phone and the QR code.",
        uk: "Потрібно один раз на цьому комп'ютері. Це не вхід у Telegram: у Telegram ви ввійдете телефоном за QR-кодом.",
        sk: "Treba raz na tomto počítači. Nie je to prihlásenie do Telegramu: to spravíte telefónom cez QR kód.",
    }
    pub fn open_again() { ru: "Открыть браузер ещё раз", en: "Open the browser again", uk: "Відкрити браузер ще раз", sk: "Otvoriť prehliadač znova" }
    pub fn by_hand() { ru: "Ввести ключ вручную", en: "Type the key instead", uk: "Ввести ключ вручну", sk: "Zadať kľúč ručne" }
    pub fn keys_title() { ru: "Ключ приложения Telegram", en: "Telegram app key", uk: "Ключ застосунку Telegram", sk: "Kľúč aplikácie Telegram" }
    pub fn keys_lead() {
        ru: "Это ключ приложения tg, а не вход в ваш аккаунт: без него Telegram не выдаёт QR-код. Сервер его не выдал, введите один раз.",
        en: "This is the tg app's key, not your account's sign-in: Telegram gives no QR code without it. The server gave none, type it once.",
        uk: "Це ключ застосунку tg, а не вхід у ваш акаунт: без нього Telegram не видає QR-код. Сервер його не видав, введіть один раз.",
        sk: "Toto je kľúč aplikácie tg, nie prihlásenie do účtu: bez neho Telegram nedá QR kód. Server ho nevydal, zadajte ho raz.",
    }
    pub fn keys_step1() {
        ru: "1. Откройте my.telegram.org и войдите номером телефона.",
        en: "1. Open my.telegram.org and sign in with your phone number.",
        uk: "1. Відкрийте my.telegram.org і увійдіть номером телефону.",
        sk: "1. Otvorte my.telegram.org a prihláste sa telefónnym číslom.",
    }
    pub fn keys_step2() {
        ru: "2. «API development tools» → скопируйте App api_id и App api_hash.",
        en: "2. «API development tools» → copy App api_id and App api_hash.",
        uk: "2. «API development tools» → скопіюйте App api_id і App api_hash.",
        sk: "2. «API development tools» → skopírujte App api_id a App api_hash.",
    }
    pub fn keys_mac() {
        ru: "Если tg уже работал на вашем Mac — это те же два значения (Связка ключей → «demo-knowledge TELEGRAM_API_ID» и «…HASH»).",
        en: "If tg already worked on your Mac, these are the same two values (Keychain → «demo-knowledge TELEGRAM_API_ID» and «…HASH»).",
        uk: "Якщо tg уже працював на вашому Mac — це ті самі два значення (Зв'язка ключів → «demo-knowledge TELEGRAM_API_ID» і «…HASH»).",
        sk: "Ak tg už bežal na vašom Macu, sú to tie isté dve hodnoty (Kľúčenka → «demo-knowledge TELEGRAM_API_ID» a «…HASH»).",
    }
    pub fn api_id() { ru: "App api_id", en: "App api_id", uk: "App api_id", sk: "App api_id" }
    pub fn api_hash() { ru: "App api_hash", en: "App api_hash", uk: "App api_hash", sk: "App api_hash" }
    pub fn open_site() { ru: "Открыть my.telegram.org ↗", en: "Open my.telegram.org ↗", uk: "Відкрити my.telegram.org ↗", sk: "Otvoriť my.telegram.org ↗" }

    pub fn qr_title() { ru: "Войдите с телефона", en: "Sign in from your phone", uk: "Увійдіть з телефона", sk: "Prihláste sa z telefónu" }
    pub fn qr_lead() {
        ru: "Как при входе в Telegram Desktop: этот компьютер станет вашим новым устройством.",
        en: "As when signing in to Telegram Desktop: this computer becomes a new device of yours.",
        uk: "Як під час входу в Telegram Desktop: цей комп'ютер стане вашим новим пристроєм.",
        sk: "Ako pri prihlásení do Telegram Desktop: tento počítač bude vaším novým zariadením.",
    }
    pub fn qr_step1() {
        ru: "1. Telegram на телефоне → Настройки",
        en: "1. Telegram on the phone → Settings",
        uk: "1. Telegram на телефоні → Налаштування",
        sk: "1. Telegram v telefóne → Nastavenia",
    }
    pub fn qr_step2() {
        ru: "2. Устройства → Подключить устройство",
        en: "2. Devices → Link Desktop Device",
        uk: "2. Пристрої → Підключити пристрій",
        sk: "2. Zariadenia → Pripojiť zariadenie",
    }
    pub fn qr_step3() {
        ru: "3. Наведите камеру на код",
        en: "3. Point the camera at the code",
        uk: "3. Наведіть камеру на код",
        sk: "3. Namierte fotoaparát na kód",
    }
    pub fn qr_renews() {
        ru: "Код обновляется сам каждые 30 с",
        en: "The code renews itself every 30 s",
        uk: "Код оновлюється сам кожні 30 с",
        sk: "Kód sa sám obnoví každých 30 s",
    }
    pub fn by_phone() {
        ru: "Войти по номеру телефона",
        en: "Sign in with a phone number",
        uk: "Увійти за номером телефону",
        sk: "Prihlásiť sa telefónnym číslom",
    }
    pub fn by_qr() { ru: "Войти по QR-коду", en: "Sign in with a QR code", uk: "Увійти за QR-кодом", sk: "Prihlásiť sa QR kódom" }

    pub fn phone_title() { ru: "Номер телефона", en: "Phone number", uk: "Номер телефону", sk: "Telefónne číslo" }
    pub fn phone_lead() {
        ru: "Номер аккаунта Telegram в международном виде, например +420 777 123 456.",
        en: "Your Telegram account's number in international form, e.g. +420 777 123 456.",
        uk: "Номер акаунта Telegram у міжнародному вигляді, наприклад +420 777 123 456.",
        sk: "Číslo účtu Telegram v medzinárodnom tvare, napríklad +420 777 123 456.",
    }
    pub fn code_title() { ru: "Код из Telegram", en: "The code from Telegram", uk: "Код із Telegram", sk: "Kód z Telegramu" }
    pub fn code_lead(phone: &str) {
        ru: "Telegram прислал код для {phone} — в приложение на другом вашем устройстве или в SMS.",
        en: "Telegram sent a code for {phone} — to the app on another device of yours, or by SMS.",
        uk: "Telegram надіслав код для {phone} — у застосунок на іншому вашому пристрої або в SMS.",
        sk: "Telegram poslal kód pre {phone} — do aplikácie na inom vašom zariadení alebo SMS.",
    }
    pub fn password_title() {
        ru: "Пароль двухэтапной проверки",
        en: "Two-step verification password",
        uk: "Пароль двоетапної перевірки",
        sk: "Heslo dvojstupňového overenia",
    }
    pub fn password_lead(hint: &str) {
        ru: "У аккаунта включён облачный пароль. Подсказка: «{hint}»",
        en: "The account has a cloud password. Hint: «{hint}»",
        uk: "В акаунта увімкнено хмарний пароль. Підказка: «{hint}»",
        sk: "Účet má heslo v cloude. Nápoveda: «{hint}»",
    }
    pub fn password_lead_bare() {
        ru: "У аккаунта включён облачный пароль.",
        en: "The account has a cloud password.",
        uk: "В акаунта увімкнено хмарний пароль.",
        sk: "Účet má heslo v cloude.",
    }
    pub fn password_note() {
        ru: "Пароль уходит только в Telegram и нигде не сохраняется.",
        en: "The password goes to Telegram only and is kept nowhere.",
        uk: "Пароль іде лише в Telegram і ніде не зберігається.",
        sk: "Heslo ide len do Telegramu a nikde sa neukladá.",
    }
    pub fn password() { ru: "Пароль", en: "Password", uk: "Пароль", sk: "Heslo" }

    pub fn done_title() { ru: "Telegram подключён", en: "Telegram is connected", uk: "Telegram підключено", sk: "Telegram je pripojený" }
    pub fn device(device: &str) { ru: "устройство «{device}»", en: "device «{device}»", uk: "пристрій «{device}»", sk: "zariadenie «{device}»" }
    pub fn agents_see() {
        ru: "Агенты увидят Telegram в новых чатах. Отправка от вашего имени — только после «Разрешить» в карточке «Спрашивает tg».",
        en: "Agents see Telegram in new chats. Sending in your name only after «Allow» on the «tg asks» card.",
        uk: "Агенти побачать Telegram у нових чатах. Надсилання від вашого імені — лише після «Дозволити» в картці «Питає tg».",
        sk: "Agenti uvidia Telegram v nových chatoch. Odoslanie vo vašom mene len po «Povoliť» na karte «Pýta sa tg».",
    }
    pub fn failed_title() { ru: "Не получилось подключить", en: "Could not connect", uk: "Не вдалося підключити", sk: "Pripojenie sa nepodarilo" }

    pub fn may_read() { ru: "Читать чаты и файлы", en: "Read chats and files", uk: "Читати чати й файли", sk: "Čítať chaty a súbory" }
    pub fn may_send() { ru: "Отправлять сообщения", en: "Send messages", uk: "Надсилати повідомлення", sk: "Posielať správy" }
    pub fn may_send_file() { ru: "Отправлять файлы", en: "Send files", uk: "Надсилати файли", sk: "Posielať súbory" }
    pub fn may_mark_read() { ru: "Отмечать прочитанным", en: "Mark as read", uk: "Позначати прочитаним", sk: "Označiť ako prečítané" }
    pub fn may_voice() {
        ru: "Голосовые → текст (Soniox)",
        en: "Voice messages → text (Soniox)",
        uk: "Голосові → текст (Soniox)",
        sk: "Hlasové správy → text (Soniox)",
    }
    pub fn level_allow() { ru: "без спроса", en: "without asking", uk: "без запиту", sk: "bez pýtania" }
    pub fn level_ask() { ru: "спрашивать каждый раз", en: "ask every time", uk: "питати щоразу", sk: "pýtať sa zakaždým" }
    pub fn level_deny() { ru: "запрещено", en: "never", uk: "заборонено", sk: "zakázané" }
    pub fn no_voice_key() { ru: "нет ключа", en: "no key", uk: "немає ключа", sk: "chýba kľúč" }
}
