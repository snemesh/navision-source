// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Risky code an agent writes: input reaching a shell or `eval`, HTML put
//! together from strings, untrusted data unpickled, TLS checks turned off,
//! a GitHub workflow that runs what an issue's title says.
//!
//! The rows are Anthropic's `security-guidance` plugin's (Apache-2.0,
//! github.com/anthropics/claude-plugins-official, `plugins/security-guidance/
//! hooks/patterns.py`), the ones that hold on one line, with their scope by
//! file kind. The plugin tells the agent (its hook's context); here the
//! human is told. Like the plugin, each rule speaks once per file in a
//! session, and documentation is not looked at; unlike it, only the work
//! itself is — files of the session's folder or project, not the agent's
//! scratch scripts beside it — and a line marked `guard:allow` is not. A
//! new kind is a row.

use super::rule::{added, allowed, clip, Act, Hit, Rule, Scope};
use crate::words::guard as w;
use nova_agent::guard::Severity;
use nova_words::lang::Text;
use regex::Regex;
use std::sync::OnceLock;

/// What a row looks at.
#[derive(Clone, Copy)]
enum Kind {
    /// JavaScript and TypeScript, HTML and Vue.
    Web,
    Python,
    Go,
    /// A GitHub Actions workflow.
    Workflow,
    /// Any source file.
    Any,
}

impl Kind {
    fn takes(self, path: &str) -> bool {
        let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
        match self {
            Kind::Web => matches!(ext, "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "html" | "htm" | "vue" | "svelte"),
            Kind::Python => ext == "py",
            Kind::Go => ext == "go",
            Kind::Workflow => path.contains("/.github/workflows/") && matches!(ext, "yml" | "yaml"),
            Kind::Any => !matches!(ext, "md" | "markdown" | "txt" | "rst" | "adoc"),
        }
    }
}

/// One row: its rule id, what it is, the files it looks at, the regex, the
/// words on the line that make it safe, and why it matters.
struct Row {
    id: &'static str,
    title: Text,
    kind: Kind,
    regex: &'static str,
    unless: &'static [&'static str],
    detail: Text,
}

