# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""What must not go public: the rules of scripts/check-public and the scan of
one file's bytes against them (docs/INSTALL.md, «Выкладка для всех»).

NovaOS's code is private; its builds and site are copied to a public
repository (scripts/publish-public). Before they go, every file in them —
scripts, configs, the design, the site, the strings in the programs — is
read for what says whose machine it was built on: LAN addresses, machine
names, home folders, the author's and contributors' names and addresses,
keys and tokens, names of private repositories, debug info with build paths.

The names of people are kept here as hashes of their words (PERSONAL): this
file ships in the release itself, and a list of the names it hides would be
the very thing it hides. `scripts/check-public --hash WORD` prints the line
for a new one.

A finding that is meant to be public goes to scripts/public-allow with the
reason (ALLOW_FILE). The scan is pure: bytes in, findings out (`scan`), so
the tests and scripts/hygiene.d/public_tree.py use it without archives.
"""

import fnmatch
import hashlib
import os
import re
import struct

ALLOW_FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "public-allow")

# sha256(word)[:16] of the lowercase words that name a person: the author's
# names and their forms, mail names of the author and of contributors whose
# addresses are in the private history (#1265).
# The author's surname: it is public on licence lines only (scripts/public-allow).
PERSONAL = {"2f18c2e5ed525618"}  # Local publishers may add hashes with check-public --hash.
# A word of a name is a run of letters; shorter ones are no names here.
WORD = re.compile(r"[^\W\d_]{4,}")
# A name glued to others without a space (a login as «AnnaSmithDev»): its capitalized parts are words too.
PART = re.compile(r"[^\W\d_a-zа-яё][a-zа-яё]{3,}")

OCTET = r"(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)"
# Folders under /home and /Users that are examples, not someone's: tests,
# placeholders and the CI runners' own users. A login is lowercase after its
# first letter: «/home/usH…» in a program is a cut string, not a folder.
PLACEHOLDER_HOMES = {
    "user", "username", "someone", "u", "you", "me", "alice", "bob", "ubuntu", "runner", "name",
    "test", "tester", "demo", "nova", "x", "foo", "example", "shared", "guest", "admin", "root",
}
# A program's strings lie end to end: «/home/user» and then «dispatcher.json»
# read as one login «userdispatcher.json». A placeholder followed by a file
# name is that, not someone's folder: no login ends in «.json».
JOINED_FILE = re.compile(
    "(?:" + "|".join(sorted(PLACEHOLDER_HOMES, key=len, reverse=True)) + r")[a-z0-9_-]+"
    r"\.(?:json|toml|rs|md|txt|html|js|css|sh|py|ya?ml|svg|png|webp|xml|conf|desktop|log)\Z")
# A program's strings lie end to end: «/home» and then «/snap» (a list of the
# system's own folders, nova-files) read as the folder of a login «snap». The
# root's own folders are no one's login.
ROOT_FOLDERS = {
    "bin", "boot", "dev", "efi", "etc", "lib", "lib64", "media", "mnt", "opt", "proc", "root", "run",
    "sbin", "snap", "srv", "sys", "tmp", "usr", "var",
}
# Mail services whose addresses are people's (a company's own domain is its).
PERSONAL_MAIL = (r"(?:gmail|googlemail|yahoo|yandex|ya|mail|inbox|bk|list|rambler|ukr|i|icloud|me|mac|outlook|hotmail|live|msn"
                 r"|proton|protonmail|pm|gmx|web|aol|seznam|zoho)")

# The name before «@» of an address, read back from the domain.
LOCAL_PART = re.compile(r"[A-Za-z0-9._%+-]+\Z")

# A licence header line of ours, as scripts/license-headers writes it in a file's comment syntax:
# «// SPDX-License-Identifier: …» or «// Copyright (c) 2026 Name <address>» (also «#» and «<!-- … -->»).
# Only such a whole line may let out its author's name and address (allow rule «licence-line»):
# the same name or address anywhere else in a file is still a finding.
LICENCE_LINE = re.compile(r"^(?://|#|<!--) ?(?:SPDX-License-Identifier: \S+|Copyright \(c\) \d{4} [^<>]+ <[^<>]+>)(?: -->)?$")
# A licence line is short; a longer line around a match is no header line of ours.
LINE_MAX = 300
LICENCE_ROW = "licence-line"
LICENCE_RULES = ("personal-mail", "person")

# (rule, what it is in words, pattern). Patterns run on text decoded from the
# bytes as UTF-8 with the undecodable left as U+FFFD, so a program's strings
# and a script's lines are read alike.
RULES = [
    ("lan-address", "адрес локальной сети",
     re.compile(rf"(?<![\d.])(?:192\.168|10\.{OCTET}|172\.(?:1[6-9]|2\d|3[01]))\.{OCTET}\.{OCTET}(?!\d|\.\d)")),
    ("machine-name", "имя машины",
     re.compile(r"(?i)\bbuildserver\b|-(?:Mac-Studio|MacBook-(?:Pro|Air)|Mac-mini|iMac)\b")),
    ("home-path", "домашняя папка",
     re.compile(r"/(?:home|Users)/([A-Za-z_][a-z0-9_.-]{0,31})(?![A-Za-z0-9])")),
    ("private-repo", "закрытый репозиторий",
     # navision is public, also glued to the next string of a program («snemesh/navisionc.Claude»);
     # a name that goes on after it with «-», «_» or «.» is another repository.
     re.compile(r"(?i)(?<!/home/)(?<!/Users/)(?<![\w.])snemesh/(?!navision(?:-source)?(?:\.git)?(?![-_.]))[A-Za-z0-9_.-]+")),
    ("personal-mail", "личная почта",
     # The domain first: a search from every letter for a local part is slow on 16 MB of code.
     re.compile(rf"(?i)@{PERSONAL_MAIL}\.[a-z]{{2,3}}\b")),
    ("private-config", "чужая личная папка настроек",
     re.compile(r"(?i)/(?:home|Users)/[^/\s]+/(?:\.config/Claude|Library/Application Support/Claude|\.claude|\.codex|\.ssh)\b")),
    ("token", "ключ или токен",
     re.compile(r"\bsk-ant-[A-Za-z0-9_-]{20,}|\bsk-(?:proj-)?[A-Za-z0-9]{32,}|\bgh[pousr]_[A-Za-z0-9]{36}\b"
                r"|\bgithub_pat_[A-Za-z0-9_]{50,}|\bAKIA[0-9A-Z]{16}\b|\bxox[abprs]-[0-9A-Za-z-]{10,}"
                r"|\bAIza[0-9A-Za-z_-]{35}\b|\bglpat-[0-9A-Za-z_-]{20}\b")),
    ("private-key", "закрытый ключ",
     re.compile(r"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----\s*[A-Za-z0-9+/=]{40,}")),
]


class Finding:
    def __init__(self, rule, path, offset, text, context, line=None):
        self.rule, self.path, self.offset, self.text, self.context = rule, path, offset, text, context
        # The whole line the text is on: a licence row lets a name out only on a licence line.
        self.line = text if line is None else line
        # Where it is shown: the path with its archive («novaos-x86_64.tar.gz!scripts/a»).
        self.where = path

    def __str__(self):
        return f"{self.rule:<14} {self.where}: {self.text}    …{self.context}…"


def placeholder_home(name):
    """A folder under /home or /Users that is no one's: an example, or one
    joined to the file name after it in a program's strings."""
    name = name.lower()
    return name in PLACEHOLDER_HOMES or name in ROOT_FOLDERS or bool(JOINED_FILE.match(name))


