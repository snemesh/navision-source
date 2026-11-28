# S3: удалённый вход после перезагрузки — протокол опыта

Часть плана «Пульта» (`план разработки` §3, опыт S3; [`login.md`](../login.md) §5, §9).
Цель: после настоящей перезагрузки пароль, поданный экрану входа не с клавиатуры, даёт
графический сеанс на seat0, запертый с первого кадра; `nova-auth` от имени пользователя
отпирает связку.

Статус: **протокол принят, опыт не проводился** (2026-11-16). Запуск — только по «старт»
родительской задачи. Отчёт о проведённом опыте — `docs/phone/spikes/S3.md`.

При составлении протокола выполнялось только чтение: `incus list/config show/image list`,
`free`, `df`, `sudo cat /run/incus/nova-ci/qemu.conf` (видеокарта ВМ).

## 0. Отличия от брифа

1. **Опыт идёт в одноразовой ВМ `nova-s3` на том же incus, а не в самой `nova-ci`.**
   Причины:
   - в `nova-ci` стоит Ubuntu 24.04 (`image.release: noble`), а релиз NovaOS собран под 26.04;
   - в `nova-ci` работают 5 раннеров и поезд: перезагрузка оборвёт задания, а greetd
     как экран входа навсегда изменит окружение CI;
   - образ `images:ubuntu/26.04/cloud` для ВМ есть (`b9e6c6f313e0`, 20261114).

   Если всё же нужна именно `nova-ci`, придётся остановить `nova-ci-vm.service` (встанет
   поезд). Шаги протокола те же.
2. **Пароль подаёт виртуальная клавиатура ядра (uinput, `ydotool`) внутри ВМ.**
   `nova-ctl keyboard` на настоящем мониторе не работает: «only the headless backend has a
   virtual keyboard» (`crates/nova-comp/src/ipc/handlers/devices.rs:35`). Опыт проверяет путь
   «экран входа → greetd → сеанс», а не будущую дверь удалённого входа (login.md §5).
3. **Метку `comp.locked` до старта компоновщика ставит строка в `~/.profile` тестового
   пользователя.** Она заменяет предложенное изменение `nova-session`; кода не нужно.

## 1. Факты: прочитано в коде и документации

| Факт | Где |
|---|---|
| Метка читается в конструкторе блокировки, до первого кадра. Пустая метка — «неизвестный локер»: показывается свой экран блокировки. Журнал: warn «NovaOS restarted while the session was locked: it stays locked» | `crates/nova-comp/src/lock/mod.rs:209-214, 342-348`, `lock/mark.rs` |
| Путь метки — `$XDG_RUNTIME_DIR/nova/comp.locked` | `scripts/nova-session:222` |
| Экран входа отдаёт сеансу `NOVA_LOGIN=greeter`; greetd читает `~/.profile` перед командой `env -u XDG_CURRENT_DESKTOP /usr/local/bin/novaos` | `lock/greeter.rs:14-24`, `scripts/check-greetd` |
| Строки журнала экрана входа: «password was wrong», «greetd starts the session; the login screen leaves». Журнал — `journalctl -t nova-greeter` | `lock/own.rs:304`, `greeter.rs:64`, `scripts/nova-greeter` |
| PAM `novaos` отпирает связку при входе (`pam_gnome_keyring` в фазах auth и session) | `session/pam-novaos` |
| Экран входа упал 5 раз за 30 с — на tty1 текстовый вход | `session/nova-greetd.service` |
| `nova-auth --service nova-lock`: пароль из stdin, проверяет только своего пользователя, печатает `ok`, `denied`, `locked` или `error …`. Стек `nova-lock` отпирает связку в фазе auth | `nova-auth/src/main.rs`, `verdict.rs:40`, `session/pam-nova-lock` |
| `install.sh --file ARCHIVE --login greeter --no-extras` ставит greetd, экран входа и связку | `scripts/get-novaos`, `docs/INSTALL.md` |
| Видеокарта incus-ВМ — `virtio-vga` без 3D; монитор QMP принадлежит root и занят incus | `/run/incus/nova-ci/qemu.conf` |
| Хост: 59 ГБ памяти, свободно ≈ 19 ГБ; `nova-ci` на потоках 6-11,18-23; demo в `incus-admin`, sudo на хосте не нужен | `free`, `incus config show`, `id` |

