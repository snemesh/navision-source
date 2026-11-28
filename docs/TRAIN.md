# The merge train

Pull requests reach main in batches, one batch at a time. While a batch is
being checked, merged and installed, the others wait; when its install is
over, **everything** that piled up meanwhile goes as the next batch, 40 or
100 of them. A new pull request never stops or restarts the batch under way:
the batch took each pull request as it was when the batch was made, and later
pushes wait for the next one.

**One check for the batch, none for a pull request.** Nothing builds a pull
request on its own: no clippy, no tests, no headless, no Mac. All wait, all
are merged together and checked once; when it is red, the train finds who
broke it. Do not bring per-pull-request builds or a cap on the batch back:
that was the order the train replaced, twice.

- Until 2026-11-10 each pull request was merged by its session and ran the
  headless scenarios on its own: four runners, ten pull requests an hour, the
  queue grew for hours and nothing got installed.
- Until 2026-11-26 each pull request still ran CI (clippy and tests) on its
  own, and a batch took at most 8. Pull requests labelled at 22:00 landed
  between 02:50 and 04:10 (median 3 hours from label to main, one in ten near
  6): the cap queued them, their own CI took the runners the batch waited for
  (up to 35 minutes), and main built the checked batch again after 8 of 18
  landings (`tested`, below).

Before the label, check your change yourself, on your own machine; nothing
else checks it alone: `scripts/check-hygiene`, `cargo clippy --all-targets
--locked -- -D warnings`, `cargo test` and `scripts/check-docs` for the
crates it changes and those depending on them (`scripts/ci-affected
origin/main` names them), and the `check-*` its area asks for (CLAUDE.md).
A broken doc link alone turned 4 checks of the batch red on 2026-11-26.

## How a session lands its pull request

Put the label **`train`** on it (`gh api -X POST repos/snemesh/navision-source/issues/N/labels -f "labels[]=train"`; `gh pr edit --add-label` here fails on the sunset Projects classic) and do
not merge it yourself. A merge by hand moves main under the batch, and the
batch then has to be made and checked again.

A pull request leaves the train with a comment and a label when:
- it does not merge with main: `train-conflict`. Merge `origin/main` into the
  branch and put `train` back. The batch is merged with git, so
  `.gitattributes` holds: the lessons of the novaos-dev skill, which nearly
  every pull request adds to, merge as a union and never conflict
  (2026-11-11: a third of the pull requests left the train on that file
  alone). One that merges with main but not with the others of the batch keeps
  its label and says nothing: it waits, and once they are in main it merges or
  leaves;
- the errors of a red batch point at it: `train-red`, with the places in the
  comment. If the error is not yours, put `train` back as the branch is;
- it alone keeps the batch red twice: `train-red`. Fix it and put `train`
  back.

Leaving is idempotent: the step reads the pull request's labels and comments
first and does only what is left, so `train` taken off by hand before the
step, or a step that failed after taking it off, does not stop the train
(2026-11-17, #1843: DELETE of a label no longer there answered 404 on every
step, the red batch was never closed, the train stood).

The label brings the pull request back to whoever made it: `events.yml`
hands it to nova-agentd, which tells the chat or task whose branch it is
(docs/system-brain/own-llm.md, «Задачи по событию»). The author has the
context; the train's comment has the logs.

A check red on a batch and green when run again on the same commit is
flaky, not the batch's: the batch lands, and the check gets an issue with
the labels `bug` and `flaky` (or a comment on the one it has), with links to
the red and the green run. Who fixes it is a task of its own, not the
pull requests that happened to be in the batch.

## Experiments on the runners

The CI VM's runners are the train's (a pull request takes one only for Done,
seconds). A session trying CI out (a hand-run of
Headless on its branch, a benchmark in the VM) does it while
`scripts/ci-train status` says nothing is checked or deployed: a hand-run of a
branch fails at once while a batch is open, and Headless's lane has one runner
only. The night's full set and a hand-run go as two jobs, the lane and the rest,
so the lane's runner is free again in minutes, not after the whole set.

## What happens

`scripts/ci-train step` (`.github/workflows/train.yml`) runs on a label, on
the end of the batch's CI, Headless or Remote Navision, and on the end of
each install; `install.yml` runs one more as soon as the release is installed.
It does the next thing and ends; nothing waits in a job.

1. **No batch, nothing deploying.** It takes all the labelled pull requests,
   oldest first. It merges them onto main as the branch `train` and opens its
   pull request, «Поезд: #… #…» (a count and the ends past GitHub's title
   limit; the body names every one).