def personal_hash(word):
    return hashlib.sha256(word.lower().encode()).hexdigest()[:16]


def _context(text, start, end):
    a, b = max(0, start - 50), min(len(text), end + 50)
    return re.sub(r"[\x00-\x1f�]+", " ", text[a:b]).strip()


def _line(text, start, end):
    """The whole line that text[start:end] is on, or «» when it is longer than LINE_MAX
    (a header line is short; a long line is a program's strings, never a header of ours)."""
    a = text.rfind("\n", max(0, start - LINE_MAX), start)
    b = text.find("\n", end, end + LINE_MAX)
    if (a < 0 and start > LINE_MAX) or (b < 0 and end + LINE_MAX < len(text)):
        return ""
    return text[a + 1:len(text) if b < 0 else b].strip()


def _occurrences(text, word):
    at = text.find(word)
    while at >= 0:
        yield at
        at = text.find(word, at + 1)


def scan(path, data):
    """Findings in one file: `path` as it will be public (also scanned, a
    file's name says things too), `data` its bytes."""
    text = data.decode("utf-8", "replace") if isinstance(data, bytes) else data
    found = []
    for subject, offset0 in ((path, -1), (text, 0)):
        for rule, _, pattern in RULES:
            for m in pattern.finditer(subject):
                if rule == "home-path" and placeholder_home(m.group(1)):
                    continue
                start, end = m.start(), m.end()
                if rule == "personal-mail":
                    local = LOCAL_PART.search(subject, max(0, start - 64), start)
                    if not local:
                        continue
                    start = local.start()
                found.append(Finding(rule, path, start if offset0 == 0 else -1, subject[start:end],
                                     _context(subject, start, end), _line(subject, start, end)))
        # Unique words first: a program has millions of words and few distinct. Every place
        # the name is in is a finding of its own: a header line may not hide one on another line.
        words = set(WORD.findall(subject))
        words |= {part for word in words if not word.islower() and not word.isupper() for part in PART.findall(word)}
        for word in words:
            if personal_hash(word) in PERSONAL:
                for at in _occurrences(subject, word):
                    found.append(Finding("person", path, at if offset0 == 0 else -1, word,
                                         _context(subject, at, at + len(word)), _line(subject, at, at + len(word))))
    if isinstance(data, bytes):
        debug = debug_sections(data)
        if debug:
            found.append(Finding("debug-info", path, 0, ", ".join(debug),
                                 "отладочные секции с путями сборки: собирать без debug или strip -d"))
    return found


