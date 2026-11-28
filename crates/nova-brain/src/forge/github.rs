// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`ForgeProvider`] for GitHub through the user's `gh`: its sign-in, its
//! host (github.com or Enterprise), its idea of which repository the work
//! tree's remote is. What it gives:
//!
//! - the pull request of a branch: `gh pr view BRANCH --json …` — its
//!   checks from `statusCheckRollup` (every `gh` has it; `gh pr checks
//!   --json` came later, 2.48), comments and reviews; the comments on lines
//!   of the diff from `gh api repos/{owner}/{repo}/pulls/N/comments`;
//! - a new pull request: `gh pr create --title --body-file -`;
//! - the log of a failed CI job: `gh run view RUN --job JOB --log-failed`;
//! - who is signed in, to suggest a commit's author: `gh api user`;
//! - waiting for the checks: `gh pr checks N --watch`, a process that ends
//!   when they do (it asks GitHub every 10 s meanwhile; GitHub tells a
//!   client nothing by itself without a webhook, see `docs/BRAIN-UI.md`).
//!
//! Calls are processes waited for while they live; `gh` never asks a person
//! here (`GH_PROMPT_DISABLED`, an empty stdin).

use super::{Bucket, Check, Comment, Fault, ForgeProvider, PrDraft, PrState, PullRequest};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What of a failed job's log goes to the agent: its end, where the error
/// is. A Rust build's failure with its warnings is a few KB; a test suite
/// that fails at once can print megabytes, which would fill the agent's
/// context with noise. The agent is told the command that reads all of it.
pub const LOG_TAIL: usize = 48 * 1024;

const VIEW_FIELDS: &str = "number,title,state,isDraft,url,headRefName,headRefOid,baseRefName,reviewDecision,statusCheckRollup,comments,reviews,mergeable";

/// `gh`, from `PATH` unless told otherwise (tests: a script of their own).
pub struct GitHub {
    pub program: PathBuf,
}

impl Default for GitHub {
    fn default() -> Self {
        GitHub { program: "gh".into() }
    }
}

impl GitHub {
    fn command(&self, root: &Path) -> Command {
        let mut c = Command::new(&self.program);
        c.current_dir(root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null());
        c
    }

    /// Run `gh` and take its output whole.
    fn run(&self, root: &Path, args: &[&str], input: Option<&str>) -> Result<Vec<u8>, Fault> {
        let mut c = self.command(root);
        c.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        if input.is_some() {
            c.stdin(Stdio::piped());
        }
        let mut child = c.spawn().map_err(|e| Fault::from_spawn("gh", &e))?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            // gh reads the body whole before it goes to the network.
            let _ = stdin.write_all(text.as_bytes());
        }
        let out = child.wait_with_output().map_err(|e| Fault::Failed(format!("gh: {e}")))?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(Fault::from_stderr("gh", &out.stderr))
        }
    }
}

