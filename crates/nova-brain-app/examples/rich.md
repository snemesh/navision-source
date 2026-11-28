## Твои проекты

В `~/projects` нашлось **5 проектов**. Самый живой — *NovaOS*: 14 коммитов за неделю, ***сборка зелёная***. Подробности — в [README на GitHub](https://github.com/snemesh/navision-source) и в /home/user/projects/NovaOS/ARCHITECTURE.md:12.

| Проект | Язык | Последний коммит | Состояние | Заметки |
|:---|:---:|---:|:---|:---|
| **NovaOS** | Rust | сегодня, 14:02 | сборка проходит | Оболочка рабочего стола: компоновщик на Smithay, свои приложения и System Brain поверх Claude Code и Codex |
| agno-playground | Python | 3 дня назад | 2 теста падают | Эксперименты с агентами Agno; `pytest tests/ -x` падает на сетевых тестах |
| dotfiles | Shell | неделю назад | в порядке | Настройки zsh, tmux и nvim, ставятся скриптом `./install.sh` |
| site | TypeScript | месяц назад | заброшен | Лендинг на Astro, домен истекает 12 ноября |
| kingston-backup | Bash | 2 месяца назад | в порядке | Резервная копия на диск Kingston по cron, лог в /var/log/kingston-backup.log |

### Что сделать дальше

1. Починить тесты в **agno-playground**
   - отключить сетевые тесты флагом `--no-network`
   - обновить `agno` до 1.4
     - проверить совместимость: ~~Python 3.10~~ Python 3.12
2. Продлить домен для *site* — это пять минут
3. Решить, нужен ли ещё `kingston-backup`

- [x] Просканировать `~/projects`
- [x] Собрать статистику git
- [ ] Почистить старые ветки в NovaOS

> Подсказка: попроси «покажи изменения в NovaOS за неделю» — я соберу дифф и короткую сводку.
>
> > Вложенная цитата тоже работает.

---

#### Как я считал

Список проектов — это папки с `.git` внутри:

```rust
/// Папки с проектами: в них есть `.git`.
fn scan(root: &Path) -> io::Result<Vec<Project>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.join(".git").is_dir() {
            out.push(Project::open(&path)?); // не больше 42 проектов
        }
    }
    Ok(out)
}
```

```python
import subprocess

def last_commit(repo: str) -> str:
    """Когда был последний коммит."""
    return subprocess.check_output(["git", "-C", repo, "log", "-1", "--format=%cr"], text=True).strip()
```

```bash
# репозитории с несохранёнными изменениями
for d in ~/projects/*/; do
  if [ -n "$(git -C "$d" status --porcelain)" ]; then echo "$d"; fi
done
```

```json
{"projects": 5, "active": "NovaOS", "languages": {"Rust": 1, "Python": 1, "Shell": 2, "TypeScript": 1}, "ok": true}
```

```diff
--- a/agno-playground/pyproject.toml
+++ b/agno-playground/pyproject.toml
@@ -3,2 +3,2 @@
-agno = "1.2.0"
+agno = "1.4.0"
 pytest = "8.3"
```

Коммиты за неделю:

```svg
<svg xmlns="http://www.w3.org/2000/svg" width="560" height="250" viewBox="0 0 560 250" font-family="Inter, sans-serif">
  <text x="24" y="30" font-size="15" font-weight="600" fill="#1B1D2E">Коммиты за 7 дней</text>
  <g stroke="#E3E6F2" stroke-width="1">
    <line x1="140" y1="52" x2="140" y2="222"/><line x1="240" y1="52" x2="240" y2="222"/><line x1="340" y1="52" x2="340" y2="222"/><line x1="440" y1="52" x2="440" y2="222"/>
  </g>
  <g font-size="12" fill="#5D6178" text-anchor="end">
    <text x="128" y="78">NovaOS</text><text x="128" y="112">agno-playground</text><text x="128" y="146">dotfiles</text><text x="128" y="180">site</text><text x="128" y="214">kingston-backup</text>
  </g>
  <g>
    <rect x="140" y="64" width="350" height="20" rx="5" fill="#4B5DDF"/>
    <rect x="140" y="98" width="150" height="20" rx="5" fill="#7F97F8"/>
    <rect x="140" y="132" width="75" height="20" rx="5" fill="#A68AF7"/>
    <rect x="140" y="166" width="25" height="20" rx="5" fill="#F28CB4"/>
    <rect x="140" y="200" width="25" height="20" rx="5" fill="#3FD0A4"/>
  </g>
  <g font-size="12" font-weight="600" fill="#1B1D2E">
    <text x="498" y="78">14</text><text x="298" y="112">6</text><text x="223" y="146">3</text><text x="173" y="180">1</text><text x="173" y="214">1</text>
  </g>
</svg>
```

Карточка для README:

```html
<div style="font-family: Inter, sans-serif; padding: 24px; border-radius: 16px; background: linear-gradient(160deg, #7F97F8, #4B5DDF); color: white; max-width: 360px">
  <h2 style="margin: 0 0 8px">NovaOS</h2>
  <p style="margin: 0">14 коммитов за неделю · сборка проходит</p>
</div>
```

Как устроен Помощник:

```mermaid
graph LR
  A[nova-brain] -->|сокет| B(nova-agentd)
  B --> C{Claude Code}
  B --> D{Codex}
```

Если что-то из этого нужно сделать прямо сейчас — скажи, с чего начать.
