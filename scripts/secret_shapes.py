# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What looks like a key, a token or a password, in any file of the sources
(scripts/check-public --source, scripts/hygiene.d/secret_literals.py).

The sources are open (docs/LICENSING.md): every tracked file goes out — the
tests, the comments, the docs and the fixtures too, not only what a release
carries (that is scripts/public_audit.py). Nobody can tell a made-up key from
a real one by looking at it, so none is written whole: whoever runs NovaOS
puts in keys of their own, and a test that needs a sample for a filter builds
it from parts (`format!("ghp_{}", "0123…")`, `"sk-ant-" + "x" * 30`), which
no rule here reads as a key.

The scan is pure: a path and its text in, findings out (`scan`); `tree` reads
the tracked files of a checkout. A finding that must stay (a third party's own
file) is a row of scripts/public-allow with its reason.
"""

import math
import re
import subprocess

import public_audit

# No text to read (pictures, fonts, sound, video).
BINARY = (".png", ".webp", ".jpg", ".jpeg", ".gif", ".ico", ".icns", ".ttf", ".otf", ".woff", ".woff2", ".pdf",
          ".h264s", ".wav", ".ogg", ".oga", ".mp4", ".gz", ".bin")

# A password in an address that is a placeholder's: «https://user:password@host».
PLACEHOLDER = re.compile(r"(?i)\A(?:pass(?:word|wd)?|пароль|secret|token|pwd|x+|\*+|•+|\.{3}|…)\Z")
# A value that says of itself it stands for one to be put in («your-api-key-here-123», gitleaks' stopwords).
STANDS_FOR = ("your", "example", "placeholder", "changeme", "xxxx")
# The least a generic value has of Shannon's bits a character to be a key and not a word.
ENTROPY = 3.5

# What each rule is, in words (the message of scripts/hygiene.d/secret_literals.py).
WHAT = {
    "secret-token": "ключ или токен сервиса",
    "secret-key": "закрытый ключ",
    "secret-url": "пароль в адресе",
    "secret-header": "ключ в заголовке Authorization",
    "secret-value": "значение ключа или пароля",
}

TOKEN = re.compile(
    r"\bsk-ant-[A-Za-z0-9_-]{8,}"
    r"|\bsk-(?:proj-|svcacct-)?(?=[A-Za-z_-]*\d)[A-Za-z0-9_-]{12,}"
    r"|\bgh[pousr]_[A-Za-z0-9]{16,}|\bgithub_pat_[A-Za-z0-9_]{20,}"
    r"|\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"
    r"|\bxox[abeprs]-[0-9A-Za-z-]{10,}|\bAIza[0-9A-Za-z_-]{30,}|\bglpat-[0-9A-Za-z_-]{16,}"
    r"|\b[sr]k_(?:live|test)_[0-9A-Za-z]{10,}|\bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}"
    r"|\bnpm_[A-Za-z0-9]{30,}|\bhf_[A-Za-z0-9]{30,}|\bya29\.[A-Za-z0-9_-]{20,}"
    r"|\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{5,}"
    r"|\bAGE-SECRET-KEY-1[0-9A-Z]{20,}")
# What a file must have for TOKEN to find anything in it: most files have none and are not read by it.
TOKEN_MARKS = ("sk-", "gh", "AKIA", "ASIA", "xox", "AIza", "glpat-", "k_live_", "k_test_", "SG.", "npm_", "hf_", "ya29.", "eyJ", "AGE-SECRET")
KEY_MARK = "PRIVATE KEY-----"
KEY = re.compile(r"-----BEGIN (?:[A-Z0-9]+ )*PRIVATE KEY-----")
# After «://»: a name, «:», the password, «@host».
URL_MARK = "://"
URL = re.compile(r"[^/\s:@\"'<>{}$`\\]{1,64}:([^/\s:@\"'<>{}$`\\]{4,})@[\w.-]")
# A run of the characters keys are written in (base64 and its URL form, hex, names with «-» and «_»).
RUN = re.compile(r"[A-Za-z0-9+/_~-]{12,}={0,2}")
# What stands right before a run that is a credential: a header's scheme, or the name it is given to.
BEFORE_HEADER = re.compile(r"(?i)(?:\bauthorization:\s*basic|\bbearer)\s+\Z")
BEFORE_VALUE = re.compile(r"(?i)(?:pass(?:word|wd)?|secret|token|api[_-]?key|access[_-]?key|private[_-]?key)[\"']?\s*[:=]\s*[\"']?\Z")
# How far back a name or a scheme is looked for.
BEFORE = 48
# A value goes on with these when it is code, not a key: a path, a call, a name with dots.
NOT_A_VALUE = tuple("./(:")
VALUE_MIN = 16


def entropy(s):
    return -sum(n / len(s) * math.log2(n / len(s)) for n in (s.count(c) for c in set(s)))


def _mixed(value):
    return bool(re.search(r"\d", value) and re.search(r"[A-Za-z]", value))


def _random(value):
    """A value under a key's name that is a key: letters with digits, or base64 by its
    look (both cases with «+», «/» or «=»), and no word said twice. A name
    (`token = long_function_name`) and «aaaa…» are neither."""
    base64 = bool(re.search(r"[a-z]", value) and re.search(r"[A-Z]", value) and re.search(r"[+/=]", value))
    if any(word in value.lower() for word in STANDS_FOR):
        return False
    return len(value) >= VALUE_MIN and (_mixed(value) or base64) and entropy(value) >= ENTROPY


def _spans(text):
    """(rule, start, end) of everything in the text that looks like a key."""
    if any(mark in text for mark in TOKEN_MARKS):
        for m in TOKEN.finditer(text):
            yield "secret-token", m.start(), m.end()
    if KEY_MARK in text:
        for m in KEY.finditer(text):
            yield "secret-key", m.start(), m.end()
    at = text.find(URL_MARK)
    while at >= 0:
        m = URL.match(text, at + len(URL_MARK))
        if m and not PLACEHOLDER.match(m.group(1)):
            yield "secret-url", m.start(1), m.end(1)
        at = text.find(URL_MARK, at + 1)
    for m in RUN.finditer(text):
        start, end = m.span()
        before = text[max(0, start - BEFORE):start]
        if BEFORE_HEADER.search(before):
            if _mixed(m.group()):
                yield "secret-header", start, end
        elif end - start >= VALUE_MIN and text[end:end + 1] not in NOT_A_VALUE and _random(m.group()) and BEFORE_VALUE.search(before):
            yield "secret-value", start, end


def scan(path, text):
    """Findings in one file's text (public_audit.Finding, so an allow row reads them).
    A place two rules name (a token given to a `token =`) is one finding, the first's."""
    found, taken = [], []
    for rule, start, end in _spans(text):
        if any(a < end and start < b for a, b in taken):
            continue
        taken.append((start, end))
        found.append(public_audit.Finding(rule, path, start, text[start:end], public_audit._context(text, start, end),
                                          public_audit._line(text, start, end)))
    return found


def line_of(text, offset):
    return text.count("\n", 0, offset) + 1


def tree(root):
    """(path, text) of every file of the checkout that is text: tracked by git, and new
    ones not yet added (a local run sees what the pull request will bring)."""
    r = subprocess.run(["git", "-C", root, "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
                       capture_output=True, check=True)
    for path in sorted(p for p in r.stdout.decode().split("\0") if p):
        if path.lower().endswith(BINARY):
            continue
        try:
            with open(f"{root}/{path}", "rb") as f:
                data = f.read()
        except OSError:  # a link to nowhere, a submodule's folder
            continue
        if b"\0" in data[:4096]:
            continue
        yield path, data.decode("utf-8", "replace")


def findings(root, allow=None):
    """What looks like a key in the checkout and no row of scripts/public-allow lets out:
    (finding, line number)."""
    allow = public_audit.load_allow() if allow is None else allow
    out = []
    for path, text in tree(root):
        for f in scan(path, text):
            if not public_audit.allowed(f, allow):
                out.append((f, line_of(text, f.offset)))
    return out