impl ForgeProvider for GitHub {
    fn name(&self) -> &'static str {
        "GitHub"
    }

    fn find(&self, root: &Path, branch: &str) -> Result<Option<PullRequest>, Fault> {
        let out = match self.run(root, &["pr", "view", branch, "--json", VIEW_FIELDS], None) {
            Ok(out) => out,
            Err(Fault::Failed(said)) if said.contains("no pull requests found") => return Ok(None),
            Err(f) => return Err(f),
        };
        let mut pr = pull_request(&serde_json::from_slice(&out).map_err(|e| Fault::Failed(format!("gh: {e}")))?);
        let api = format!("repos/{{owner}}/{{repo}}/pulls/{}/comments", pr.number);
        match self.run(root, &["api", &api], None) {
            Ok(out) => pr.comments.extend(serde_json::from_slice::<Value>(&out).map(|v| line_comments(&v)).unwrap_or_default()),
            Err(f) => tracing::debug!(%f, "forge: no comments on lines"),
        }
        Ok(Some(pr))
    }

    fn create(&self, root: &Path, d: &PrDraft) -> Result<(), Fault> {
        self.run(root, &["pr", "create", "--base", &d.base, "--head", &d.branch, "--title", &d.title, "--body-file", "-"], Some(&d.body)).map(drop)
    }

    fn failed_log(&self, root: &Path, check: &Check) -> Result<String, Fault> {
        let Some((run, job)) = run_of(&check.link) else {
            return Err(Fault::Failed(crate::words::forge::log_not_in_actions(&check.name, &check.link)));
        };
        let mut c = self.command(root);
        c.args(["run", "view", &run, "--log-failed"]);
        if let Some(job) = &job {
            c.args(["--job", job]);
        }
        let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| Fault::from_spawn("gh", &e))?;
        // The log is read through, keeping its end: it may be megabytes.
        let mut tail = Vec::new();
        if let Some(mut out) = child.stdout.take() {
            let mut buf = [0u8; 16 * 1024];
            loop {
                let n = match out.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > 2 * LOG_TAIL {
                    tail.drain(..tail.len() - LOG_TAIL);
                }
            }
        }
        let out = child.wait_with_output().map_err(|e| Fault::Failed(format!("gh: {e}")))?;
        if !out.status.success() {
            return Err(Fault::from_stderr("gh", &out.stderr));
        }
        Ok(cut_to_tail(&String::from_utf8_lossy(&tail)))
    }

    /// A merge commit, as NovaOS's own pull requests go in; a repository
    /// that takes only squashes or rebases says so, and that is used.
    fn merge(&self, root: &Path, number: u64) -> Result<(), Fault> {
        let n = number.to_string();
        let mut last = None;
        for how in ["--merge", "--squash", "--rebase"] {
            match self.run(root, &["pr", "merge", &n, how], None) {
                Ok(_) => return Ok(()),
                Err(Fault::Failed(said)) if said.to_ascii_lowercase().contains("not allowed") => last = Some(Fault::Failed(said)),
                Err(f) => return Err(f),
            }
        }
        Err(last.unwrap_or_else(|| Fault::Failed(crate::words::forge::cannot_merge_here().into())))
    }

    fn ready(&self, root: &Path, number: u64) -> Result<(), Fault> {
        self.run(root, &["pr", "ready", &number.to_string()], None).map(drop)
    }

    fn who(&self, root: &Path) -> Option<super::author::Author> {
        // Not signed in, offline, no gh: no suggestion, the person types.
        let out = self.run(root, &["api", "user"], None).map_err(|f| tracing::debug!(%f, "forge: gh does not say who is signed in")).ok()?;
        super::author::from_github(&out)
    }

    fn log_command(&self, check: &Check) -> Option<String> {
        let (run, job) = run_of(&check.link)?;
        Some(match job {
            Some(job) => format!("gh run view {run} --job {job} --log-failed"),
            None => format!("gh run view {run} --log-failed"),
        })
    }

    fn watch(&self, root: &Path, number: u64) -> Option<Command> {
        let mut c = self.command(root);
        c.args(["pr", "checks", &number.to_string(), "--watch"]);
        Some(c)
    }

    /// GitHub Actions: a workflow file in `.github/workflows`. Checks of
    /// other apps (a CI service of its own) are not seen here; for them the
    /// pane waits only for checks it has read.
    fn expects_checks(&self, root: &Path) -> bool {
        std::fs::read_dir(root.join(".github/workflows")).is_ok_and(|dir| {
            dir.flatten().any(|e| e.path().extension().is_some_and(|x| x == "yml" || x == "yaml"))
        })
    }
}

/// The last [`LOG_TAIL`] bytes of `log`, from a whole line.
fn cut_to_tail(log: &str) -> String {
    if log.len() <= LOG_TAIL {
        return log.to_string();
    }
    let mut at = log.len() - LOG_TAIL;
    while !log.is_char_boundary(at) {
        at += 1;
    }
    let rest = &log[at..];
    rest.find('\n').map_or(rest, |i| &rest[i + 1..]).to_string()
}

/// The run and job of a GitHub Actions link:
/// `…/actions/runs/RUN/job/JOB` (or `/jobs/JOB`, or no job).
pub fn run_of(link: &str) -> Option<(String, Option<String>)> {
    let rest = &link[link.find("/actions/runs/")? + "/actions/runs/".len()..];
    let mut parts = rest.split(['/', '?', '#']);
    let run = parts.next().filter(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))?.to_string();
    let job = match parts.next() {
        Some("job" | "jobs") => parts.next().filter(|j| !j.is_empty() && j.bytes().all(|b| b.is_ascii_digit())).map(Into::into),
        _ => None,
    };
    Some((run, job))
}

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn login(v: &Value, key: &str) -> String {
    v.get(key).map(|a| s(a, "login")).unwrap_or_default()
}

