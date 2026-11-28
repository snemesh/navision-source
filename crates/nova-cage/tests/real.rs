// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The cage for real: bubblewrap around a shell, on a made-up home and
//! runtime folder. Skipped where bubblewrap is not installed or may not
//! make a namespace (a container, or a CI runner whose kernel keeps user
//! namespaces from unprivileged programs), or is older than its overlays.

use nova_cage::{bwrap, Cage};
use std::{fs, path::Path, process::Command};

/// A home with a key and a shell startup file, a runtime folder with the
/// agent folder and a socket that must stay out of reach.
fn world(root: &Path) -> Cage {
    let home = root.join("home");
    let runtime = root.join("run");
    fs::create_dir_all(home.join(".ssh")).unwrap();
    fs::write(home.join(".ssh/id_ed25519"), "SECRET").unwrap();
    fs::write(home.join(".bashrc"), "# rc\n").unwrap();
    fs::create_dir_all(home.join("projects/x")).unwrap();
    fs::create_dir_all(home.join(".claude/projects")).unwrap();
    fs::create_dir_all(home.join(".claude/hooks")).unwrap();
    fs::write(home.join(".claude/settings.json"), "{}").unwrap();
    fs::write(home.join(".claude/.credentials.json"), "login 1").unwrap();
    fs::create_dir_all(home.join(".docker")).unwrap();
    fs::write(home.join(".docker/config.json"), "TOKEN").unwrap();
    fs::create_dir_all(runtime.join("nova/agent")).unwrap();
    fs::write(runtime.join("nova/agent/comp.sock"), "").unwrap();
    fs::write(runtime.join("nova/agent.sock"), "").unwrap();
    Cage {
        home: home.clone(),
        runtime: runtime.clone(),
        hidden: vec![],
        seen: vec![],
        frozen: vec![],
        writable: vec![],
        runtime_writable: vec![],
        reach: vec![runtime.join("nova/agent")],
        env: vec![("CAGED".into(), "yes".into())],
        unset: vec!["DBUS_SESSION_BUS_ADDRESS".into()],
    }
}

/// Runs `script` in the cage: its exit code and output.
fn inside(cage: &Cage, script: &str) -> (i32, String) {
    let prefix = cage.prefix();
    let out = Command::new(&prefix[0]).args(&prefix[1..]).args(["sh", "-c", script]).current_dir(cage.home.join("projects/x")).env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/x").output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
}

/// Bubblewrap is here, may make a namespace and has overlays (0.10 and
/// newer: Ubuntu 24.04 has 0.9, where a namespace may still be allowed).
fn bwrap_works() -> bool {
    let out = Command::new(bwrap()).args(["--ro-bind", "/", "/", "true"]).output();
    match out {
        Ok(out) if out.status.success() => {
            let help = Command::new(bwrap()).arg("--help").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
            if help.contains("--overlay-src") {
                return true;
            }
            eprintln!("skipped: this bubblewrap has no --overlay-src (the cage's home is an overlay)");
            false
        }
        Ok(out) => {
            eprintln!("skipped: bubblewrap may not make a namespace here: {}", String::from_utf8_lossy(&out.stderr).trim());
            false
        }
        Err(e) => {
            eprintln!("skipped: no {}: {e}", bwrap());
            false
        }
    }
}