2. **The batch is checked once.** CI and Headless run on the `train` pull
   request: the crates and the scenarios its changes reach
   (`scripts/ci-affected`), with the release built once per tree
   (`scripts/ci-release`). Remote Navision runs on it too when it changes what
   that is built from: its red holds the batch, a Mac that has not taken the
   job (off, asleep) is not waited for. These workflows run on no other pull
   request; Done (the description) does, in seconds.
3. **Green.** main moves to the batch (a fast-forward push). GitHub marks
   the batch's pull requests merged. CI on main sees a tree that was
   checked as a batch and does nothing again (`scripts/ci-train tested`).
   `tested` reads the run that has a verdict: closing the batch's pull request
   starts runs of the same commit that are skipped, and while they were queued
   main took the batch for unchecked and built everything again.
   The install starts at once (docs/AUTO-INSTALL.md).
4. **Red: who?** When the red would repeat (the code's errors, or the failed
   jobs red twice), the failed jobs' logs name places: `--> file:line` of
   rustc, clippy and rustdoc (CI runs them with `--keep-going`, so all of them
   at once), where a failed test panicked, the lines of `check-hygiene`
   (`scripts/ci_train_blame.py`). Each place goes to the pull request whose
   commit wrote that line. An error of the compiler or a check on a line none
   of them wrote goes to the only one that changed the file and took something
   out of it there (a name removed or renamed breaks lines left as they were);
   a failed test only to who wrote the very line that panicked; a `match` left
   without a new variant, to who wrote the variant. A workflow file GitHub
   cannot read (a failed run named by the file, with no job) is a red batch of
   the code's kind, not one still being checked. Those
   named leave with `train-red`, and **all the rest are checked again at
   once**. More than half of the batch named, or nobody (a headless scenario
   names no file), is no finding: the batch is halved.
   Before any of that the failed jobs run once more: a flaky check under load
   must not split a batch. A batch that does not compile, or that clippy or
   the code checks refuse (`CODE_STEP` in `scripts/ci-train`), skips the
   retry: run again, it is red again.
   Halving: the first half is made the batch, and the rest waits for the next
   one. A half of several is not retried (it was red already as part of its
   batch); a single pull request is, and then leaves the train.
   A job that failed in setup — checkout, the toolchain, a lost runner, no
   step failed at all — failed the machine, not the batch: it runs again and
   counts for nobody, twice at most per batch.
5. **The release is installed.** The next batch starts with all that waits,
   at the end of `install.yml`'s job `install`: its other job, the GPU's
   measure of the installed release (~12 minutes), checks nothing the next
   batch depends on, and the batch is checked beside it. That job holds the
   server's one runner, so a batch checked sooner than the measure ends lands
   when it does.
   Install history is read from `install.yml` itself: service events on the same
   SHA may push a completed install out of the general runs page.

If main moved under a green batch (someone merged by hand), main is merged
into the checked batch; the commit says `Train-checked: <the batch>`, and CI
and Headless compare with that batch (`scripts/ci-train base` gives
`scripts/ci-affected` its base), so only what main brought is checked again.
When main and the batch do not merge, the batch is made again on the new
main and checked whole.

A batch made again (a half of a red one, or a green one on a new main) of
which nothing merges with main any more has nobody left in it: the train's
pull request is closed and the step goes on to who waits (#2496: left open,
every next step found the same checked batch, made nothing of it, and the
train stood without a word).

A step that fails runs once more after half a minute; failed twice, it says
so in the train's pull request with the log, since nothing else would run it
until the next label or install. Run `gh workflow run train.yml` after the fix.

Why the next batch is not checked while the last one installs: the install
builds on all of build-node's threads, the CI VM's among them, and the
latency checks would turn red under it; each false red costs a halving. The
GPU's measure is not that: it was calibrated on a loaded machine
(`docs/test-baseline/hitch/gpu-noise.md`, load 2–37) and judges a number worse
only when every run is, twice.

## What no longer gets checked

- A pull request's own tree: only the batch, all of them merged, is built. One
  that is broken alone and mended by another of the same batch lands.
- A pull request that never gets `train` is not built at all (a draft already
  was not). Its author checks it.
- Remote Navision on a batch whose Mac job had not started when the batch
  landed: main's push and the night check it.
- Main's push of a checked batch runs `what changed` only.

`scripts/check-ci-train` checks these decisions without GitHub.
`scripts/ci-train status` says what the train is doing.
`scripts/ci-train step --dry-run` says what the next step would do.
