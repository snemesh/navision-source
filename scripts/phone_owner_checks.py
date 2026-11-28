# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Actual isolated agentd control/Watch test. No production authentication claim."""
import json
import socket


def check(Link, registry, phone_socket, record, project, session, step):
    victim = "synthetic-atomic-victim"
    record.append(dict(device_id=victim, capability="public-fixture", projects=[project], allow_say=False))
    registry.write_text(json.dumps(record))

    def connect():
        link = Link(path=phone_socket)
        assert link.ask(dict(request_id="h", op="hello", protocol=1))["kind"] == "welcome"
        answer = link.ask(dict(request_id="a", op="auth", device_id=victim, capability="public-fixture"))
        return link, answer

    reader, answer = connect()
    assert answer["kind"] == "authenticated"
    answer = reader.ask(dict(request_id="s", op="say", project=project, session=session,
                             text="must not run: read grant", client_msg_id="denied-operation"))
    assert answer["code"] == "forbidden", answer
    entries = reader.ask(dict(request_id="e", op="entries", project=project, session=session, after=0))
    watch, answer = connect()
    assert answer["kind"] == "authenticated"
    ack = watch.ask(dict(request_id="w", op="watch", project=project, session=session, after=entries["last_seq"]))
    assert ack["kind"] == "watching"
    # No new journal events are generated. Revoke itself must wake the idle reader/writer paths.
    control = socket.socket(socket.AF_UNIX)
    control.settimeout(step)
    control.connect(str(phone_socket.with_suffix(".control")))
    control.sendall((victim + "\n").encode())
    assert control.recv(64) == b"cutoff\n"
    control.close()
    watch.socket.settimeout(step)
    # Already released data is allowed, so drain to EOF, never interpret its arrival as post-ACK release.
    tail = watch.file.read()
    assert not tail or all(json.loads(line)["kind"] == "entry" for line in tail.splitlines())
    reader.socket.settimeout(step)
    assert reader.file.read() == ""
    watch.file.close(); watch.socket.close()
    reader.file.close(); reader.socket.close()
    denied, answer = connect()
    assert answer["kind"] == "error" and answer["code"] == "unauthorized"
    denied.close()
    print("PASS: actual owner ACK closes idle Watch and ordinary socket; revoked synthetic identity cannot reconnect", flush=True)


def scope_and_reduction(Link, registry, phone_socket, record, project, second, original_session, local, cwd, step):
    victim = "synthetic-scope-and-reduction"
    record.append(dict(device_id=victim, capability="public-fixture", projects=[project, second], allow_say=True))
    registry.write_text(json.dumps(record))

    def connect():
        link = Link(path=phone_socket)
        assert link.ask(dict(request_id="h", op="hello", protocol=1))["kind"] == "welcome"
        assert link.ask(dict(request_id="a", op="auth", device_id=victim, capability="public-fixture"))["kind"] == "authenticated"
        return link

    session = local.ask(dict(op="create", provider="fake-acp", cwd=cwd, autonomy="ask", role="chat"))["id"]
    assert local.ask(dict(op="join_project", id=session, project=project))["kind"] == "ok"
    watch = connect()
    assert watch.ask(dict(request_id="w", op="watch", project=project, session=session, after=0))["kind"] == "watching"
    assert local.ask(dict(op="join_project", id=session, project=second))["kind"] == "ok"
    watch.socket.settimeout(step)
    assert watch.file.read() == "", "real idle Watch closes at actual Hub JoinProject"
    watch.file.close(); watch.socket.close()
    reader = connect()
    assert reader.ask(dict(request_id="old", op="entries", project=project, session=session, after=0))["code"] == "forbidden"
    assert reader.ask(dict(request_id="new", op="entries", project=second, session=session, after=0))["kind"] == "entries"
    watch = connect()
    assert watch.ask(dict(request_id="w2", op="watch", project=second, session=session, after=0))["kind"] == "watching"
    control = socket.socket(socket.AF_UNIX); control.settimeout(step)
    control.connect(str(phone_socket.with_suffix(".control")))
    control.sendall((json.dumps(dict(device=victim, projects=[project], allow_say=False)) + "\n").encode())
    assert control.recv(64) == b"cutoff\n"; control.close()
    assert watch.file.read() == ""; assert reader.file.read() == ""
    for link in [watch, reader]:
        link.file.close(); link.socket.close()
    reader = connect()  # Legacy registry still has BROAD grants; durable owner record must win.
    assert reader.ask(dict(request_id="denied", op="tasks", project=second))["code"] == "forbidden"
    assert reader.ask(dict(request_id="say", op="say", project=project, session=original_session,
                           text="must not run: reduced permission", client_msg_id="reduction-denied"))["code"] == "forbidden"
    assert reader.ask(dict(request_id="allowed", op="tasks", project=project))["kind"] == "tasks"
    reader.close()
    print("PASS: actual JoinProject cuts idle Watch; old scope denied; durable reduction wins over broad importer", flush=True)
