# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""scripts/check-public finds what must not go public and lets the rest be.

    python3 -m unittest scripts/tests/test_check_public.py
"""

import importlib.machinery
import importlib.util
import io
import os
import struct
import sys
import tarfile
import tempfile
import unittest

SCRIPTS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
sys.path.insert(0, SCRIPTS)
import public_audit  # noqa: E402

_loader = importlib.machinery.SourceFileLoader("check_public", os.path.join(SCRIPTS, "check-public"))
check_public = importlib.util.module_from_spec(importlib.util.spec_from_loader("check_public", _loader))
_loader.exec_module(check_public)


# Built here: the sources hold nothing that reads as a key, a header of one either (scripts/secret_shapes.py).
PEM = "-----BEGIN PRIVATE" + " KEY-----"


def rules(path, text):
    return sorted({f.rule for f in public_audit.scan(path, text.encode())})


def elf(sections):
    """A 64-bit little-endian ELF with only a section table of these names."""
    names = b"\0" + b"".join(n.encode() + b"\0" for n in sections) + b".shstrtab\0"
    shoff = 64 + len(names)
    header = bytearray(64)
    header[:6] = b"\x7fELF\x02\x01"
    count = len(sections) + 2  # the null section, the names, .shstrtab
    struct.pack_into("<Q", header, 0x28, shoff)
    struct.pack_into("<HHH", header, 0x3A, 64, count, count - 1)
    table = bytearray(64 * count)
    offset = 1
    for i, n in enumerate(sections, 1):
        struct.pack_into("<I", table, i * 64, offset)
        offset += len(n) + 1
    struct.pack_into("<I", table, (count - 1) * 64, offset)
    struct.pack_into("<Q", table, (count - 1) * 64 + 0x18, 64)
    return bytes(header) + names + bytes(table)


def macho(segments):
    cmds = b"".join(struct.pack("<II16s", 0x19, 72, s.encode()) + bytes(48) for s in segments)
    return struct.pack("<IIIIIII", 0xFEEDFACF, 0x0100000C, 0, 2, len(segments), len(cmds), 0) + bytes(4) + cmds


class Rules(unittest.TestCase):
    def test_what_is_personal_is_found(self):
        self.assertEqual(rules("a.py", 'HOST = "10.77.0.77"'), ["lan-address"])
        self.assertEqual(rules("a.py", "ssh 10.1.2.3 and 172.20.0.9"), ["lan-address"])
        self.assertEqual(rules("a.rs", 'cwd: "/home/jdoe/projects"'), ["home-path"])
        self.assertEqual(rules("a.rs", "/Users/jdoe/Library"), ["home-path"])
        self.assertEqual(rules("a.md", "mail me at j.doe@gmail.com"), ["personal-mail"])
        self.assertEqual(rules("a.sh", "on buildserver's runner"), ["machine-name"])
        self.assertEqual(rules("a.sh", "built on Johns-Mac-Studio.local"), ["machine-name"])
        self.assertEqual(rules("a.sh", "git clone https://github.com/snemesh/some-private-repo"), ["private-repo"])
        self.assertEqual(rules("a.sh", "token ghp_" + "a1" * 18), ["token"])
        self.assertEqual(rules("a.sh", "key sk-ant-" + "x" * 30), ["token"])
        self.assertEqual(rules("a.pem", PEM + "\n" + "QUJD" * 16), ["private-key"])

    def test_examples_and_the_public_repository_are_not(self):
        for text in ("http://192.0.2.29:8080", "http://localhost:8000/v1", "/home/user/projects", "/home/someone/.cargo",
                     "/Users/runner/work/NovaOS", "github.com/snemesh/navision", "snemesh is a login, not a repo",
                     "noreply@anthropic.com", "v10.2.3.4.5", "1.192.168.0.1", "AKIA in prose", PEM):
            self.assertEqual(rules("a.txt", text), [], text)

    def test_a_cut_string_in_a_program_is_no_home(self):
        self.assertEqual(rules("bin", "H D$ /home/usH f @"), [])

    def test_a_placeholder_joined_to_a_file_name_is_no_home(self):
        # nova-eval: «/home/user» and «dispatcher.json» end to end in the program.
        self.assertEqual(rules("bin", "p  /home/userdispatcher.json[  {"), [])
        self.assertEqual(rules("bin", "/Users/runnerconfig.toml"), [])
        # A real login stays a finding, with a file after it or a name like a placeholder's.
        self.assertEqual(rules("bin", "/home/jdoedispatcher.json"), ["home-path"])
        self.assertEqual(rules("bin", "/home/username2/x"), ["home-path"])
        self.assertEqual(rules("bin", "/home/userjdoe/x"), ["home-path"])

    def test_the_root_folders_end_to_end_are_no_home(self):
        # nova-files: its list of the system's folders, «/home» then «/snap», in the program.
        self.assertEqual(rules("bin", "/boot/efi/home/snap/usr/var"), [])
        self.assertEqual(rules("bin", "/home/snapper/x"), ["home-path"])

    def test_the_public_repository_glued_to_a_string_is_not_private(self):
        # nova-comp: «snemesh/navision» and then «c.Claude» end to end in the program.
        self.assertEqual(rules("bin", "d@snemesh/navisionc.Claude"), [])
        self.assertEqual(rules("a.sh", "git clone https://github.com/snemesh/navision.git"), [])
        self.assertEqual(rules("a.sh", "https://github.com/snemesh/navision-source.git"), [])
        self.assertEqual(rules("a.sh", "snemesh/navision-private"), ["private-repo"])
        self.assertEqual(rules("a.sh", "snemesh/navision_old"), ["private-repo"])

    def test_a_person_is_found_by_the_hash_of_a_word(self):
        word = "Zyxwvutname"
        public_audit.PERSONAL.add(public_audit.personal_hash(word))
        try:
            self.assertEqual(rules("a.html", f"<span>{word} · Max</span>"), ["person"])
            self.assertEqual(rules("a.html", f"<span>{word}s</span>"), [], "a longer word is another word")
            self.assertEqual(rules("a.rs", f'login: "Anna{word}Dev"'), ["person"], "a name glued into a login")
        finally:
            public_audit.PERSONAL.discard(public_audit.personal_hash(word))

    def test_no_name_is_written_in_the_list_of_names(self):
        for h in public_audit.PERSONAL:
            self.assertRegex(h, r"^[0-9a-f]{16}$")

    def test_a_file_name_is_read_too(self):
        self.assertEqual(rules("home/x/192.168.1.1.txt", ""), ["lan-address"])


class Programs(unittest.TestCase):
    def test_debug_info_of_an_elf(self):
        self.assertEqual(public_audit.debug_sections(elf([".text", ".debug_info", ".debug_line"])), [".debug_info", ".debug_line"])
        self.assertEqual(public_audit.debug_sections(elf([".text", ".symtab"])), [])
        found = public_audit.scan("target/release/x", elf([".debug_str"]))
        self.assertEqual([f.rule for f in found], ["debug-info"])

    def test_dwarf_of_a_mach_o(self):
        self.assertEqual(public_audit.debug_sections(macho(["__TEXT", "__DWARF"])), ["__DWARF"])
        self.assertEqual(public_audit.debug_sections(macho(["__TEXT", "__LINKEDIT"])), [])

    def test_a_string_inside_a_program(self):
        data = b"\x7fELF\x02\x01" + bytes(200) + b"\x00Example http://10.77.0.78:8080\x00" + bytes(10)
        self.assertIn("lan-address", [f.rule for f in public_audit.scan("bin", data)])


class Allow(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.path = os.path.join(self.dir.name, "allow")
        with open(self.path, "w") as f:
            f.write("# comment\nprivate-repo  scripts/get-*  ^snemesh/some-private-repo$  # why\n*  docs/x.md  .  # anything there\n")

    def tearDown(self):
        self.dir.cleanup()

    def test_a_row_lets_its_finding_out_and_no_other(self):
        allow = public_audit.load_allow(self.path)
        f = public_audit.scan("scripts/get-novaos", b"REPO=snemesh/some-private-repo")[0]
        self.assertTrue(public_audit.allowed(f, allow))
        other = public_audit.scan("scripts/other", b"REPO=snemesh/some-private-repo")[0]
        self.assertFalse(public_audit.allowed(other, allow), "another file")
        vox = public_audit.scan("scripts/get-novaos", b"snemesh/another-repo")[0]
        self.assertFalse(public_audit.allowed(vox, allow), "another text")
        self.assertTrue(public_audit.allowed(public_audit.scan("docs/x.md", b"10.0.0.7")[0], allow))

    def test_a_row_without_its_parts_is_an_error(self):
        with open(self.path, "w") as f:
            f.write("private-repo scripts/x\n")
        with self.assertRaises(ValueError):
            public_audit.load_allow(self.path)

    def test_the_repository_list_reads(self):
        self.assertTrue(public_audit.load_allow())

    def test_the_licence_names_its_licensor_and_nothing_else_does(self):
        """LICENSE goes to the site (publish-public --site) and into every build
        (licenses/LICENSE): its Notice names the licensor on purpose."""
        allow = public_audit.load_allow()
        with open(os.path.join(SCRIPTS, "..", "LICENSE"), "rb") as f:
            text = f.read()
        for path in ("LICENSE", "licenses/LICENSE", "Remote Navision.app/Contents/Resources/licenses/LICENSE"):
            found = public_audit.scan(path, text)
            self.assertTrue(found, "the Notice names a person: the rows below must be what lets it out")
            self.assertEqual([str(f) for f in found if not public_audit.allowed(f, allow)], [], path)
        elsewhere = public_audit.scan("docs/x.md", text)
        self.assertTrue([f for f in elsewhere if not public_audit.allowed(f, allow)], "the same line in another file")

    def test_a_licence_line_of_ours_lets_its_holder_out_and_no_other_mention_does(self):
        """The holder's name and address pass on a licence header line in any file (the header
        is the licence's own author line, 25.11), and nowhere else: not in a comment, not in a
        doc, and not on a second line of a file that has its header."""
        allow = public_audit.load_allow()

        def stray(path, data):
            return [str(f) for f in public_audit.scan(path, data) if not public_audit.allowed(f, allow)]

        rs = b"// SPDX-License-Identifier: FSL-1.1-ALv2\n// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>\nfn main() {}\n"
        self.assertEqual(stray("crates/x/src/a.rs", rs), [], "the header line of a Rust file")
        self.assertEqual(stray("scripts/x.py", b"#!/usr/bin/env python3\n# SPDX-License-Identifier: FSL-1.1-ALv2\n"
                                               b"# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>\n"), [],
                         "the header line of a script after its shebang")
        self.assertEqual(stray("docs/y.html", b"<!doctype html>\n<!-- Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com> -->\n"),
                         [], "the header line of an html page")
        self.assertTrue(stray("crates/x/src/a.rs", b"// write to snemesh@gmail.com for access\n"),
                        "the address in a comment is no licence line")
        self.assertTrue(stray("docs/x.md", b"Contact snemesh@gmail.com\n"), "the address in a doc")
        self.assertTrue(stray("crates/x/src/a.rs", rs + b"// reviewed by Nemesh\n"),
                        "a name on another line of a file that has its header")
        self.assertTrue(stray("crates/x/src/a.rs", b"// Copyright (c) 2026 Other <other@example.org>\n"
                                                   b"// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>\n"
                                                   + b"x" * 400 + b" snemesh@gmail.com\n"),
                        "an address in a line too long to be a header")

    def test_a_mail_address_still_requires_an_explicit_exception(self):
        found = public_audit.scan("docs/sample.md", b"mail qa.person@gmail.com")
        self.assertTrue(any(f.rule == "personal-mail" for f in found))
        self.assertFalse(any(public_audit.allowed(f, []) for f in found))


class Archives(unittest.TestCase):
    def test_inside_a_tar_by_its_inner_path_and_its_owner(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "novaos-x86_64.tar.gz")
            with tarfile.open(path, "w:gz") as tar:
                for name, text, uname in (("novaos-abc/scripts/a", b"HostName 10.77.0.77\n", "root"),
                                          ("novaos-abc/scripts/b", b"clean\n", "jdoe")):
                    info = tarfile.TarInfo(name)
                    info.size, info.uname, info.uid = len(text), uname, 0 if uname == "root" else 1000
                    tar.addfile(info, io.BytesIO(text))
            found = check_public.audit(check_public.files_of(path), [])
            got = sorted((f.rule, f.where) for f in found)
            self.assertEqual(got, [("lan-address", "novaos-x86_64.tar.gz!scripts/a"), ("tar-owner", "novaos-x86_64.tar.gz!scripts/b")])
            allow = [("lan-address", "scripts/a", __import__("re").compile(r"10\.77\."))]
            self.assertEqual([f.rule for f in check_public.audit(check_public.files_of(path), allow)], ["tar-owner"])

    def test_a_missing_file_is_not_clean(self):
        with self.assertRaises(check_public.Unreadable):
            list(check_public.files_of("/nonexistent/novaos.tar.gz"))


class Tree(unittest.TestCase):
    def test_rust_tests_and_comments_ship_in_no_program(self):
        code = b'//! by jdoe@gmail.com\nconst A: &str = "10.0.0.5";\n#[cfg(test)]\nmod tests { const B: &str = "10.0.0.6"; }\n'
        kept = check_public.rust_code(code)
        self.assertIn("10.0.0.5", kept)
        self.assertNotIn("10.0.0.6", kept)
        self.assertNotIn("gmail", kept)

    def test_a_test_module_in_a_file_of_its_own(self):
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, "crates/x/src/view"))
            for path, text in (("crates/x/src/lib.rs", "pub mod view;\n#[cfg(test)]\nmod prints;\n"),
                               ("crates/x/src/view.rs", "#[cfg(test)]\npub(crate) mod golden;\n")):
                with open(os.path.join(d, path), "w") as f:
                    f.write(text)
            got = check_public.test_modules(d, ["crates/x/src/lib.rs", "crates/x/src/view.rs"])
            self.assertIn("crates/x/src/prints.rs", got)
            self.assertIn("crates/x/src/view/golden.rs", got)
            self.assertNotIn("crates/x/src/view.rs", got)

    def test_this_checkout_is_clean(self):
        self.assertEqual([str(f) for f in check_public.tree_findings()], [])


if __name__ == "__main__":
    unittest.main()
