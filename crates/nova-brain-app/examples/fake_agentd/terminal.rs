// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The scene of «Терминал», with `--terminal`: session 12, «Терминал:
//! сборка», works in a folder of its own (in the temporary folder) that
//! has files of every kind `ls --color` paints — folders, a program, a
//! link, an archive, a picture — and `colors.sh`, which prints the 16
//! colours, the 256, truecolor and wide characters. Its agent left a
//! command running in a tab of its own, as an agent does: a keeper session
//! marked `brain:<folder>` running `tests.sh`, a stand-in for a long
//! `cargo test` that prints a line a second, then waits. The keeper is
//! the one beside this program's build (`target/release/nova-keeper`), or
//! `$NOVA_KEEPER`; the sessions' folder is the window's (`$NOVA_KEEP_DIR`).

use super::*;
use std::os::unix::fs::PermissionsExt;

const COLORS: &str = r#"#!/bin/sh
# The terminal's colours: the 16, the 256, truecolor, and wide characters.
for i in 0 1 2 3 4 5 6 7; do printf '\033[3%sm●\033[0m \033[9%sm●\033[0m ' $i $i; done; echo
i=16; while [ $i -lt 232 ]; do printf '\033[48;5;%sm \033[0m' $i; i=$((i+1)); done; echo
i=0; while [ $i -lt 64 ]; do printf '\033[48;2;%s;%s;200m \033[0m' $((i*4)) $((255-i*4)); i=$((i+1)); done; echo
printf '\033[1mжирный\033[0m \033[3mкурсив\033[0m \033[4mподчёркнутый\033[0m \033[7mинверсия\033[0m\n'
echo '漢字 かな 한글 👍 — широкие символы'
"#;

const TESTS: &str = r#"#!/bin/sh
# A stand-in for a long `cargo test`, as an agent leaves it running.
printf '\033]2;cargo test\007'
echo '   Compiling nova-brain v0.1.0'
sleep 1
echo '    Finished `test` profile in 9.84s'
echo 'running 4 tests'
for t in sessions_group_by_project chats_without_a_repo_are_the_system waiting_comes_first plan_counts_done; do
    sleep 1
    printf 'test tree::tests::%s ... \033[32mok\033[0m\n' $t
done
printf 'test result: \033[32mok\033[0m. 4 passed; 0 failed\n'
exec sleep 100000
"#;

pub(crate) fn with_terminal(w: &mut World) {
    let folder = std::env::temp_dir().join(format!("nova-brain-terminal-{}", std::process::id()));
    if let Err(e) = make_folder(&folder) {
        eprintln!("fake_agentd: cannot make {}: {e}", folder.display());
        return;
    }
    let cwd = folder.to_string_lossy().into_owned();
    w.sessions.insert(0, session(12, Provider::CLAUDE, &cwd, Some("claude-sonnet-4-5"), "Терминал: сборка", State::Idle));
    let items = vec![
        Item::user("Запусти тесты в фоне и покажи цвета терминала."),
        agent(Event::Text { id: "t1".into(), delta: "Тесты идут во вкладке «cargo test» панели «Терминал»; `./colors.sh` в первой вкладке покажет палитру.".into() }),
    ];
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: now_ms() + k as i64, item }).collect();
    w.journals.insert(12, journal);
    let keeper = std::env::var_os("NOVA_KEEPER").map(PathBuf::from).or_else(|| std::env::current_exe().ok()?.parent()?.parent().map(|d| d.join("nova-keeper")));
    let Some(keeper) = keeper.filter(|k| k.exists()) else {
        eprintln!("fake_agentd: no nova-keeper beside the build; the agent's tab is left out");
        return;
    };
    let tests: std::ffi::OsString = folder.join("tests.sh").into();
    match nova_keep::embed::spawn(&keeper, &nova_keep::dir(), &format!("brain:{cwd}"), &folder, &[tests]) {
        Ok(id) => eprintln!("fake_agentd: the agent's tab is keeper session {id}"),
        Err(e) => eprintln!("fake_agentd: the agent's tab did not start: {e}"),
    }
}

fn make_folder(folder: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder.join("src"))?;
    std::fs::create_dir_all(folder.join("target"))?;
    let script = |name: &str, text: &str| -> std::io::Result<()> {
        let path = folder.join(name);
        std::fs::write(&path, text)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
    };
    script("colors.sh", COLORS)?;
    script("tests.sh", TESTS)?;
    std::fs::write(folder.join("README.md"), "# Сцена терминала\n")?;
    std::fs::write(folder.join("src/main.rs"), "fn main() {}\n")?;
    std::fs::write(folder.join("logs.tar.gz"), [0x1f, 0x8b])?;
    std::fs::write(folder.join("shot.png"), [0x89, b'P', b'N', b'G'])?;
    let link = folder.join("latest");
    if std::fs::symlink_metadata(&link).is_err() {
        std::os::unix::fs::symlink("target", &link)?;
    }
    Ok(())
}
