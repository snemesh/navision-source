# CI on build-node's own virtual machine

The repository is private, so every minute on GitHub's machines is billed. On
2026-11-02 the Linux jobs took about 4100 runner minutes a day: Headless 2450,
CI 1320. They now run on build-node, in a virtual machine of their own. The
macOS jobs (`remote.yml`), its dmg's release among them, run on the user's
Mac (docs/CI-MAC.md). A job that
still goes to GitHub's machines is reported the next day (docs/CI-MAC.md,
«Paid minutes»).

## Why a virtual machine

The code of a pull request runs in CI before anyone has merged it. build-node
holds the user's files and session, and its user installs as root with no
password (`nova-sudo`). A separate user would not wall that off: the headless
scenarios run in `docker run --privileged` (`scripts/ci-container`), and
whoever may do that is root on the host. So the runners live in an incus VM
(`nova-ci`, Ubuntu 24.04, like GitHub's machine). Inside it, the job's user has
sudo, as on GitHub. Outside it, they have nothing: no host files but the
jobs' own folder for what they leave (`/srv/pool/ci-artifacts`, «Artifacts»
below), no session, no D-Bus, no nova-sudo.

## Behind the desk

The VM must not take frames from the desk or a game.

- **Its own threads.** Its vCPUs run only on the host threads incus pins them
  to (`limits.cpu`). `install-ci-vm` picks the second CCD, which is 12 threads
  of the Ryzen 9 9900X. The first CCD, where the desk and games run, stays the
  host's.
- **A small weight.** Its qemu is in `novaci.slice`, which has
  `CPUWeight=10` and `IOWeight=10`. It sits directly beside `user.slice`; a name
  with a dash would put it under `nova.slice`, where the weight counts for nothing. On a thread that both the VM and the desk
  want, the desk (100) gets ten times the time.
- **Games.** While game mode runs (`nova-game@.service`), its drop-in sets
  the slice to `CPUQuota=200%`, and sets it back afterwards. The VM is slowed,
  not paused: a runner that stops answering GitHub for minutes loses its job,
  while a slow one finishes it.

  Games outside game mode (Lutris, Wine) are kept off by the first two
  measures only.

- **The host's builds stay off its threads.** The agents' builds go through
  `~/.local/bin/cargo`, which puts them in `build.slice` and pins them with
  `taskset` to the first CCD (0-5, 12-17); the user manager has no cpuset for
  `AllowedCPUs`. Before 2026-11-11 five release builds of sessions ran on the
  VM's threads too (load 80), and the VM's latency checks and rustup failed.