def debug_sections(data):
    """Names of the debug-info sections of an ELF or a 64-bit Mach-O file
    (they carry the source paths of the build); [] for anything else."""
    if data[:4] == b"\x7fELF" and data[4] == 2:
        return _elf_debug(data)
    if data[:4] == b"\xcf\xfa\xed\xfe":
        return _macho_debug(data)
    return []


def _elf_debug(data):
    little = data[5] == 1
    e = "<" if little else ">"
    try:
        shoff, = struct.unpack_from(e + "Q", data, 0x28)
        shentsize, shnum, shstrndx = struct.unpack_from(e + "HHH", data, 0x3A)
        str_off, = struct.unpack_from(e + "Q", data, shoff + shstrndx * shentsize + 0x18)
        names = []
        for i in range(shnum):
            name_off, = struct.unpack_from(e + "I", data, shoff + i * shentsize)
            end = data.index(b"\0", str_off + name_off)
            name = data[str_off + name_off:end].decode("ascii", "replace")
            if name.startswith((".debug_", ".zdebug_")):
                names.append(name)
        return names
    except (struct.error, ValueError):
        return []


def _macho_debug(data):
    try:
        ncmds, = struct.unpack_from("<I", data, 16)
        off, names = 32, []
        for _ in range(ncmds):
            cmd, size = struct.unpack_from("<II", data, off)
            if cmd == 0x19:  # LC_SEGMENT_64
                seg = data[off + 8:off + 24].rstrip(b"\0").decode("ascii", "replace")
                if seg == "__DWARF":
                    names.append(seg)
            off += size
        return names
    except struct.error:
        return []


def load_allow(path=ALLOW_FILE):
    """Rows of scripts/public-allow: (rule, path glob, regex of the text)."""
    rows = []
    if not os.path.exists(path):
        return rows
    with open(path, encoding="utf-8") as f:
        for n, line in enumerate(f, 1):
            line = line.split(" #", 1)[0].strip()
            if not line or line.startswith("#"):
                continue
            parts = line.split(None, 2)
            if len(parts) != 3:
                raise ValueError(f"{path}:{n}: нужно «правило  путь  текст  # почему»")
            rows.append((parts[0], parts[1], re.compile(parts[2])))
    return rows


def allowed(finding, allow):
    """Whether a row lets the finding out. A «licence-line» row lets a name or address out
    only where it is on a licence header line of ours (LICENCE_LINE), in any file."""
    for rule, glob, text in allow:
        if rule == LICENCE_ROW:
            ok = finding.rule in LICENCE_RULES and bool(LICENCE_LINE.search(finding.line))
        else:
            ok = rule in ("*", finding.rule)
        if ok and fnmatch.fnmatchcase(finding.path, glob) and text.search(finding.text):
            return True
    return False