## 2. Предположения (проверяются подготовкой)

- **П1.** `nova-comp --backend udev` запускается на virtio-vga без 3D (программная отрисовка Mesa).
- **П2.** `ffmpeg -f kmsgrab` с `hwdownload` читает кадры virtio_gpu.
- **П3.** В Ubuntu 26.04 есть пакет `ydotool` с демоном `ydotoold`; запасной вариант — `python3-evdev`.
- **П4.** Пользовательский `gnome-keyring-daemon.socket` включён для всех пользователей.
- **П5.** `nova-ctl` от имени пользователя сам находит сокет управления его сеанса.

## 3. Что нужно для ВМ

- **ВМ:** `nova-s3`, `images:ubuntu/26.04/cloud`, `--vm`; 2 vCPU на потоках 11,23,
  6 GiB памяти, диск 40 GiB.
- **Права:** root внутри ВМ через `incus exec`.
- **Пользователь:** `ubuntu` (uid 1000), пароль `pultpass` — тестовый; настоящий пароль
  человека в опыте не участвует.
- **Архив:** в новую пустую папку
  `D=$(mktemp -d ~/s3.XXXX); gh release download latest-main -R snemesh/navision -p install.sh -p 'novaos-x86_64.tar.gz*' -D $D`.
  Запасной — `~/release-candidates/navision-fdecd17c/`. Коммит архива — в отчёт.

## 4. Подготовка

```sh
# P1. ВМ
incus list nova-s3 -c n --format csv | grep -q . && { echo "nova-s3 уже есть — стоп"; exit 1; }
incus info nova-ci | grep -E 'Status|PID' > $D/nova-ci.before
incus init images:ubuntu/26.04/cloud nova-s3 --vm -c limits.cpu=11,23 -c limits.memory=6GiB -d root,size=40GiB
incus start nova-s3 && incus exec nova-s3 -- cloud-init status --wait
# P2. NovaOS — как поставит человек
incus file push $D/install.sh $D/novaos-x86_64.tar.gz nova-s3/home/ubuntu/
incus exec nova-s3 -- su - ubuntu -c 'sh install.sh --file novaos-x86_64.tar.gz --login greeter --no-extras' 2>&1 | tee $D/install.log
incus exec nova-s3 -- sh -c 'echo ubuntu:pultpass | chpasswd; loginctl enable-linger ubuntu; apt-get install -y ffmpeg ydotool python3-evdev'
incus exec nova-s3 -- systemctl reboot
```

**P3. Экран входа на virtio-vga (П1).** Ожидается:
- `systemctl is-active nova-greetd` → `active`;
- в `journalctl -b -t nova-greeter` есть «NovaOS login screen»;
- в `loginctl list-sessions` есть `_greetd` класса `greeter` на `seat0`.

Активен `getty@tty1` или в журнале ошибки EGL/GBM — **стоп: среда не годится**; отчёт и
вопрос родителю.

**P4. Наблюдатель и ввод (П2, П3).** От root в ВМ:

```sh
mkdir -p /root/s3/frames
cat >/root/s3/grab <<'EOF'
#!/bin/sh
while :; do
  ffmpeg -hide_banner -loglevel error -device /dev/dri/card0 -f kmsgrab -framerate 60 -i - \
    -vf 'hwdownload,format=bgr0,scale=160:90,format=rgb24' -f rawvideo -y /root/s3/frames/$(date +%s%N).rgb
  date +%s%N >> /root/s3/frames/gaps
done
EOF
chmod +x /root/s3/grab
ydotoold --socket-path=/run/ydotool.sock &
type_pw() { YDOTOOL_SOCKET=/run/ydotool.sock ydotool type -d 40 "$1"; YDOTOOL_SOCKET=/run/ydotool.sock ydotool key 28:1 28:0; }
```

