# CI on the user's Mac

Remote Navision's client runs on macOS (docs/REMOTE.md), so its crates are
built, linted and tested on a Mac, and packed as a dmg there
(`.github/workflows/remote.yml`). Until 2026-11-13 that was GitHub's
`macos-15`: 1472 minutes and about 91 $ in November alone, which with the
Linux minutes of early November spent the account's whole Actions budget,
and GitHub stopped starting its machines. The macOS jobs now run on the
user's own Mac in the local network, as a
self-hosted runner. GitHub bills nothing for a self-hosted runner.

## A guest on someone's Mac

The Mac is the user's own computer, not a build machine:

- **One folder.** Everything is in `~/novaos-ci` of the user
  `developer`: Rust (`rustup/`, `cargo/`), GitHub CLI (`gh/`, `bin/gh`,
  its config in `gh-config/`), the runner (`runner/`), its checkouts
  (`work/`), the build (`target/`), the dmg's fonts (`cache/`), the dmgs of
  the last ten runs (`dmg/<run id>/`) and the log (`logs/runner.log`). The user's own `~/.rustup`, `~/.cargo` and
  shell profile are not touched; nothing needs sudo.
- **One job at a time.** One runner takes one job. A pull request gets the
  client's clippy and tests (`macos`); the dmg (`app`) is built for main, the
  night and a hand-run, and for a pull request only when it changes
  `scripts/remote-mac-app` or `remote.yml`. `app` runs after `macos`.
- **The dmg never leaves for GitHub's storage.** `app` keeps it in
  `~/novaos-ci/dmg/<run id>` (GitHub's artifact storage is paid, and its
  quota was full on 2026-11-12), and main's `release` job, on the Mac too,
  publishes it from there to `remote-navision-latest` with `gh`. `release`
  is a job of its own so that a pull request's build never holds a token
  that may write releases. On GitHub's machine (`MAC_RUNS_ON`) the dmg goes
  through `actions/upload-artifact` as before.
- **Behind the user.** The launchd agent starts the runner under
  `taskpolicy -c utility -d utility` with `Nice` 10 and `LowPriorityIO`:
  anything the user does goes first, on the CPU and on the disk. Builds use
  8 jobs (`CARGO_BUILD_JOBS`). Not `taskpolicy -b`: on the M1 Max that is
  the two efficiency cores only, and a build takes many times longer.
- **Awake only while it builds.** `scripts/ci-own-mac` holds idle sleep off
  (`caffeinate -i -w` on the job's worker) for the time of a job. Between
  jobs the Mac sleeps as the user set it; a job that comes while it sleeps
  waits for it to wake.
- **A capped build.** `target/` stays from job to job outside the checkout
  (`CARGO_TARGET_DIR`), which is the cache: a pull request builds only what
  it changed. Over 30 GB it goes whole (`scripts/ci-own-mac`).
- **Starts at login.** The agent is the user's (`~/Library/LaunchAgents`),
  so after a reboot it starts when the user logs in; a daemon that starts
  before login would need root. Until then the jobs wait.

## Setting it up

From build-node (its ssh key is on the Mac), signed in with `gh` as an
admin of the repo:

```
scripts/install-mac-runner            # Rust of ci.yml's RUST_TOOLCHAIN, the runner, the agent
scripts/install-mac-runner --status   # the folder, the toolchain, launchd, the runner on GitHub
scripts/install-mac-runner --remove   # stop, unregister, delete ~/novaos-ci
```

`NOVA_MAC_HOST` names the Mac, else the line of `~/.config/nova/mac-host` on the
build server (there: `user@192.0.2.34`; the same Mac is also `.33`) —
the script ships in every release, so the address is not in it (`scripts/check-public`). Running it again restarts the runner (a job it is
running is lost), so do it while `--status` says `busy=false`. Run it again
after raising `RUST_TOOLCHAIN`: the
new toolchain is installed beside the old one and made the default (the
job's `dtolnay/rust-toolchain` would install it anyway). The runner updates
itself. It is registered as `mac-runner` with the labels `self-hosted`,
`macOS`, `ARM64` and `novaos-mac`.

On the Mac itself:

```
launchctl kickstart -k gui/$(id -u)/com.novaos.ci-runner   # restart
launchctl bootout gui/$(id -u)/com.novaos.ci-runner        # stop until the next login
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.novaos.ci-runner.plist  # start
tail -f ~/novaos-ci/logs/runner.log ~/novaos-ci/runner/_diag/Runner_*.log
```

## Switching back to GitHub

The macOS jobs read the repository variable `MAC_RUNS_ON` (default
`["self-hosted","macOS","novaos-mac"]`):

```
gh variable set MAC_RUNS_ON --body '"macos-15"'   # GitHub's machine, paid
gh variable delete MAC_RUNS_ON                    # back to the Mac
```

On GitHub's machine the jobs take `Swatinem/rust-cache`, build in the
checkout and hand the dmg to `release` as an artifact, as before. All three
jobs follow the variable, `release` too.

## Paid minutes

`scripts/ci-paid-minutes` (`.github/workflows/paid-minutes.yml`, every day
at 00:20 UTC on build-node's `novaos-install` runner) reads the jobs of
the day before and says which ran on GitHub's own machines, by OS, with
the list price. When there is any, it comments on the month's issue
«Платные минуты GitHub Actions: YYYY-MM» (labels `bug`, `ci-cost`; opened
when missing) and hands the issue to Помощник (`nova-ctl agent event`), as
events.yml would. A day with none says so in the run's summary only.

- **Which job is GitHub's**: its `runner_group_name` is «GitHub Actions».
  The run's `timing` API (`billable`) says 0 ms for every job since GitHub's
  new billing, paid or not, so it proves nothing.
- **The money** — the day's and the month's, by SKU (Linux, macOS,
  Windows, storage) — comes only from the billing API
  (`users/demo/settings/billing/usage`), which needs a token with the
  `user` scope (classic) or «Plan: read» (fine-grained). The repository's
  token has neither. The job reads it from build-node's own `gh` login,
  which has `user` since 2026-11-13 (`gh auth refresh -s user`; the
  runner's service reaches gh's keyring). Not a repository secret: a token
  that may read the account and write the repository would reach every
  pull request's workflow. `BILLING_TOKEN` in the environment overrides it.
  A day whose bill for Actions is over 0.10 $ alerts too, even with no job
  on GitHub's machines (storage). Without a token the minutes are priced by
  the list, free minutes not counted.
- **The budget** stays the user's: nothing here reads or changes it.

`scripts/ci-paid-minutes --day 2026-11-12` gives any day's report by hand.
