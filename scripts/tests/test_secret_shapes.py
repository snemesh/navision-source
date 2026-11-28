# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""scripts/secret_shapes.py finds what reads as a key in the sources, lets a sample built
from parts be, and the checks on it (check-public --source, check-hygiene) say so.

    python3 -m unittest scripts/tests/test_secret_shapes.py

Every sample here is built from parts, as the rule asks of every test: this file is read by it too.
"""

import importlib.machinery
import importlib.util
import os
import re
import subprocess
import sys
import tempfile
import unittest

SCRIPTS = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
sys.path.insert(0, SCRIPTS)
import secret_shapes  # noqa: E402

_loader = importlib.machinery.SourceFileLoader("secret_literals", os.path.join(SCRIPTS, "hygiene.d", "secret_literals.py"))
secret_literals = importlib.util.module_from_spec(importlib.util.spec_from_loader("secret_literals", _loader))
_loader.exec_module(secret_literals)

BODY = "0123456789abcdefABCDEF0123456789abcd"
PEM = "-----BEGIN OPENSSH PRIVATE" + " KEY-----"
# (rule, a line of a file that holds one whole)
WHOLE = [
    ("secret-token", 'let token = "' + "ghp_" + BODY + '";'),
    ("secret-token", "gh token " + "ghp_" + "abcdefghijklmnop1234"),
    ("secret-token", "API_KEY: " + "sk-ant-" + "api03-abcdefghijkl"),
    ("secret-token", 'r.type("' + "sk-proj-" + 'good-0123456789")'),
    ("secret-token", "AWS_ACCESS_KEY_ID=" + "AKIA" + "QWERTZUIOP234567"),
    ("secret-token", "STRIPE_KEY=" + "sk_live" + "_4eC39HqLyjWDarjtT1zdp7dc"),
    ("secret-token", "github_pat" + "_11ABCDEFG0abcdefghijkl_mnop"),
    ("secret-token", "xoxb" + "-123456789012-abcdefghij"),
    ("secret-key", PEM + "\\nb3BlbnNzaC1rZXk"),
    ("secret-key", "-----BEGIN PRIVATE" + " KEY-----"),
    ("secret-url", "git clone https://me:" + "s3cretPass" + "@example.com/r.git"),
    ("secret-url", "postgresql://me:" + "hunter2" + "@db/limits"),
    ("secret-header", "Authorization: Basic " + "YWRtaW46aHVudGVyMg=="),
    ("secret-header", 'curl -H "Authorization: Bearer ' + 'abcDEF1234567890xyz"'),
    ("secret-value", 'api_key = "' + "f9K2xQ7mP4" + 'vL8nR3tZ6w"'),
    ("secret-value", "\\nsecret=" + "DBeLBvEgGuGygDm+XnkxyQ==" + "\\niv="),
    ("secret-value", "xdgtoken=" + "18179adf579a7a904ce73754964b1ec3"),
]
# The same samples as a test writes them after this rule: no whole one in the file's text.
PARTS = [
    'let token = &format!("ghp_{}", "' + BODY + '");',
    'concat!("gh to", "ken ghp_", "abcdefghij", "klmnop1234")',
    'concat!("API_KEY: sk-ant-", "api03-abcdefghijkl")',
    'r.type("sk-proj-good-" + "0123456789")',
    'concat!("AWS_ACCESS_KEY_ID=AKIA", "QWERTZUIOP234567\\n")',
    'concat!("-----BEGIN OPENSSH PRIVATE", " KEY-----\\nb3BlbnNzaC1rZXk\\n")',
    'concat!("https://bob:hun", "ter2@git.example/x")',
    'concat!("curl: > Authorization: Basic YWRtaW46", "aHVudGVyMg==")',
    'concat!(r#"api_key = "f9K2xQ7mP4"#, r#"vL8nR3tZ6w""#)',
]
# What is no key: placeholders, names, code, the patterns of the filters themselves.
QUIET = [
    "https://user:password@host", "scheme://user:•••@host", "https://bob:<скрыто>@git.example/x", "https://x-access-token:abc@github.com/o/r",
    "ssh://git@github.com:22/o/r.git", "http://localhost:8080/a@b",
    'api_key = "your-api-key-here-123"', 'password = "aaaaaaaaaaaaaaaaaaaa"', 'PASSWORD = "nova-test-password"',
    'token = os.environ["GITHUB_TOKEN"]', "let token = asked.asks_token().unwrap();", "let secret = read_secret_from_the_keyring(path)?;",
    'const TOKEN_KIND: &str = "subscription_token";', "secret: crate::keys::derive_session_secret_v2(&shared),",
    "Authorization: Bearer <token>", "Authorization: Bearer $OPENAI_API_KEY", "basic usage: authorization is asked once",
    "a bearer authentication_scheme_of_the_server", "AKIA in prose", "-----BEGIN PUBLIC KEY-----", "the task-0123456789-abcdef log",
    r'regex: r"\b(ghp_[0-9A-Za-z]{36})\b"', r're.compile(r"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----")', r'r"\bsk-ant-[A-Za-z0-9_-]{20,}"',
    '"api_message_id":"msg_01' + 'AbCdEfGhIjKlMnOpQrStUv"', "sha256: 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
]


def rules(text):
    return [f.rule for f in secret_shapes.scan("a.rs", text)]


class Shapes(unittest.TestCase):
    def test_a_whole_key_is_found_under_its_rule(self):
        for rule, text in WHOLE:
            self.assertEqual(rules(text), [rule], text[:12])

    def test_a_sample_built_from_parts_is_not(self):
        for text in PARTS:
            self.assertEqual(rules(text), [], text)

    def test_placeholders_names_and_patterns_are_not(self):
        for text in QUIET:
            self.assertEqual(rules(text), [], text)

    def test_a_finding_is_the_value_alone_with_its_line(self):
        text = "one\ntwo\n" + WHOLE[10][1] + "\n"
        f, = secret_shapes.scan("a.sh", text)
        self.assertEqual((f.text, secret_shapes.line_of(text, f.offset)), ("s3cret" + "Pass", 3))

    def test_a_token_under_a_name_is_one_finding(self):
        self.assertEqual(rules("GH_TOKEN=" + "ghp_" + BODY), ["secret-token"])


class Tree(unittest.TestCase):
    """A checkout with a key in a test, a comment, a doc and a fixture: each is found, by both checks."""

    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.root = self.dir.name
        subprocess.run(["git", "init", "-q", self.root], check=True)
        self.files = {
            "crates/a/src/tests.rs": "#[test]\nfn t() {\n    " + WHOLE[0][1] + "\n}\n",
            "crates/a/src/lib.rs": "//! Like AWS's own `" + "AKIA" + "IOSFODNN7EXAMPLE" + "`.\npub fn f() {}\n",
            "docs/how.md": "# How\n\n    " + WHOLE[11][1] + "\n",
            "crates/a/tests/fixtures/x.jsonl": '{"ok":1}\n{"line":"' + WHOLE[12][1] + '"}\n',
        }
        self.write({**self.files, "crates/a/src/clean.rs": "\n".join(PARTS + QUIET) + "\n", "site/a.png": WHOLE[0][1]})

    def tearDown(self):
        self.dir.cleanup()

    def write(self, files):
        for path, text in files.items():
            full = os.path.join(self.root, path)
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "w", encoding="utf-8") as f:
                f.write(text)

    def test_every_kind_of_file_is_read(self):
        found = sorted((f.path, line, f.rule) for f, line in secret_shapes.findings(self.root, allow=[]))
        self.assertEqual(found, [
            ("crates/a/src/lib.rs", 1, "secret-token"),
            ("crates/a/src/tests.rs", 3, "secret-token"),
            ("crates/a/tests/fixtures/x.jsonl", 2, "secret-header"),
            ("docs/how.md", 3, "secret-url"),
        ])

    def test_an_allow_row_lets_a_third_partys_file_out(self):
        self.write({"vendor/x/doc.scd": WHOLE[16][1] + "\n"})
        self.assertIn("vendor/x/doc.scd", [f.path for f, _ in secret_shapes.findings(self.root, allow=[])])
        row = [("secret-value", "vendor/x/*", re.compile("^[0-9a-f]{32}$"))]
        self.assertNotIn("vendor/x/doc.scd", [f.path for f, _ in secret_shapes.findings(self.root, row)])

    def test_hygiene_names_the_place_and_never_the_value(self):
        said = secret_literals.check(self.root)
        self.assertEqual(len(said), 4, said)
        self.assertTrue(any(line.startswith("docs/how.md:3: пароль в адресе") for line in said), said)
        for line in said:
            for _, text in WHOLE:
                for f in secret_shapes.scan("a", text):
                    self.assertNotIn(f.text, line)

    def test_a_tree_without_keys_passes(self):
        for path in self.files:
            os.remove(os.path.join(self.root, path))
        self.assertEqual(secret_literals.check(self.root), [])


class OurTree(unittest.TestCase):
    def test_the_sources_hold_no_key(self):
        root = os.path.dirname(SCRIPTS)
        self.assertEqual([(f.path, line, f.rule) for f, line in secret_shapes.findings(root)], [])

    def test_check_public_source_says_so(self):
        r = subprocess.run([os.path.join(SCRIPTS, "check-public"), "--source"], capture_output=True, text=True)
        self.assertEqual((r.returncode, r.stdout.strip()), (0, "check-public: ключей, токенов и паролей в исходниках не найдено"), r.stderr)


if __name__ == "__main__":
    unittest.main()