/// `gh pr view --json VIEW_FIELDS` as a pull request.
pub fn pull_request(v: &Value) -> PullRequest {
    let state = match (s(v, "state").as_str(), v.get("isDraft").and_then(Value::as_bool).unwrap_or(false)) {
        ("MERGED", _) => PrState::Merged,
        ("CLOSED", _) => PrState::Closed,
        (_, true) => PrState::Draft,
        _ => PrState::Open,
    };
    let list = |key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut comments: Vec<Comment> = list("reviews")
        .iter()
        // An approval with no words still says something; an empty «commented» does not.
        .filter(|r| !s(r, "body").trim().is_empty() || s(r, "state") != "COMMENTED")
        .map(|r| Comment { author: login(r, "author"), body: s(r, "body"), verdict: s(r, "state"), link: s(r, "url"), ..Comment::default() })
        .collect();
    comments.extend(list("comments").iter().map(|c| Comment { author: login(c, "author"), body: s(c, "body"), link: s(c, "url"), ..Comment::default() }));
    PullRequest {
        number: v.get("number").and_then(Value::as_u64).unwrap_or(0),
        title: s(v, "title"),
        state,
        url: s(v, "url"),
        head: s(v, "headRefName"),
        commit: s(v, "headRefOid"),
        base: s(v, "baseRefName"),
        review: s(v, "reviewDecision"),
        checks: list("statusCheckRollup").iter().map(check).collect(),
        comments,
        mergeable: s(v, "mergeable"),
    }
}

/// A check of `statusCheckRollup`: a job of GitHub Actions (`CheckRun`)
/// or a status another service set (`StatusContext`), in `gh pr checks`'
/// buckets.
pub fn check(v: &Value) -> Check {
    if s(v, "__typename") == "StatusContext" {
        let bucket = match s(v, "state").as_str() {
            "SUCCESS" => Bucket::Pass,
            "FAILURE" | "ERROR" => Bucket::Fail,
            _ => Bucket::Pending,
        };
        return Check { name: s(v, "context"), bucket, link: s(v, "targetUrl"), description: s(v, "description"), ..Check::default() };
    }
    let bucket = if s(v, "status") != "COMPLETED" {
        Bucket::Pending
    } else {
        match s(v, "conclusion").as_str() {
            "SUCCESS" | "NEUTRAL" => Bucket::Pass,
            "SKIPPED" => Bucket::Skipping,
            "CANCELLED" => Bucket::Cancel,
            // FAILURE, TIMED_OUT, ACTION_REQUIRED, STARTUP_FAILURE, STALE.
            _ => Bucket::Fail,
        }
    };
    Check { name: s(v, "name"), workflow: s(v, "workflowName"), bucket, link: s(v, "detailsUrl"), description: String::new() }
}