- **What is not pinned still lands on them.** When the builds fill the first
  CCD, the host's other runnable work (the desk, the agents, a session's
  headless checks: llvmpipe takes a thread per CPU) moves to the second, where
  it outweighs the VM ten to one. The guest sees it only as steal. Two or three
  such host threads there put a latency check's motion p95 at 6.6–7.8 frame
  periods (#1508; 2026-11-14 07:04, host load 65). So the latency checks judge
  only the time the VM was fed (`scripts/cpu_wait.py`, `Timeline`), and
  check-ci prints the steal beside a red check: «хост забрал N % занятого
  времени VM».

`/usr/local/lib/nova/ci-vm` (`scripts/ci-vm`) does all three.
`nova-ci-vm.service` starts the VM at boot, and `ci-vm status` shows where its
qemu is. When incus itself restarts (unattended-upgrades updates it, and its
machines stop with it), `ci-vm watch` exits with a failure, and systemd runs it
again in 10 s, which starts the VM. Before 2026-11-06 it exited with 0 and the
VM stayed off (all four runners offline for 1.5 days). The same way back
covers a VM that stops by itself: when incus reports `instance-stopped` or
`instance-shutdown` for it and the stop did not come from `ci-vm stop` (the
unit's ExecStop, which leaves `/run/nova-ci-vm.stopping`), `watch` exits with
a failure and systemd starts it again. On 2026-11-06 23:55 the kernel's OOM
killer took the VM's qemu (about 25 GB) and it stayed off. To keep the VM off
on purpose, stop the unit (`systemctl stop nova-ci-vm.service`), not the VM
alone: `incus stop nova-ci` is started again. A new `scripts/ci-vm`
reaches the host with `sudo install -m755 scripts/ci-vm /usr/local/lib/nova/ci-vm`
(or a fresh `scripts/install-ci-vm`).

## Runners and the cache

There are five runners in the VM (`ci-vm-provision`), labelled `novaos-ci`.

- **One vkms card, one runner for it.** The first runner also carries
  `novaos-ci-headless`. check-kms takes the VM's only vkms card (one DRM
  master at a time), so it runs on that runner alone. A pull request's quick
  set is split in three jobs side by side (`scripts/check-ci --part`): `lane`
  (check-kms and check-hitch) on the first runner, `checks-a` and `checks-b`
  (the rest of the quick set in two halves) on the other four, which carry
  `novaos-ci-parts` (`ci-vm-provision`; the first one does not, so the lane
  never waits behind a half). check-hitch stays in the lane: its counted
  numbers (pixels shaded, glass per frame) grow with the frames llvmpipe
  skips, and on 2026-11-07, beside three other headless jobs, it went red
  for four unrelated pull requests at 1.3–1.4× the baseline. With all 12
  threads of the VM busy each half takes 9–10 minutes, not five. Until 2026-11-07 the whole set, about 19
  minutes, ran on the first runner: three pull requests an hour, and 20 of
  them waited for six hours. The nightly full run and a hand-run still go
  whole to the first runner; a push to main only builds and packs the
  release, so it takes any runner.
- **The scenarios get the CPU first.** Inside the VM the runners' services
  have `CPUWeight=50` (the lane's runner 1000, `ci-vm-provision`), and the
  builds of ci.yml run in them. The headless scenarios run in a docker
  container, though, which docker puts in a cgroup of its own beside the
  services, at weight 100: until 2026-11-11 the lane's 1000 never reached
  check-hitch. `scripts/ci-container` now puts the container in a slice of
  the weight the job asks for (`NOVA_CI_CPU_WEIGHT`, `ci_w<weight>.slice`,
  next to `system.slice`): the scenarios of the lane at 1000, of the halves
  at 400. Beside three containers busy on 8 threads each, a 4-thread lane
  got 78 % of its CPU at docker's weight and all of it in the slice. The
  release build stays at docker's weight. A weight is a share when threads
  are short, not a reservation: three parts of 4 llvmpipe threads each fill
  the 12 threads by themselves, so the scenarios wait for events, not for
  the clock (`scripts/hygiene.d/`).
- **A closed pull request leaves nothing waiting.** Closing or merging one
  starts a run of ci.yml and headless.yml that does nothing but join the pull
  request's concurrency group, which cancels its waiting run. On 2026-11-07,
  12 of 21 waiting headless runs were of pull requests already merged.
- **Workspace and `target/` persist.** Both stay from job to job; that is the
  cache. It has no 10 GB GitHub limit and no upload.
  `scripts/ci-own-machine` runs after the checkout. It removes what the last
  job left, keeps `target/`, and removes `target/` whole when it grows past
  60 GB. The nightly run builds from nothing.
- **One image for all jobs.** `scripts/ci-image` builds the container image
  once per `scripts/ci-packages`: Ubuntu 26.04, the packages and Chrome
  (`scripts/ci-env-setup`), named `nova-ci-env:<hash>` in the VM's one
  docker. A container now starts in about a second. Until 2026-11-10 each
  start installed everything again: twice a job, 1–4.6 minutes each time,
  about 13 minutes of every pull request. The nightly run (`ci-own-machine
  --fresh`) builds it again with newer packages and Chrome. While one job
  builds it, the others wait for it.
- **One release build per source tree.** `scripts/ci-release` keeps the
  release that headless.yml builds (programs, examples, the GTK module)
  in `~runner/.cache/nova-ci/release`, keyed by the git tree of the commit,
  the build command, the image and the profile. The three parts of a pull
  request build it once: the first builds, the others wait and take it.
  A re-run, or a push to main whose tree the batch's run already
  built, builds nothing. The 12 builds used last are kept (~650 MB each).
  What a job took from there is removed before a later build in the same
  `target/`: cargo does not replace a program it did not build when its
  own build is fresh.
- **One compile cache for all runners.** See «Compile cache» below.
- **The runners are the batch's.** NovaOS is built on the merge train's pull
  request and on main, never on a pull request of its own (docs/TRAIN.md):
  `ci.yml`, `headless.yml` and `remote.yml` start no job for one. Only Done
  takes a runner for it, for seconds. Until 2026-11-26 every pull request's
  clippy and tests queued here, ~40 % of the runners' time, and the batch
  waited for them.
- **Five runners, not four.** A batch of the train takes CI's `what changed`,
  `clippy` and `build and test` and Headless's `what changed` and its three
  parts at once; with four, one of them always waited for a runner. The fifth
  (`nova-ci-5`, `novaos-ci-parts`, since 2026-11-11) takes no more threads or
  memory: the VM's 12 threads are shared by all jobs anyway, and its swap
  takes a peak. `target/` is capped at 50 GB a runner
  (`scripts/ci-own-machine`), so five of them, the compile cache and docker's
  images fit in the 400 GB disk.
- **GitHub's cache steps are skipped.** They run only on GitHub's machines
  (`runner.environment == 'github-hosted'`).

## Artifacts

What the jobs leave to read — the scenarios' logs, frames and reports
(`check-ci`'s `report.md` and `results.json`), the baseline a `record` run
writes — and main's release on its way to `latest-main` stay on
build-node's disk, not in GitHub's artifact storage. That storage is paid
and capped: on 2026-11-12 its quota was full, and the upload of Headless's
logs turned the train's batches red (#1303).

- **Where.** `/srv/pool/ci-artifacts` on the host, root's, shared into the
  VM as `/srv/ci-artifacts` (an incus `disk` device, virtiofs;
  `install-ci-vm` adds it). One folder per run and job:
  `<run id>/<job>[.try<N>]/<name>/…`, and `<run id>/run.json` with the
  workflow, the commit, the branch and the link. The jobs write as root
  (the runner user has sudo in the VM), so the host sees root's files,
  readable by everyone, not those of whatever host user has the runner's
  uid. Not `/srv/scratch`: that disk is 94 % full.
- **Written by** `scripts/ci-artifacts put` (headless.yml: `logs` of each
  part, frames included, and `novaos-release` of a push to main). Where the
  logs are, and the checks that did not pass, go to the job's summary.
- **Read with** `scripts/ci-artifacts RUN_ID` on build-node, by people and
  agents alike: each job's folder, its size, the `report.md` files and what
  failed. `scripts/ci-artifacts list` gives the last runs kept. RUN_ID is the
  number in the run's link. `gh run download` finds nothing for these runs.
- **Kept** 14 days and 150 GB at most, the oldest first: each `put` clears
  what is past either, so nothing runs when no job does. The release job
  removes the release it published.
- **GitHub only where there is no such folder**: a job on GitHub's machine
  (`CI_RUNS_ON` switched back) uploads with `actions/upload-artifact` as
  before, and so does the Mac's `remote.yml` (its dmg, for the release job
  here).

## Compile cache

A `target/` that goes whole (over its cap, without a record of
`scripts/ci-mtimes`, the nightly `--fresh`, a new runner) used to mean a build
from nothing: 4–6 minutes for the release instead of about one. Now every
rustc of a job on the VM goes through **sccache**, with one disk cache for all
runners: `/var/cache/nova-sccache` on the VM's own disk, 40 GB, the oldest
entries go first.

- **Installed by `ci-vm-provision`**: sccache pinned to a version and its
  sha256, in `/usr/local/bin/sccache`, and the cache folder, the runner user's.
- **Turned on by `scripts/ci-own-machine`** in every job, through
  `$GITHUB_ENV`: `RUSTC_WRAPPER`, `SCCACHE_DIR`, `SCCACHE_CACHE_SIZE` and
  `SCCACHE_SERVER_UDS`. Only where the VM installed it: GitHub's machine
  builds as before. `CARGO_INCREMENTAL=0` stays (sccache does not cache
  incremental builds).
- **Its server starts first** (`sccache --start-server` in `ci-own-machine`
  and in the container before its command), not with the first rustc:
  sccache gives a starting server 10 s and then fails the compile, and the
  VM runs at a load of twice its threads. A server that does not start means
  a build without the cache, said in the log. It runs to the job's end
  (`SCCACHE_IDLE_TIMEOUT=0`: no timer), when the runner ends the job's
  processes, or the container's end.
- **A server of the job's own**, on a socket in the job's temp folder, and in
  `scripts/ci-container` one of the container's own, on a socket in its
  `/tmp`. Never sccache's TCP port 4226: the containers run on the host's
  network, and a container's build sent to another's server would compile
  that one's checkout, which sits at the same `/work/NovaOS`. The servers
  share the folder: a write is a temporary file renamed into place, and a
  server sees what the others wrote before it started.
- **Where it hits.** sccache keys a Rust crate by its sources, its flags, the
  `CARGO_*` variables (`CARGO_MANIFEST_DIR` among them) and the build's
  working folder; its `SCCACHE_BASEDIRS` does not apply to Rust. So:
  - the release in the container (headless.yml) is built at `/work/NovaOS`
    with Rust at `/opt/cargo` on every runner: every crate one runner built
    is a hit on the others;
  - clippy and the tests (ci.yml) build on the VM itself, in each runner's
    own checkout (`/opt/actions-runner-N/...`): the crates of crates.io are
    hits from any runner, the workspace's own only from the same runner.
- **Never cached:** programs and examples are linked by cargo each time
  (bin crates), proc-macro crates and build scripts' runs are not cached, and
  C built by build scripts (`cc`, foot by `scripts/build-foot`) goes past it.
  Clippy's own crates neither: cargo runs them as `sccache clippy-driver
  rustc …`, which sccache counts as «multiple input files» and runs as they
  are (the crates of crates.io under clippy are cached).
- **Its numbers in the log**: the container prints sccache's hits and misses
  when its server stops; ci.yml's `Compile cache` step does the same for the
  host's builds.

## Switching

The Linux jobs run on the VM by default. Two repository variables override that,
so going back needs no code change:

| Variable | To go back to GitHub | Jobs |
|---|---|---|
| `CI_RUNS_ON` | `"ubuntu-24.04"` | ci.yml, done.yml, headless.yml's `changes` and `release` |
| `CI_RUNS_ON_HEADLESS` | `"ubuntu-24.04"` | headless.yml's vkms part and full runs (falls back to `CI_RUNS_ON`); its other parts follow `CI_RUNS_ON` |

To set one, run `gh variable set CI_RUNS_ON --body '"ubuntu-24.04"'`, or use
Settings → Secrets and variables → Actions → Variables. To delete it and come
back to the VM, run `gh variable delete CI_RUNS_ON`. If build-node is off, the
jobs wait for it.

## Setting it up (once)

On build-node, as the user, signed in with `gh` as an admin of the repo:

```
scripts/install-ci-vm            # incus, the VM, its runners; root once via nova-sudo
scripts/install-ci-vm --status   # the VM, its slice, the runners on GitHub
scripts/install-ci-vm --remove   # unregister, delete the VM and its units
```

Knobs, all optional:

| Variable | Default | Meaning |
|---|---|---|
| `NOVA_CI_CPUS` | the second CCD | host threads the VM runs on |
| `NOVA_CI_MEM` | `16GiB` | the VM's memory (all of it stays resident on the host; the VM has 16 GB of swap of its own) |
| `NOVA_CI_DISK` | `400GiB` | the VM's disk |
| `NOVA_CI_POOL` | `/srv/pool/nova-ci` | where the disk lives |
| `NOVA_CI_RUNNERS` | `5` | runners inside the VM |

## Baseline

`docs/test-baseline/ci/` was taken on GitHub's runner. In the VM, the scenarios
still draw with llvmpipe, and the counted numbers of `check-hitch` do not
depend on the CPU. Timings are not compared. A check that behaves differently
here is re-recorded with `--record` from a run in the VM.

`install.yml` is not part of this. It runs on the host's own runner
(`novaos-install`, docs/AUTO-INSTALL.md), because installing is the one job
that needs the host.
