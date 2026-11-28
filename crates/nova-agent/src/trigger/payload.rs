// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! GitHub's payload of an event (the JSON a workflow step finds at
//! `$GITHUB_EVENT_PATH`, or a webhook's body) as a [`GithubEvent`], or
//! nothing when it is not one a task can wait for: CI that passed or ran
//! on another branch, a pull request closed, an issue edited.

use super::{cut, GithubEvent, Kind, BODY_CHARS, RETURN_LABELS, TITLE_CHARS};
use serde_json::Value;

/// The conclusions of a CI run that failed.
const FAILED: [&str; 3] = ["failure", "timed_out", "startup_failure"];

/// Event `name` (`GITHUB_EVENT_NAME`, or a webhook's `X-GitHub-Event`) of
/// `payload`: `Ok(None)` when no task waits for its like.
pub fn parse(name: &str, payload: &[u8]) -> Result<Option<GithubEvent>, String> {
    let v: Value = serde_json::from_slice(payload).map_err(|e| format!("the event's payload is not JSON: {e}"))?;
    let repo = text(&v["repository"]["full_name"]);
    if repo.is_empty() {
        return Err("the event's payload names no repository".into());
    }
    let action = v["action"].as_str().unwrap_or_default();
    let event = match name {
        "workflow_run" => ci(&v, action),
        "pull_request" | "pull_request_target" => match action {
            "labeled" => returned(&v["pull_request"], text(&v["label"]["name"])),
            _ => pull(&v["pull_request"], action),
        },
        "issues" => issue(&v, action),
        _ => None,
    };
    Ok(event.map(|e| GithubEvent { repo, ..e }))
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn first_line(v: &Value) -> String {
    cut(v.as_str().unwrap_or_default().lines().next().unwrap_or_default().trim(), TITLE_CHARS)
}

fn labels(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|l| l["name"].as_str()).map(str::to_string).collect()
}

/// A CI run that failed on a push to the default branch.
fn ci(v: &Value, action: &str) -> Option<GithubEvent> {
    let run = &v["workflow_run"];
    let failed = FAILED.contains(&run["conclusion"].as_str().unwrap_or_default());
    let branch = text(&run["head_branch"]);
    let on_default = !branch.is_empty() && branch == text(&v["repository"]["default_branch"]);
    if action != "completed" || !failed || !on_default || run["event"].as_str() != Some("push") {
        return None;
    }
    Some(GithubEvent {
        kind: Kind::CiFailed,
        number: run["id"].as_u64()?,
        attempt: run["run_attempt"].as_u64().and_then(|a| u32::try_from(a).ok()).unwrap_or(1),
        title: first_line(&run["head_commit"]["message"]),
        url: text(&run["html_url"]),
        author: text(&run["actor"]["login"]),
        branch,
        sha: text(&run["head_sha"]),
        workflow: text(&run["name"]),
        ..Default::default()
    })
}

fn pull(pr: &Value, action: &str) -> Option<GithubEvent> {
    if !matches!(action, "opened" | "reopened" | "ready_for_review") {
        return None;
    }
    Some(GithubEvent {
        kind: Kind::PullOpened,
        number: pr["number"].as_u64()?,
        title: first_line(&pr["title"]),
        url: text(&pr["html_url"]),
        author: text(&pr["user"]["login"]),
        branch: text(&pr["head"]["ref"]),
        labels: labels(&pr["labels"]),
        body: cut(pr["body"].as_str().unwrap_or_default().trim(), BODY_CHARS),
        draft: pr["draft"].as_bool().unwrap_or(false),
        ..Default::default()
    })
}

/// A pull request the merge train took off: labelled one of [`RETURN_LABELS`].
fn returned(pr: &Value, label: String) -> Option<GithubEvent> {
    if !RETURN_LABELS.contains(&label.as_str()) {
        return None;
    }
    Some(GithubEvent {
        kind: Kind::PullReturned,
        number: pr["number"].as_u64()?,
        title: first_line(&pr["title"]),
        url: text(&pr["html_url"]),
        author: text(&pr["user"]["login"]),
        branch: text(&pr["head"]["ref"]),
        sha: text(&pr["head"]["sha"]),
        labels: labels(&pr["labels"]),
        added: Some(label),
        opened: pr["created_at"].as_str().and_then(crate::history::time::parse).unwrap_or(0),
        ..Default::default()
    })
}

