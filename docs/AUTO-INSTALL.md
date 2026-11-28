# Merged main installs itself on build-node

Before this, an agent thread installed every merge by hand: it opened Remote
Control on build-node, ran `scripts/promote`, restarted NovaOS and read the
logs. Now build-node's own GitHub Actions runner does it.

After checking the hashes, `promote` asks the active release to verify its command links on PATH. When an older installer has missed a new command, the new release’s root-owned `install-base` restores its link during the same upgrade (#2757).

## How it goes

1. A PR is merged and **CI** runs on main.
2. When that CI run is green, `.github/workflows/install.yml` starts on the
   runner labelled `novaos-install`. Only main's green CI, or a hand run from
   the Actions tab, starts it. Pull requests never run on this machine.
3. `scripts/auto-install SHA` does these steps:
   - If main has already moved past SHA, it stops: the newer commit's own
     green CI will install that one. Several merges in a row therefore end in
     one install of the newest green main, not a queue of restarts.
   - While a game runs (`Hearthstone|steam_app`), it waits.
   - It runs `scripts/promote` under `nice -n 19 ionice -c 3`, so the build
     does not take frames from the desk. Root comes through `nova-sudo`, whose
     polkit rule lets this user install without a dialog. Plain `sudo` asks
     for a password here.
   - The build runs in a scope of its own (`nova-install-build-<pid>-<try>`,
     `OOMPolicy=stop`), not in the runner's unit (#2085). When memory runs
     out, the kernel kills a rustc of the build. In the runner's unit systemd
     then stopped the whole runner: the job ended «canceled», said nothing,
     and main stayed uninstalled until someone ran it again. Now only the
     scope ends. The job reads its `Result` (`oom-kill`), lists the biggest
     processes and the rust-analyzers of agents' CLIs with their memory, and
     builds once more with a quarter of the jobs (`CARGO_BUILD_JOBS`). A
     second kill ends the job red with that list.
   - After install-base, promote installs the packages the new release needs
     and the machine lacks: `scripts/session-packages` and the release's
     `packages` (`scripts/install-packages`, the new release's own copy, as
     root through the same `nova-sudo`; `apt-get update` only when something
     is missing). Before, only `install-system` installed them, so a package
     added to the list never reached a machine installed earlier (#1414).
     If they do not install, the release still stands and is applied, and the
     job ends red naming them (promote's exit 4).
   - If the release's `SHA256SUMS` are not the hashes promote took after the
     build, it ends with exit 6 and applies nothing: `current` is the new
     release already, and the job ends red saying so, not «nothing new
     installed» (#2500, `scripts/check-promote`).
   - Then promote brings root's services that are installed — `nova-rootd`,
     `nova-wifid`, `nova-phone-authd`, which run from `/usr/local/libexec`, not
     from the release — to the new release: the release's own
     `scripts/refresh-root-services`, as root through the same `nova-sudo`.
     Before, it only listed them in `apply.json`, nobody read that, and merged
     fixes of the broker did not run for weeks (#2450). Files are replaced by a
     rename and a running service is not stopped: it finishes on its old program
     and stops by itself when idle. If this fails, the job ends red naming them
     (promote's exit 5). The phone's authority does not stop when idle while the
     agents' service follows its feed — weeks here — so it is asked to make way
     (`Retire`): it ends once no call, question or pairing is in progress in it,
     and its unit starts the new program at once. The summary and `apply.json`
     (`separate_wait`) say which services still run the old program and why
     that ends by itself. A running authority too old to be asked stays until
     someone stops it: the job ends red saying so and what to do (exit 5,
     `separate_old`).
   - It trusts `~/.local/state/nova/apply.json` only when promote applied
     the release and the file's `release` is the installed sha. When
     `apply-release` failed (promote exits 3) or the file is missing or about
     another release, whether NovaOS must restart is unknown: it restarts as
     below — the only sure way for the release to reach the session — and the
     job ends red with the reason (#2063, `scripts/check-auto-install`).
   - If `apply-release` says NovaOS must restart (`restart_needed` in
     `~/.local/state/nova/apply.json`), or that is unknown:
     - If a game runs, it waits once more.
     - If NovaOS is not on the monitor (login screen), it stops: the next
       login runs the new release.
     - Otherwise it starts the unit `nova-post-restart-<sha8>` (see below)
       and runs `nova-ctl restart update`. The update's restart waits for
       its moment (#1431):
       - The user is told at once: a toast «Обновление NovaOS ждёт
         перезапуска: начнётся, когда вы отойдёте» and the power menu row
         «Обновление ждёт перезапуска». That row calls it off;
         «Перезапустить NovaOS» above it restarts now.
       - It waits until no agent of nova-agentd works.
       - It waits for any gesture, dictation, screenshot or recording to end,
         and for a voice conversation (a client listening, or NovaOS
         speaking).
       - It waits until the user is away: the screen is locked, or there has
         been no keyboard or pointer input for 10 minutes and no window on
         screen holds an idle inhibitor (a video). While another console has
         the monitors (game mode), the user never counts as away.
       - Until then nothing ticks. A single timer is set for the moment the
         user would count as away.
       - A NovaOS older than this refuses `update`. Then nothing restarts,
         and the release starts working with the next restart of NovaOS.

     Whether NovaOS must restart at all is decided by the real files, not by
     the source. `apply-release` compares the hash of the running
     compositor's own file with the new one. So an update the running
     compositor needs is never skipped, and one it already runs is never
     restarted for.
   - It always speaks to the desk on the monitor (`WAYLAND_DISPLAY=wayland-nova`).
     The runner keeps the environment the user manager had when it started,
     which may name a remote desk. On 2026-11-02 the restart went to it, and
     it refused: it has no `nova-session` to start it again.
4. `scripts/post-restart-report` writes
   `~/projects/out-live/restart-<sha8>/post-restart.txt`. It is read-only and
   ends with `finished`. It waits for the monitor's compositor to end, with no
   limit, because an update's restart may wait hours: `pidwait` sleeps on the
   process. It then waits for the new one to come, then records at +90 s and
   at +10 min:
   - the release
   - the nova-comp pid
   - which release nova-agentd, nova-brain, nova-mcp and nova-monitor run
   - for each of root's services, whether its copy in `/usr/local/libexec` is
     the release's or older, and whether it runs
   - panics, ERROR and WARN lines since the restart
   - the Claude desks it reopened
   - the Claude Desktop windows
   - the Claude icons in the tray

The job log in the Actions tab says what was installed and whether NovaOS
restarted.

When nova-agentd itself starts on the new release (at once, or once its
agents are free: `nova-agentd-apply`), it tells the dispatchers whose open
work runs in it, once: «Служба nova-agentd теперь работает из версии X»
(`docs/system-brain/dispatcher.md`, «Новая версия службы»). Nothing else
tells them the release was applied, and nobody needs to poll `/proc` for it.

The merge train waits for the job `install`, not for the whole run: when it
ends, the job `gpu-hitch` first runs one step of `scripts/ci-train` (the next
batch, docs/TRAIN.md), then measures.

## Smoothness on the GPU («Плавность на GPU»)

CI's runners have no GPU. They draw with llvmpipe and do not judge frame
times there, because llvmpipe's times measure the runner's CPU and its load
(`docs/test-baseline/ci/README.md`). The times of a real GPU are judged here
instead, after every install. The job `gpu-hitch` of `install.yml` runs
`scripts/gpu-hitch SHA` once `Install` has succeeded:

1. Nothing is measured if another release is installed or this one was
   measured already.
2. It waits out a game, which shares the GPU.
3. It builds check-hitch's test clients (`frame_probe`, `dialog_client`,
   `response_probe`) in promote's tree, which is at the installed commit.
4. It runs the installed release's own `check-hitch --repeat 3`, headless,
   on this machine's GPU, with the installed binaries. It does not wait for
   the user to be away: it does not touch the desk on the monitor. It does
   share the GPU and CPU with it, and with whatever else runs, and so it has
   to tell noise from a regression.
5. It compares with the base (`scripts/gpu_hitch_judge.py`). A number is
   worse only when **every** run of this release is worse than **every** run
   of the base, by 25 % and by the number's floor (one missed vblank for
   hitch ms/s). That needs no model of the noise. When the two releases cost
   the same, all three above all three comes by chance once in 20 splits per
   number, before the margin. A number worse once is measured again, on the
   same scenarios. An Electron repeat includes the preceding Control Centre
   gestures, so its first scroll approaches Chromium from the clock as in
   the full run. It reuses each scenario's recorded gesture seed. A confirmed
   metric has three measured values in each series.
   A scene with zero full frames has no `reshaded_scene_mp` value. When a
   repeat leaves a suspect unmeasured, the report gives its sample counts.
   With only incomplete signals the job exits 2 and the release can be retried.
6. Then an issue with the label `bug` is opened, or the open one gets a
   comment. It lists the base, first and confirmation samples, the commits since the base and
   any change of the driver. The job turns red. `Install` does not, and
   neither does main.

The base is the release measured first. It stays the base until someone
accepts a newer one with `scripts/gpu-hitch --accept`, which takes the last
measure. Because the base does not roll forward, small steps that each stay
under the margin still add up against it. A newer Mesa or kernel is judged
the same way as new code; both are written down beside the numbers.

What is judged: check-hitch's key numbers (hitch ms/s of the compositor and
the probe, reshaded Mp/frame, the probe's commit → screen p50/p95, the input's
event → screen) and `render_avg_ms`. This is elapsed time on the compositor
thread after building the frame. It includes submitting the draw, waiting for the
GPU fence under `NOVA_PROFILE_GPU`, and any time the thread waits to run.
The diagnostic columns give the GPU timer query, commit → headless presentation,
late frames, and the card's busy percentage in the pause after the scenario.
The animated Chromium page continues drawing through that pause. The process
count is the total number of `nova-comp` processes at scenario start, including
the measured compositor. Older results counted processes at suite start, before
the headless compositor existed. A process count does not measure GPU usage.
Archived profile lines supply missing timer queries when available. Baseline
diagnostics come from the archived series if its judged values match the saved base.

The headless fixture waits for the frame probe and two test windows to commit
their first buffers. Chromium identifies the scrolling page after its animation
starts. In these setups the harness waits for the compositor's own motions
to settle while the client keeps drawing. The same scroll steps are timed.

What it cannot see: the monitor. Headless NovaOS shows frames on a virtual
60 Hz vblank. Page flips, VRR, planes and scanout belong to the udev backend:
those still need `check-hitch --live` on the monitor, run by hand, and
`scripts/check-kms` on vkms for the KMS path. A regression smaller than the
noise of a shared machine passes too: how big a change gets caught is in
`docs/test-baseline/hitch/gpu-noise.md`.

Reports and runs go to `~/projects/out-live/gpu-hitch-<sha8>/`. The base
and the last measure are in `~/.local/state/nova/gpu-hitch/`.

## Knobs

These are environment variables of the job: set them on the `Install` step,
or in the unit's environment.

| Variable | Default | What it does |
|---|---|---|
| `NOVA_RESTART` | `update` | `update` waits for the agents, a conversation and the user being away, and tells the user. `later` waits for the agents only. `now` restarts at once. `no` never restarts. |
| `NOVA_REPO` | `~/projects/NovaOS` | The repository whose worktree promote builds in. |

## Setting the runner up (once)

On build-node, signed in with `gh` as an admin of the repo:

```
scripts/install-runner
```

It does the following:
- Downloads the latest runner into `~/.local/share/nova/actions-runner`.
- Registers it with the label `novaos-install`. The token goes through the
  environment, never a command line.
- Runs it as the user unit `nova-runner.service`. That unit outlives NovaOS
  restarts. `loginctl enable-linger` keeps it running with no one logged in.

`scripts/install-runner --remove` stops it and unregisters it.

## What to know

- **Trust.** Everything merged into main is built and installed as root
  without a person in between. A repo-level runner can be targeted by any
  workflow in the repo. That is acceptable only while the repo is private and
  only developer and his agents push to it. Rollback:
  `sudo /usr/lib/novaos/current/scripts/install-base --rollback`.
- **Red main.** If CI on main is red, nothing installs until a green main
  comes. The Actions tab's «Run workflow» installs the current main by hand.
- **Race.** If main moves during the build, promote builds the newest main
  (up to 3 rounds). Its CI may still be running at that moment.

## Events for Помощник

The same runner also carries GitHub events to Помощник's tasks that run by
one (`.github/workflows/events.yml`, «Задачи по событию CI и GitHub» in
`docs/system-brain/own-llm.md`): CI failed on main, a pull request opened,
an issue labelled. The job checks nothing out and has no token; it hands
the event's payload to `nova-ctl agent event`. It waits behind an install
in progress (and so behind a game that install waits out); with none, it
goes at once.

`pull_request_target` and `issues` run for anyone who can open a pull
request or an issue, on this runner, which installs as root. That is safe
only while the job runs nothing from the event: no checkout, no
`${{ github.event.* }}` inside `run:`, the payload read by `nova-ctl` as a
file. Keep it so. If the repository is made public, look again at whether
strangers' pull requests should reach this machine at all (GitHub's «Require
approval for all outside collaborators» on Actions).