/// The comments on lines of the diff (`gh api …/pulls/N/comments`).
pub fn line_comments(v: &Value) -> Vec<Comment> {
    v.as_array()
        .into_iter()
        .flatten()
        .map(|c| Comment {
            author: login(c, "user"),
            body: s(c, "body"),
            verdict: String::new(),
            path: c.get("path").and_then(Value::as_str).map(Into::into),
            // `line` is null on an outdated diff: where it was then.
            line: c.get("line").and_then(Value::as_u64).or_else(|| c.get("original_line")?.as_u64()).map(|n| n as u32),
            link: s(c, "html_url"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_pull_request_reads_with_its_checks_and_review() {
        // As gh 2.46 printed it for PR 351 of this repository, a failing
        // job and a status of another service added.
        let v = json!({"baseRefName":"main","comments":[{"author":{"login":"ann"},"body":"Глянь CI","url":"https://github.com/o/r/pull/7#issuecomment-1"}],
            "headRefName":"sn/x","isDraft":false,"number":7,"reviewDecision":"CHANGES_REQUESTED",
            "reviews":[{"author":{"login":"bob"},"body":"","state":"COMMENTED"},{"author":{"login":"bob"},"body":"Нужен тест","state":"CHANGES_REQUESTED"}],
            "state":"OPEN","statusCheckRollup":[
                {"__typename":"CheckRun","completedAt":"2026-10-27T08:37:19Z","conclusion":"SUCCESS","detailsUrl":"https://github.com/o/r/actions/runs/40474605411/job/122089619401","name":"clippy","status":"COMPLETED","workflowName":"CI"},
                {"__typename":"CheckRun","conclusion":"FAILURE","detailsUrl":"https://github.com/o/r/actions/runs/40474605411/job/122089618922","name":"build and test","status":"COMPLETED","workflowName":"CI"},
                {"__typename":"CheckRun","conclusion":"","detailsUrl":"","name":"docs","status":"IN_PROGRESS","workflowName":"CI"},
                {"__typename":"StatusContext","context":"ci/circle","state":"PENDING","targetUrl":"https://circleci.com/x","description":"running"}],
            "title":"Коммит и PR","url":"https://github.com/o/r/pull/7"});
        let pr = pull_request(&v);
        assert_eq!((pr.number, pr.state.clone(), pr.head.as_str(), pr.base.as_str(), pr.review.as_str()), (7, PrState::Open, "sn/x", "main", "CHANGES_REQUESTED"));
        let buckets: Vec<(&str, Bucket)> = pr.checks.iter().map(|c| (c.name.as_str(), c.bucket)).collect();
        assert_eq!(buckets, [("clippy", Bucket::Pass), ("build and test", Bucket::Fail), ("docs", Bucket::Pending), ("ci/circle", Bucket::Pending)]);
        assert!(pr.pending());
        assert_eq!((pr.count(Bucket::Fail), pr.checks[0].workflow.as_str()), (1, "CI"));
        let said: Vec<(&str, &str, &str)> = pr.comments.iter().map(|c| (c.author.as_str(), c.verdict.as_str(), c.body.as_str())).collect();
        assert_eq!(said, [("bob", "CHANGES_REQUESTED", "Нужен тест"), ("ann", "", "Глянь CI")], "an empty «commented» review is no word");
        assert_eq!(pull_request(&json!({"state":"OPEN","isDraft":true})).state, PrState::Draft);
        assert_eq!(pull_request(&json!({"state":"MERGED","isDraft":true})).state, PrState::Merged);
        assert_eq!(pull_request(&json!({})), PullRequest::default(), "fields missing from an older gh are empty");
    }

    #[test]
    fn line_comments_name_their_file_and_line() {
        let v = json!([{"user":{"login":"bob"},"body":"опечатка","path":"src/a.rs","line":12,"html_url":"u"},{"user":{"login":"bob"},"body":"x","path":"b","line":null,"original_line":3}]);
        let c = line_comments(&v);
        assert_eq!((c[0].path.as_deref(), c[0].line, c[1].line), (Some("src/a.rs"), Some(12), Some(3)));
        assert!(line_comments(&json!({"message":"Not Found"})).is_empty());
    }

    #[test]
    fn actions_links_give_their_run_and_job() {
        assert_eq!(run_of("https://github.com/o/r/actions/runs/40474605411/job/122089618922"), Some(("40474605411".into(), Some("122089618922".into()))));
        assert_eq!(run_of("https://github.com/o/r/actions/runs/5/jobs/6?pr=1"), Some(("5".into(), Some("6".into()))));
        assert_eq!(run_of("https://github.com/o/r/actions/runs/5"), Some(("5".into(), None)));
        assert_eq!(run_of("https://circleci.com/x"), None);
        assert_eq!(run_of("https://github.com/o/r/actions/runs/--help/job/1"), None, "never an option of gh");
        let gh = GitHub::default();
        assert_eq!(gh.log_command(&Check { link: "https://github.com/o/r/actions/runs/5/job/6".into(), ..Check::default() }).as_deref(), Some("gh run view 5 --job 6 --log-failed"));
    }

    #[test]
    fn a_long_log_keeps_its_end_from_a_whole_line() {
        assert_eq!(cut_to_tail("short\nlog\n"), "short\nlog\n");
        let long = format!("{}\nerror[E0425]: cannot find value\n", "строка шума\n".repeat(LOG_TAIL / 10));
        let cut = cut_to_tail(&long);
        assert!(cut.len() <= LOG_TAIL && cut.ends_with("cannot find value\n") && cut.starts_with("строка шума\n"));
    }
}