fn issue(v: &Value, action: &str) -> Option<GithubEvent> {
    let added = match action {
        "opened" => None,
        "labeled" => Some(text(&v["label"]["name"])),
        _ => return None,
    };
    let issue = &v["issue"];
    Some(GithubEvent {
        kind: Kind::Issue,
        number: issue["number"].as_u64()?,
        title: first_line(&issue["title"]),
        url: text(&issue["html_url"]),
        author: text(&issue["user"]["login"]),
        labels: labels(&issue["labels"]),
        added,
        body: cut(issue["body"].as_str().unwrap_or_default().trim(), BODY_CHARS),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ci_run(conclusion: &str, branch: &str, event: &str) -> Vec<u8> {
        json!({
            "action": "completed",
            "repository": {"full_name": "snemesh/navision-source", "default_branch": "main"},
            "workflow_run": {
                "id": 41383841524u64, "run_attempt": 2, "name": "CI", "event": event, "conclusion": conclusion,
                "head_branch": branch, "head_sha": "b1160a9", "html_url": "https://github.com/snemesh/navision-source/actions/runs/41383841524",
                "actor": {"login": "demo"}, "head_commit": {"message": "Benchmark: results\n\nlong body"}
            }
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn ci_failed_on_a_push_to_main_is_an_event_and_any_other_run_is_none() {
        let e = parse("workflow_run", &ci_run("failure", "main", "push")).unwrap().unwrap();
        assert_eq!((e.kind, e.repo.as_str(), e.number, e.attempt), (Kind::CiFailed, "snemesh/navision-source", 41383841524, 2));
        assert_eq!((e.title.as_str(), e.workflow.as_str(), e.sha.as_str()), ("Benchmark: results", "CI", "b1160a9"));
        assert!(parse("workflow_run", &ci_run("timed_out", "main", "push")).unwrap().is_some());
        assert_eq!(parse("workflow_run", &ci_run("success", "main", "push")).unwrap(), None, "green");
        assert_eq!(parse("workflow_run", &ci_run("failure", "claude/x", "push")).unwrap(), None, "another branch");
        assert_eq!(parse("workflow_run", &ci_run("failure", "main", "pull_request")).unwrap(), None, "a PR's CI");
    }

    #[test]
    fn a_pull_request_opened_and_an_issue_labelled_are_events_with_their_text_cut() {
        let body = "ж".repeat(BODY_CHARS + 50);
        let pr = json!({"action": "opened", "repository": {"full_name": "snemesh/navision-source"}, "pull_request": {
            "number": 812, "title": "Помощник: задачи по событию", "html_url": "u", "user": {"login": "some-contributor"},
            "head": {"ref": "claude/x"}, "body": body, "draft": true, "labels": [{"name": "agent"}]}});
        let e = parse("pull_request_target", pr.to_string().as_bytes()).unwrap().unwrap();
        assert_eq!((e.kind, e.number, e.draft, e.author.as_str()), (Kind::PullOpened, 812, true, "some-contributor"));
        assert_eq!((e.body.chars().count(), e.labels.clone()), (BODY_CHARS, vec!["agent".to_string()]));
        let closed = json!({"action": "closed", "repository": {"full_name": "a/b"}, "pull_request": {"number": 1}});
        assert_eq!(parse("pull_request", closed.to_string().as_bytes()).unwrap(), None);
        let labelled = json!({"action": "labeled", "repository": {"full_name": "a/b"}, "label": {"name": "bug"},
            "issue": {"number": 820, "title": "Dock", "labels": [{"name": "bug"}], "body": null}});
        let e = parse("issues", labelled.to_string().as_bytes()).unwrap().unwrap();
        assert_eq!((e.kind, e.number, e.added.as_deref(), e.body.as_str()), (Kind::Issue, 820, Some("bug"), ""));
        let edited = json!({"action": "edited", "repository": {"full_name": "a/b"}, "issue": {"number": 820}});
        assert_eq!(parse("issues", edited.to_string().as_bytes()).unwrap(), None);
    }

    #[test]
    fn a_pull_request_the_train_took_off_is_returned_and_other_labels_are_none() {
        let labelled = |label: &str| {
            json!({"action": "labeled", "repository": {"full_name": "snemesh/navision-source"}, "label": {"name": label}, "pull_request": {
                "number": 975, "title": "Помощник: архив", "html_url": "https://github.com/snemesh/navision-source/pull/975", "user": {"login": "demo"},
                "head": {"ref": "claude/archive", "sha": "c6283d74"}, "created_at": "2026-11-10T21:00:00Z", "labels": [{"name": label}]}})
            .to_string()
        };
        let e = parse("pull_request_target", labelled("train-red").as_bytes()).unwrap().unwrap();
        assert_eq!((e.kind, e.number, e.branch.as_str(), e.sha.as_str()), (Kind::PullReturned, 975, "claude/archive", "c6283d74"));
        assert_eq!((e.added.as_deref(), e.conflict(), e.opened), (Some("train-red"), false, 1_794_344_400_000));
        assert!(parse("pull_request_target", labelled("train-conflict").as_bytes()).unwrap().unwrap().conflict());
        assert_eq!(parse("pull_request_target", labelled("train").as_bytes()).unwrap(), None, "put on the train: nobody to tell");
        assert_eq!(parse("pull_request_target", labelled("bug").as_bytes()).unwrap(), None);
    }

    #[test]
    fn what_is_not_an_event_payload_is_an_error_and_an_unknown_event_is_none() {
        assert!(parse("issues", b"not json").is_err());
        assert!(parse("issues", br#"{"action":"opened"}"#).is_err(), "no repository");
        assert_eq!(parse("star", br#"{"repository":{"full_name":"a/b"}}"#).unwrap(), None);
    }
}
