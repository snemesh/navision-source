# Базовая линия «Настройки v2» (main `4efb5b7a`, 2026-11-15)

Снята до вливаний тредов работы «Настройки Navision по макету v2» (до PR #1618 и #1625)
одной release-сборкой main в слоте `scripts/nova-target run main`, headless на сервере
сборки при нагрузке ~3. План — [§28](../../test-plan/settings-v2.md).

| Файл | Что | Чем снято |
|---|---|---|
| `results.json` | статусы всех проверок §28 | `scripts/check-settings-v2 --skip-build --record --commit 4efb5b7a OUT` |
| `inventory.md` | **опись**: каждая страница обоих окон настроек — элемент, роль, действие; поля моделей; типы `nova-settings` | `scripts/check-settings-inventory --record DIR` |
| `inventory.json` | то же для сверки, и что находит поиск по каждому заголовку строки | там же |
| `source.json` | перечисления и структуры `crates/nova-settings/src` (43 перечисления, 288 вариантов; 56 структур, 325 полей) | `scripts/settings_source.py` |

Снимки каждой страницы в светлой и тёмной теме (39 + 39 PNG, 1920×1080) — не в git:
`/srv/scratch/claude-tmp/baseline/settings-v2/shots-{light,dark}/` на сервере сборки
(`--shots-to`). Снять заново: `scripts/check-settings-inventory --record DIR --shots-to DIR2 [--theme dark]`.

## Проверки

Все проверки Настроек на main **зелёные**:

| check | итог | с |
|---|---|---|
| `check-settings-app`, `check-settings-socket`, `check-settings-blink` | pass | 6, 6, 4 |
| `check-accounts`, `check-accounts-brain` (новая) | pass | 9, 1 |
| `check-bluetooth`, `check-sound-programs`, `check-wifi`, `check-outputs` | pass | 4, 13, 14, 17 |
| `check-voice-settings`, `check-key-repeat`, `check-tiling-layouts` | pass | 120, 45, 67 |
| `check-settings-inventory` светлая и тёмная (новая) | pass | 224, 229 |
| `check-settings-nav` (новая) | skip — ждёт «Каркас» (`focus`, `power` в реестре) | — |
| `check-key-access` | нет — приносит тред «Клавиатура» | — |

## Что на main уже не так (не регрессии тредов)

- **#1643** — окно «Настройки Помощника» невидимо для `nova-ctl hits`: приложение сообщает
  хиты под app id `nova-settings`. Опись окна Помощника пуста; его страницы описаны по
  системному окну (на main они там же, под «Помощником»). После решения 4 (Помощник только в
  своём окне) это станет потерей для агентов: починка нужна до вливания «Каркаса».
  `check-settings-inventory` пишет `known … (#1643)` и не проверяет страницы этого окна,
  пока все они пусты.
- **#1645** — переключатель «Полный доступ к системе» в headless-копии меняет настоящую
  машину (`nova-sudo`). Найдено, когда первая версия описи нажала его: на build-node
  полный доступ выключился в 06:26. Сценарий его больше не нажимает (`NO_PRESS`).
- Поиск по «Wi‑Fi» (дефис U+2011) не проверяется: headless-клавиатура его не набирает;
  остальные 87 заголовков строк поиск находит.