const ROWS: &[Row] = &[
    Row { id: "code.workflow", title: w::WORKFLOW_INPUT, kind: Kind::Workflow, regex: r"\$\{\{\s*github\.(?:event\.(?:issue\.(?:title|body)|pull_request\.(?:title|body|head\.ref|head\.label)|comment\.body|review\.body|review_comment\.body|head_commit\.(?:message|author\.(?:email|name))|commits\b[^}]*\.(?:message|author)|pages\b[^}]*\.page_name|discussion\.(?:title|body))|head_ref\b)", unless: &["if:"], detail: w::WORKFLOW_INPUT_WHY },
    Row { id: "code.eval", title: w::EVAL, kind: Kind::Web, regex: r"(?:^|[^\w.$])eval\s*\(", unless: &[], detail: w::EVAL_WEB_WHY },
    Row { id: "code.eval", title: w::EVAL, kind: Kind::Python, regex: r"(?:^|[^\w.])(?:eval|exec)\s*\(", unless: &["literal_eval"], detail: w::EVAL_PYTHON_WHY },
    Row { id: "code.new-function", title: w::NEW_FUNCTION, kind: Kind::Web, regex: r"\bnew\s+Function\s*\(", unless: &[], detail: w::NEW_FUNCTION_WHY },
    Row { id: "code.exec", title: w::SHELL_STRING, kind: Kind::Web, regex: r"\bchild_process\.exec\s*\(|\bexecSync\s*\(|(?:^|[^\w.])exec\s*\(\s*`", unless: &[], detail: w::EXEC_WEB_WHY },
    Row { id: "code.html", title: w::HTML, kind: Kind::Web, regex: r"\.(?:inner|outer)HTML\s*=[^=]|\binsertAdjacentHTML\s*\(|\bdangerouslySetInnerHTML\b|\bdocument\.write(?:ln)?\s*\(", unless: &[], detail: w::HTML_WHY },
    Row { id: "code.pickle", title: w::PICKLE, kind: Kind::Python, regex: r"\b(?:pickle|cPickle|dill|cloudpickle|marshal)\.(?:loads?|Unpickler)\b|\bshelve\.open\s*\(|\bpd\.read_pickle\s*\(|\bjoblib\.load\s*\(", unless: &[], detail: w::PICKLE_WHY },
    Row { id: "code.shell", title: w::SHELL_STRING, kind: Kind::Python, regex: r"\bos\.(?:system|popen)\s*\(|\bsubprocess\.\w+\s*\([^)]*\bshell\s*=\s*True", unless: &[], detail: w::SHELL_PYTHON_WHY },
    Row { id: "code.yaml", title: w::YAML, kind: Kind::Python, regex: r"\byaml\.(?:load|load_all|unsafe_load)\s*\(", unless: &["SafeLoader", "safe_load", "CSafeLoader", "BaseLoader"], detail: w::YAML_WHY },
    Row { id: "code.torch-load", title: w::TORCH, kind: Kind::Python, regex: r"\btorch\.load\s*\(", unless: &["weights_only=True", "weights_only = True"], detail: w::TORCH_WHY },
    Row { id: "code.go-shell", title: w::SHELL_STRING, kind: Kind::Go, regex: r#"\bexec\.Command(?:Context)?\s*\(\s*(?:ctx\s*,\s*)?"(?:sh|bash|/bin/sh|/bin/bash)""#, unless: &[], detail: w::SHELL_GO_WHY },
    Row {
        id: "code.tls",
        title: w::TLS_OFF,
        kind: Kind::Any,
        regex: r"\bverify\s*=\s*False\b|\brejectUnauthorized\s*:\s*false\b|\bInsecureSkipVerify\s*:\s*true\b|_create_unverified_context\b|\bcheck_hostname\s*=\s*False\b|\bdanger_accept_invalid_certs\s*\(\s*true\s*\)|CURLOPT_SSL_VERIFYPEER\s*,\s*(?:0|false)\b|NODE_TLS_REJECT_UNAUTHORIZED\s*=\s*['\x22]?0", // guard:allow: the pattern itself
        unless: &[],
        detail: w::TLS_OFF_WHY,
    },
];

pub struct Code;

impl Rule for Code {
    fn check(&self, act: &Act, scope: &Scope, out: &mut Vec<Hit>) {
        let Act::Edit { file } = act else { return };
        if !scope.in_project(&file.path) {
            return;
        }
        static COMPILED: OnceLock<Vec<Regex>> = OnceLock::new();
        let compiled = COMPILED.get_or_init(|| ROWS.iter().map(|r| Regex::new(r.regex).expect("a row of the table compiles")).collect());
        let rows: Vec<(&Row, &Regex)> = ROWS.iter().zip(compiled).filter(|(r, _)| r.kind.takes(&file.path)).collect();
        if rows.is_empty() {
            return;
        }
        for (at, text) in added(file) {
            for (row, re) in &rows {
                if re.is_match(text) && !allowed(text) && !row.unless.iter().any(|w| text.contains(w)) && !out.iter().any(|h| h.rule == row.id) {
                    out.push(Hit { rule: row.id, severity: Severity::Medium, title: row.title.get().into(), detail: row.detail.get(), path: Some(file.path.clone()), line: at, excerpt: clip(text, 160), once: false });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{FileDiff, DIFF_LIMIT};

    fn rules(path: &str, text: &str) -> Vec<&'static str> {
        let file = FileDiff::edits(path, &[("", text)], DIFF_LIMIT);
        let mut out = Vec::new();
        Code.check(&Act::Edit { file: &file }, &super::super::rule::bare("/p", &[], "/h"), &mut out);
        out.iter().map(|h| h.rule).collect()
    }

    #[test]
    fn risky_lines_by_the_kind_of_file() {
        assert_eq!(rules("/p/a.js", "el.innerHTML = name;\n"), ["code.html"]);
        assert_eq!(rules("/p/a.tsx", "<div dangerouslySetInnerHTML={{__html: x}} />\n"), ["code.html"]);
        assert_eq!(rules("/p/a.py", "data = pickle.loads(blob)\n"), ["code.pickle"]);
        assert_eq!(rules("/p/a.py", "subprocess.run(cmd, shell=True)\n"), ["code.shell"]);
        assert_eq!(rules("/p/a.py", "requests.get(url, verify=False)\n"), ["code.tls"]); // guard:allow: made up for the test
        assert_eq!(rules("/p/src/net.rs", "builder.danger_accept_invalid_certs(true)\n"), ["code.tls"]); // guard:allow: made up for the test
        assert_eq!(rules("/p/.github/workflows/ci.yml", "      run: echo \"${{ github.event.issue.title }}\"\n"), ["code.workflow"]);
        assert_eq!(rules("/p/main.go", "exec.Command(\"sh\", \"-c\", line)\n"), ["code.go-shell"]);
        assert!(rules("/p/.github/workflows/ci.yml", "  group: ci-${{ github.event.pull_request.number || github.ref }}\n").is_empty(), "a number is no one's words");
        assert!(rules("/tmp/scratch/a.py", "data = pickle.loads(blob)\n").is_empty(), "the agent's scratch script is not the work");
    }

    #[test]
    fn safe_forms_docs_and_other_languages_pass() {
        for (path, text) in [
            ("/p/a.py", "cfg = yaml.load(f, Loader=yaml.SafeLoader)\n"),
            ("/p/a.py", "v = ast.literal_eval(s)\n"),
            ("/p/a.js", "if (a.innerHTML == b) {}\n"),
            ("/p/a.js", "const evaluate = (x) => x; retrieval(x)\n"),
            ("/p/README.md", "never write `el.innerHTML = x`\n"),
            ("/p/a.rs", "let html = format!(\"<b>{}</b>\", x); // innerHTML = no\n"),
            ("/p/a.py", "model = torch.load(p, weights_only=True)\n"),
        ] {
            assert!(rules(path, text).is_empty(), "{path}: {text}");
        }
        assert_eq!(rules("/p/a.py", "a = eval(x)\nb = eval(y)\n"), ["code.eval"], "once per file and rule");
    }
}
