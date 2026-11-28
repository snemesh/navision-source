# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Every source file of ours carries the licence header (scripts/license-headers):
the SPDX line and the copyright line, in the file's own comment syntax. The
licence id and the holder are read from that script, not written here twice."""

import importlib.machinery
import importlib.util
import os

WHAT = "заголовок лицензии"


def _license_headers(root):
    path = os.path.join(root, "scripts", "license-headers")
    loader = importlib.machinery.SourceFileLoader("license_headers", path)
    spec = importlib.util.spec_from_loader("license_headers", loader)
    module = importlib.util.module_from_spec(spec)
    loader.exec_module(module)
    return module


def check(root):
    """A file of ours without the header (or with an old one) is a failure."""
    return _license_headers(root).check_messages(root)