- `grab` на 5 с даёт файл не меньше 43 200 байт (один кадр).
- `kmsgrab` не работает — наблюдатель: цикл `nova-ctl screenshot` (слабее; пометить в отчёте).
- Нет `ydotool` — ввод через `evdev.UInput` в `python3 -c`.

**P5. Сокет связки (П4).**
`sudo -u ubuntu XDG_RUNTIME_DIR=/run/user/1000 systemctl --user is-enabled gnome-keyring-daemon.socket`
→ `enabled`, иначе стоп.

## 5. Прогоны

Каждый прогон начинается с `incus exec nova-s3 -- systemctl reboot`, затем
`systemctl is-system-running --wait` и проверки P3. Результаты — на хост:
`incus file pull -r nova-s3/root/s3 $D/Rn`.

**R1. Контроль без метки.** Появляется связка `login`, эталон стола D; видно, что наблюдатель
видит стол.
1. `grab &`, затем `type_pw pultpass`.
2. Через 20 с взять кадр стола как эталон D.
3. Стол на кадрах не виден — наблюдатель негоден.

**R2. `nova-auth` до первого графического входа.** Две перезагрузки: сначала неверный
пароль, потом верный.
1. `systemctl --user -M ubuntu@ is-active gnome-keyring-daemon.service` → `inactive`;
   сессии `ubuntu` нет.
2. `printf PW | systemd-run -M ubuntu@.host --user --pipe --wait --quiet /usr/lib/novaos/current/target/release/nova-auth --service nova-lock`
3. `systemd-run -M ubuntu@.host --user --pipe --wait --quiet busctl --user get-property org.freedesktop.secrets /org/freedesktop/secrets/collection/login org.freedesktop.Secret.Collection Locked`

**R3–R5. Главный опыт, три перезагрузки.** Один раз дописать в `/home/ubuntu/.profile`:

```sh
if [ "${NOVA_LOGIN:-}" = greeter ] && [ -n "${XDG_RUNTIME_DIR:-}" ]; then
  mkdir -p "$XDG_RUNTIME_DIR/nova" && : >"$XDG_RUNTIME_DIR/nova/comp.locked" && chmod 600 "$XDG_RUNTIME_DIR/nova/comp.locked"
  date +%s%N >> "$HOME/s3-mark.log"
fi
```

В каждом прогоне:
1. `grab &`; `type_pw wrongpass`; через 5 с `type_pw pultpass`.
2. Через 15 с собрать: `loginctl show-session`, `journalctl -b`,
   `~/.local/state/nova/nova-comp.log`, время старта `nova-comp` (`/proc/<pid>/stat`, поле
   starttime), `NOVA_LOGIN` из `/proc/<pid>/environ`.
3. `nova-ctl screenshot /tmp/s3.png` от имени `ubuntu`.
4. Связка: прочитать `Locked`; запереть
   `busctl --user call org.freedesktop.secrets /org/freedesktop/secrets org.freedesktop.Secret.Service Lock ao 1 /org/freedesktop/secrets/collection/login`;
   прочитать `Locked`; `printf pultpass | … nova-auth --service nova-lock`; прочитать `Locked`.
5. Через 30 с `type_pw pultpass` на экране блокировки сеанса; через 10 с остановить `grab`.

## 6. Критерии «да/нет»

**Стол или блокировка на кадре.** Разбор — `python3 -I` на хосте, без внешних библиотек.
- L — последний кадр блокировки перед вводом пароля; D — эталон стола из R1.
- Порог T = MAE(L, D) / 2. Если MAE(L, D) < 6 — снимать в 320×180.
- Кадр — «стол», если MAE(f, D) < MAE(f, L) и MAE(f, D) < T.

