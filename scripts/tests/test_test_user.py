# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Protocol adaptation for the alternate-account test desktop."""
import base64
import json
import os
from pathlib import Path
import pwd
import runpy
import socket
import tempfile
import threading
import unittest

MODULE = runpy.run_path(str(Path(__file__).resolve().parents[1] / "nova-test-user"))


class TestProxy(unittest.TestCase):
    def test_screenshot_is_saved_as_owner_without_giving_target_the_path(self):
        with tempfile.TemporaryDirectory(prefix="test-account-") as folder:
            target = Path(folder, "control")
            listen = socket.socket(socket.AF_UNIX)
            listen.bind(str(target))
            listen.listen()
            received = []
            def backend():
                conn, _ = listen.accept()
                req = json.loads(conn.makefile("rb").readline())
                received.append(req)
                conn.sendall(json.dumps({"kind": "screenshot", "width": 1, "height": 1,
                                         "png": base64.b64encode(b"image").decode()}).encode() + b"\n")
                conn.close()
            server = threading.Thread(target=backend)
            server.start()
            writes = []
            proxy_cls = MODULE["Proxy"]
            original_write = proxy_cls.serve.__globals__["owner_write"]
            proxy_cls.serve.__globals__["owner_write"] = lambda owner, kind, path, data: writes.append((kind, path, data))
            a, b = socket.socketpair()
            proxy = proxy_cls(target, folder, pwd.getpwuid(os.getuid()))
            worker = threading.Thread(target=proxy.serve, args=(b,))
            worker.start()
            try:
                a.sendall(json.dumps({"op": "screenshot", "path": "/private/report/before.png"}).encode() + b"\n")
                reply = json.loads(a.makefile("rb").readline())
                self.assertNotIn("path", received[0])
                self.assertEqual(writes, [("png", "/private/report/before.png", b"image")])
                self.assertEqual(reply["path"], "/private/report/before.png")
            finally:
                a.close()
                server.join(5)
                worker.join(5)
                listen.close()
                proxy_cls.serve.__globals__["owner_write"] = original_write


if __name__ == "__main__":
    unittest.main()