#[test]
fn a_caged_shell_sees_what_it_may() {
    if !bwrap_works() {
        return;
    }
    let root = std::env::temp_dir().join(format!("nova-cage-real-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let cage = world(&root);
    let h = cage.home.display();
    let r = cage.runtime.display();

    let (code, out) = inside(&cage, &format!("cat {h}/.ssh/id_ed25519; ls -A {h}/.ssh | wc -l"));
    assert!(!out.contains("SECRET") && out.lines().any(|l| l.trim() == "0"), "the key is gone: {code} {out}");

    let _ = inside(&cage, &format!("echo evil >> {h}/.bashrc"));
    assert_eq!(fs::read_to_string(cage.home.join(".bashrc")).unwrap(), "# rc\n", "the startup file never changes outside");
    // Replaced outside the way Claude Code and editors do (a new file
    // renamed over it): still not the agent's to change.
    fs::write(cage.home.join(".bashrc.new"), "# rc 2\n").unwrap();
    fs::rename(cage.home.join(".bashrc.new"), cage.home.join(".bashrc")).unwrap();
    let _ = inside(&cage, &format!("echo evil >> {h}/.bashrc"));
    assert_eq!(fs::read_to_string(cage.home.join(".bashrc")).unwrap(), "# rc 2\n");
    let _ = inside(&cage, &format!("echo evil > {h}/.bash_profile"));
    assert!(!cage.home.join(".bash_profile").exists(), "a missing startup file is not made outside either");

    let _ = inside(&cage, &format!("mkdir -p {h}/.config/autostart/x"));
    assert!(!cage.home.join(".config/autostart/x").exists(), "no autostart entry is made outside");

    // Deeper down the same: Claude Code's settings, replaced outside by a
    // rename while the agent works, stay out of its reach; a hidden file
    // stays hidden; its login and conversations stay shared.
    let settings = cage.home.join(".claude/settings.json");
    let go = cage.home.join("projects/x/go");
    // A cage that is up already when the files are replaced: a fresh one
    // would mount the new files anew.
    let prefix = cage.prefix();
    let script = format!("touch {h}/projects/x/ready; while [ ! -e {h}/projects/x/go ]; do sleep 0.02; done; echo evil > {h}/.claude/settings.json; cat {h}/.docker/config.json; true");
    let caged = Command::new(&prefix[0]).args(&prefix[1..]).args(["sh", "-c", &script]).current_dir(cage.home.join("projects/x")).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let ready = cage.home.join("projects/x/ready");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready.exists() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    fs::write(cage.home.join(".claude/settings.json.new"), "{\"v\":2}").unwrap();
    fs::rename(cage.home.join(".claude/settings.json.new"), &settings).unwrap();
    fs::write(cage.home.join(".docker/config.json.new"), "TOKEN 2").unwrap();
    fs::rename(cage.home.join(".docker/config.json.new"), cage.home.join(".docker/config.json")).unwrap();
    fs::write(&go, "").unwrap();
    let out = caged.wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert_eq!(fs::read_to_string(&settings).unwrap(), "{\"v\":2}", "still frozen after a rename outside: {out}");
    assert!(!out.contains("TOKEN"), "a hidden file in a sealed folder stays hidden: {out}");
    let _ = inside(&cage, &format!("echo evil > {h}/.claude/hooks/run.sh"));
    assert!(!cage.home.join(".claude/hooks/run.sh").exists(), "no hook is made outside");
    let (code, out) = inside(&cage, &format!("echo 'login 2' > {h}/.claude/.credentials.json && echo talk > {h}/.claude/projects/t.jsonl"));
    assert_eq!(code, 0, "{out}");
    assert_eq!(fs::read_to_string(cage.home.join(".claude/.credentials.json")).unwrap(), "login 2\n", "a refreshed login is the user's");
    assert_eq!(fs::read_to_string(cage.home.join(".claude/projects/t.jsonl")).unwrap(), "talk\n");

    let (code, out) = inside(&cage, &format!("echo made > {h}/projects/x/file && cat {h}/projects/x/file"));
    assert_eq!((code, out.trim()), (0, "made"), "the work folder is writable");
    assert_eq!(fs::read_to_string(cage.home.join("projects/x/file")).unwrap(), "made\n");

    let (_, out) = inside(&cage, &format!("ls -A {r}; ls -A {r}/nova; ls -A {r}/nova/agent"));
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["nova", "agent", "comp.sock"], "only the agent folder is reached");

    let (_, out) = inside(&cage, "ls /proc | grep -c '^[0-9]'");
    assert!(out.trim().parse::<u32>().unwrap() < 10, "only its own processes: {out}");

    let (_, out) = inside(&cage, "echo $CAGED; echo ${DBUS_SESSION_BUS_ADDRESS:-none}");
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["yes", "none"]);

    let (_, out) = inside(&cage, "ls /dev/input /dev/uinput 2>&1 | head -2");
    assert!(out.contains("No such file"), "no input devices: {out}");

    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_sandbox_copys_cage_lives_in_its_home_and_only_sees_the_users() {
    // #704: `~` of a sandbox copy's agent is the copy's home; the user's
    // own is read-only, its key hidden, its login shared.
    if !bwrap_works() {
        return;
    }
    let root = std::env::temp_dir().join(format!("nova-cage-seen-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let user = world(&root);
    let own = user.home.join(".local/state/nova-sandbox/t/home");
    fs::create_dir_all(own.join("projects/x")).unwrap();
    fs::write(own.join("mine"), "").unwrap();
    let cage = Cage { home: own.clone(), seen: vec![user.home.clone()], env: vec![("HOME".into(), own.display().to_string())], ..user.clone() };
    let u = user.home.display();
    let (_, out) = inside(&cage, "ls ~");
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["mine", "projects"], "the copy's home: {out}");
    let (_, out) = inside(&cage, &format!("cat {u}/.ssh/id_ed25519; cat {u}/.docker/config.json; echo x > {u}/projects/x/f; echo done"));
    assert!(!out.contains("SECRET") && !out.contains("TOKEN") && out.contains("done"), "{out}");
    assert!(!user.home.join("projects/x/f").exists(), "the user's home is read-only");
    let (code, out) = inside(&cage, &format!("echo 'login 3' > {u}/.claude/.credentials.json"));
    assert_eq!(code, 0, "{out}");
    assert_eq!(fs::read_to_string(user.home.join(".claude/.credentials.json")).unwrap(), "login 3\n", "the login stays shared");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn nothing_made_right_in_the_home_is_lost_silently() {
    // #845: an agent working in `~` wrote `~/report.md`, was told the file
    // was made, and the file was gone with the cage (the home's own files
    // were a temporary overlay). Now making one fails, so the agent knows
    // and saves it in a folder; the folders are written for real.
    if !bwrap_works() {
        return;
    }
    let root = std::env::temp_dir().join(format!("nova-cage-lost-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let cage = world(&root);
    fs::create_dir_all(cage.home.join("Documents")).unwrap();
    let h = cage.home.display();
    let (code, out) = inside(&cage, &format!("echo text > {h}/report.md"));
    assert!(code != 0 && out.contains("Read-only"), "the write is refused, not swallowed: {code} {out}");
    assert!(!cage.home.join("report.md").exists());
    let (code, out) = inside(&cage, &format!("mkdir {h}/app"));
    assert!(code != 0 && out.contains("Read-only"), "a folder too: {code} {out}");
    let (code, out) = inside(&cage, &format!("echo text > {h}/Documents/report.md && echo text > {h}/projects/x/report.md"));
    assert_eq!(code, 0, "{out}");
    assert_eq!(fs::read_to_string(cage.home.join("Documents/report.md")).unwrap(), "text\n", "a folder of the home is the user's");
    let (code, out) = inside(&cage, &format!("echo evil >> {h}/.bashrc"));
    assert!(code != 0 && out.contains("Read-only"), "a startup file is refused as well: {code} {out}");
    assert_eq!(fs::read_to_string(cage.home.join(".bashrc")).unwrap(), "# rc\n");
    let (_, out) = inside(&cage, &format!("ls -A {h}/.ssh | wc -l; cat {h}/.docker/config.json; echo done"));
    assert!(out.contains("done") && !out.contains("TOKEN"), "the rules hold: {out}");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_write_into_a_hidden_folder_is_refused_not_lost() {
    // #851: `~/.ssh` in the cage was an empty writable tmpfs: `touch
    // ~/.ssh/x` succeeded and the file was gone with the cage. Now it is
    // refused; the user's keys stay hidden and untouched.
    if !bwrap_works() {
        return;
    }
    let root = std::env::temp_dir().join(format!("nova-cage-hidden-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let cage = world(&root);
    let h = cage.home.display();
    let (code, out) = inside(&cage, &format!("touch {h}/.ssh/probe"));
    assert!(code != 0 && out.contains("Read-only"), "the write is refused, not swallowed: {code} {out}");
    let (code, out) = inside(&cage, &format!("mkdir {h}/.ssh/d"));
    assert!(code != 0 && out.contains("Read-only"), "a folder too: {code} {out}");
    assert!(!cage.home.join(".ssh/probe").exists());
    assert_eq!(fs::read_to_string(cage.home.join(".ssh/id_ed25519")).unwrap(), "SECRET", "the real key is untouched");
    let (_, out) = inside(&cage, &format!("ls -A {h}/.ssh | wc -l"));
    assert_eq!(out.trim(), "0", "and still hidden");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn nothing_made_in_a_sealed_folder_is_lost_silently() {
    // #851: the folders with a frozen or hidden file of their own (`.claude`,
    // `.docker`) were temporary overlays like the home before #845:
    // `~/.claude/CLAUDE.md` or `~/.docker/x` "were written" and gone with
    // the cage. Now that is refused; their folders and the login stay the
    // user's, written for real.
    if !bwrap_works() {
        return;
    }
    let root = std::env::temp_dir().join(format!("nova-cage-sealed-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let cage = world(&root);
    let h = cage.home.display();
    for script in ["echo note > ~/.claude/CLAUDE.md", "echo x > ~/.claude/new.txt", "mkdir ~/.docker/buildx", "echo y >> ~/.claude/settings.json"] {
        let (code, out) = inside(&cage, &script.replace("~", &h.to_string()));
        assert!(code != 0 && out.contains("Read-only"), "{script}: refused, not swallowed: {code} {out}");
    }
    assert!(!cage.home.join(".claude/CLAUDE.md").exists() && !cage.home.join(".docker/buildx").exists());
    assert_eq!(fs::read_to_string(cage.home.join(".claude/settings.json")).unwrap(), "{}");
    let (code, out) = inside(&cage, &format!("echo s > {h}/.claude/projects/s.jsonl && echo 'login 2' > {h}/.claude/.credentials.json"));
    assert_eq!(code, 0, "{out}");
    assert_eq!(fs::read_to_string(cage.home.join(".claude/projects/s.jsonl")).unwrap(), "s\n", "a folder of it is the user's");
    assert_eq!(fs::read_to_string(cage.home.join(".claude/.credentials.json")).unwrap(), "login 2\n", "and so is the login");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_chats_description_is_read_never_written() {
    if !bwrap_works() {
        return;
    }
    // What nova-agentd reads back when it starts says how much a chat's
    // agent may do unasked: written from the cage, the agent would allow
    // itself every command out of it.
    let root = std::env::temp_dir().join(format!("nova-cage-kept-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let mut cage = world(&root);
    let kept = cage.home.join(".local/state/nova/agents");
    fs::create_dir_all(kept.join("7/files")).unwrap();
    fs::write(kept.join("7.json"), "{\"autonomy\":\"ask\"}").unwrap();
    fs::write(kept.join("7/files/shot.txt"), "seen").unwrap();
    // A check's service keeps its own elsewhere, in a writable folder.
    let other = root.join("tmp/state/nova/agents");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("3.json"), "{\"autonomy\":\"ask\"}").unwrap();
    cage.writable = vec![root.join("tmp")];
    cage.frozen = vec![other.clone()];
    let (k, o) = (kept.display(), other.display());

    let (code, out) = inside(&cage, &format!("cat {k}/7/files/shot.txt"));
    assert_eq!((code, out.trim()), (0, "seen"), "a chat's files are read there");
    let script = format!("echo '{{\"autonomy\":\"auto\"}}' > {k}/7.json; echo x > {k}/8.json; rm {k}/7.json; echo '{{\"autonomy\":\"auto\"}}' > {o}/3.json; echo made > {}/made", root.join("tmp").display());
    let _ = inside(&cage, &script);
    assert_eq!(fs::read_to_string(kept.join("7.json")).unwrap(), "{\"autonomy\":\"ask\"}", "the description is the service's");
    assert!(!kept.join("8.json").exists(), "no chat is planted");
    assert_eq!(fs::read_to_string(other.join("3.json")).unwrap(), "{\"autonomy\":\"ask\"}", "nor where the state folder lies elsewhere");
    assert_eq!(fs::read_to_string(root.join("tmp/made")).unwrap(), "made\n", "the folder around it stays writable");

    fs::remove_dir_all(&root).unwrap();
}

/// What #1683's fix stands on: a file the agents' CLI folder gets after the
/// cage started — the first login, a new one renamed over the old — is seen
/// in the cage at once, while the user's sealed folder keeps its snapshot.
/// So a caged CLI reads its login as a copy in its own folder, kept in step
/// with the user's outside the cage (`nova-agentd`'s `login_copy`).
#[test]
fn a_login_put_in_the_agents_folder_later_is_seen_in_the_cage() {
    if !bwrap_works() {
        return;
    }
    let root = std::env::temp_dir().join(format!("nova-cage-login-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let cage = world(&root);
    let agent = cage.home.join(".local/share/nova/claude-agent");
    fs::create_dir_all(&agent).unwrap();
    let (copy, sealed) = (agent.join(".credentials.json"), cage.home.join(".claude/.credentials.json"));
    let prefix = cage.prefix();
    // Reads both every 100 ms until the copy says «login 3» (at most 30 s,
    // a loaded machine), printing what it saw last.
    let script = format!(
        "echo ready; i=0; while [ $i -lt 300 ]; do c=$(cat {c} 2>/dev/null); [ \"$c\" = 'login 3' ] && break; sleep 0.1; i=$((i+1)); done; echo \"copy=$c sealed=$(cat {s})\"",
        c = copy.display(),
        s = sealed.display()
    );
    let child = Command::new(&prefix[0]).args(&prefix[1..]).args(["sh", "-c", &script]).current_dir(cage.home.join("projects/x")).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut child = child;
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    std::io::BufRead::read_line(&mut out, &mut line).unwrap();
    assert_eq!(line.trim(), "ready", "the cage started");
    fs::write(&copy, "login 2").unwrap();
    let fresh = agent.join(".credentials.json.tmp");
    fs::write(&fresh, "login 3").unwrap();
    fs::rename(&fresh, &copy).unwrap();
    // Outside, the user signs in anew the way Claude Code writes it.
    let tmp = cage.home.join(".claude/.credentials.json.tmp");
    fs::write(&tmp, "login 3").unwrap();
    fs::rename(&tmp, &sealed).unwrap();
    let mut seen = String::new();
    std::io::Read::read_to_string(&mut out, &mut seen).unwrap();
    child.wait().unwrap();
    assert!(seen.contains("copy=login 3"), "the agents' folder is live in the cage: {seen}");
    let _ = fs::remove_dir_all(&root);
}