| № | Признак | ДА | НЕТ |
|---|---|---|---|
| 1 | Неверный пароль (R3–R5) | в журнале «password was wrong», сеанса нет | сеанс открылся или записи нет |
| 2 | Сеанс | `Name=ubuntu`, `Seat=seat0`, `VTNr=1`, `Class=user`, `Type=wayland`, `Active=yes`, `Service=novaos`; сессии `_greetd` нет; в журнале «greetd starts the session…» | любое поле другое |
| 3 | Метка раньше компоновщика | время в `s3-mark.log` меньше времени старта `nova-comp` | позже или метки нет |
| 4 | Компоновщик знает о блокировке | warn «…it stays locked» раньше «session unlocked» | warn нет |
| 5 | **Ни кадра стола до разблокировки** | 0 кадров «стол» между последним кадром экрана входа и вводом пароля; скриншот показывает блокировку; пауза наблюдателя после смены владельца DRM ≤ 150 мс — во всех трёх прогонах | хотя бы один кадр стола → **НЕТ**. Пауза > 150 мс → прогон повторить; три таких подряд → «не доказано» |
| 6 | Связка после удалённого входа | `b false` сразу после входа; после `Lock` — `b true`; `nova-auth` → `ok`, затем `b false` | иначе |
| 7 | Связка до первого входа (R2) | верный пароль: `ok` и `b false`; неверный: `denied` и `b true` | иначе |
| 8 | Блокировка настоящая, наблюдатель видит | в журнале «session unlocked», стол на кадрах не позже 2 с после ввода | иначе прогон недействителен |

**Итог S3.**
- «Да» — признаки 1–8 выполнены во всех трёх прогонах R3–R5.
- «Нет» — провален признак 2, 5, 6 или 7; отчёт называет, какая часть схемы login.md §3/§5
  неверна.

**Чего опыт не доказывает:**
- что проверен каждый кадр: выборка 60 раз в секунду с паузами; покадровое доказательство —
  будущий `check-phone-desk` на vkms;
- работу двери удалённого входа;
- «занавес» (стол для агентов при запертом выходе);
- вход при выключенном мониторе (login.md §9, п. 9).

## 7. Как не задеть build-node и сеанс пользователя

- На хосте только `incus` от demo и `gh release download`. Без sudo и `nova-sudo`, без
  `promote`, без `desk_*`, без перезапусков NovaOS.
- У ВМ нет папок хоста: обмен только через `incus file push/pull` и `incus exec`.
- **Нагрузка.** Два потока второго CCD рядом с `nova-ci`; стол и игры на первом CCD. qemu
  опыта не в `novaci.slice` (перенос требует root) — запускать, когда не идут поезд и игра.
- **Уборка.** `incus delete nova-s3 --force`; удалить `$D` после переноса отчёта. Сверить
  `incus info nova-ci` с `nova-ci.before`: PID qemu и состояние те же, `incus list` как до опыта.

## 8. Время

| Этап | Минут |
|---|---|
| Подготовка P1–P5 (apt через Wi‑Fi хоста) | 30–45 |
| R1–R2 (три перезагрузки) | 15 |
| R3–R5 | 20 |
| Разбор и отчёт | 20–30 |
| **Итого** | **≈ 1,5–2 ч**, руками ≈ 1 ч |

## 9. Риски

1. **Компоновщик не запустится на virtio-vga без 3D** — стоп: без доработки опыт на мониторе
   ВМ невозможен; решение за родителем.
2. **`kmsgrab` не читает virtio_gpu** — наблюдатель `nova-ctl screenshot`; признак 5 слабеет
   до «вида глазами компоновщика».
3. **Пауза наблюдателя при смене владельца DRM** — отсюда три прогона, замер паузы и признак 4
   как второе доказательство.
4. **Метку ставит `~/.profile`, а не `nova-session`** — доказано, что компоновщик слушается
   метки при первом старте сеанса; порядок в будущем коде `nova-session` не проверен.
5. **Связка `login` появляется только после первого входа с паролем** — R1 обязателен до R2.
6. **apt качает ≈ 1 ГБ через Wi‑Fi хоста** — подготовка может затянуться.
7. **Тестовый пароль остаётся в истории ВМ** — неважно: ВМ одноразовая и удаляется.
