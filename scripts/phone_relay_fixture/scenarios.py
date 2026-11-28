# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Connection lifecycle of the real relay: each review finding (task 579) as a
negative scenario, observed on the relay's /proc entry (threads, descriptors)
and on the client's socket. Every relay here is our own child, killed by PID.
"""
import os
import queue
import resource
import socket
import threading
import time

from stand import AT_ONCE, STEP, Relay, check, closed, closed_after, read_all

# Relay of the lifecycle scenarios: room for concurrency, a short handshake.
LIFE = 4
LIFE_HANDSHAKE = 2
LIFE_LIMITS = ["--max-connections", str(LIFE), "--max-unauthenticated", str(LIFE), "--handshake-limit-secs", str(LIFE_HANDSHAKE)]
# The stalled-owner relay gives up on its door after this; short for the check.
DOOR_LIMIT = 2


def reverse_descriptor(relay, fixture, clients, ends):
    """The owner attaches descriptors to its records: the relay never installs them."""
    before = relay.fds()
    secret = os.readlink(f"/proc/self/fd/{fixture.secret.fileno()}")
    relay.owner.admit(1, attach=fixture.secret.fileno())
    relay.owner.admit(10**6, attach=fixture.secret.fileno())
    clients[0].sendall(b"after reverse descriptors")
    check("reverse-descriptor-relay-still-carries", ends[0].recv(64) == b"after reverse descriptors")
    after = relay.fds()
    check("reverse-descriptor-not-installed", secret not in after.values() and len(after) == len(before), repr(after))


def owner_close_cuts_silent_client(relay):
    client = relay.client()
    conn_id, end = relay.owner.next()
    relay.owner.admit(conn_id)
    time.sleep(0.3)  # The admission crosses the door first.
    end.close()
    shut, took = closed_after(client)
    check("owner-close-cuts-silent-admitted-client", shut and took < AT_ONCE, f"{shut}, {took:.2f} s")
    check("owner-close-frees-threads-and-fds", relay.settles_at(*relay.baseline), f"{relay.tasks()} tasks, {len(relay.fds())} fds")


def fill_until_blocked(end):
    """Write from the owner until every buffer to a non-reading client is full."""
    end.setblocking(False)
    chunk, total, idle = b"\x05" * 65536, 0, 0
    deadline = time.monotonic() + STEP
    while idle < 10 and time.monotonic() < deadline:
        try:
            total += end.send(chunk)
            idle = 0
        except BlockingIOError:
            idle += 1
            time.sleep(0.02)  # Lets the relay move what it can; test-side pacing.
    end.setblocking(True)
    return total


def owner_close_under_backpressure(binary, fixture):
    """Review 579, round 2: the client does not read, the owner's bytes fill
    every buffer and the relay's write to TCP blocks; then the owner closes.
    The connection must be released anyway — with max-connections 1 the next
    client is carried."""
    relay = Relay(binary, fixture, ["--max-connections", "1", "--max-unauthenticated", "1", "--handshake-limit-secs", "60"])
    try:
        baseline = (relay.tasks(), len(relay.fds()))
        silent = relay.client()
        conn_id, end = relay.owner.next()
        relay.owner.admit(conn_id)
        time.sleep(0.3)  # The admission crosses the door first.
        written = fill_until_blocked(end)
        check("backpressure-buffers-full", written > 1 << 20, f"{written} bytes")
        check("backpressure-relay-blocked-holds-one-permit", relay.tasks() == baseline[0] + 2, f"{relay.tasks()} tasks")
        end.close()
        check("backpressure-owner-close-frees-threads-and-fds", relay.settles_at(*baseline), f"{relay.tasks()} tasks, {len(relay.fds())} fds")
        nxt = relay.client()
        try:
            _, got_end = relay.owner.next(AT_ONCE * 5)
        except queue.Empty:
            check("backpressure-next-client-carried", False, "the only permit is still held")
            return
        nxt.sendall(b"next client")
        check("backpressure-next-client-carried", got_end.recv(64) == b"next client")
        silent.close(); nxt.close(); got_end.close()
        relay.owner_door.shutdown(socket.SHUT_RDWR)
        code, _ = relay.finish()
        check("backpressure-relay-exits-0", code == 0, f"exit {code}")
    finally:
        relay.kill()


def owner_orderly_end_delivers_tail(relay):
    """The owner's shutdown(Write) is an orderly end: a slow client still gets every byte."""
    client = relay.client()
    conn_id, end = relay.owner.next()
    relay.owner.admit(conn_id)
    payload = os.urandom(3 * 1024 * 1024)
    writer = threading.Thread(target=lambda: (end.sendall(payload), end.shutdown(socket.SHUT_WR)))
    writer.start()
    time.sleep(1.0)  # The client starts reading late: buffers are full by now.
    got = read_all(client)
    writer.join(STEP)
    check("orderly-end-tail-delivered-to-slow-client", got == payload, f"{len(got)} of {len(payload)}")
    check("orderly-end-owner-sees-hangup", closed(end, AT_ONCE))
    client.close(); end.close()
    check("orderly-end-frees-everything", relay.settles_at(*relay.baseline))


def late_admission_is_inert(relay):
    client = relay.client()
    conn_id, end = relay.owner.next()
    shut, _ = closed_after(client, LIFE_HANDSHAKE + STEP)
    check("pending-client-cut-at-deadline", shut)
    relay.owner.admit(conn_id)  # After the deadline: refused, nothing revived.
    check("late-admission-revives-nothing", closed(end, AT_ONCE) and relay.settles_at(*relay.baseline))


def concurrent_payloads(relay):
    """Several connections at once, each with its own payload both ways."""
    clients = [relay.client() for _ in range(3)]
    ends = dict(relay.owner.next() for _ in clients)
    ups = [os.urandom(150_000 + 7 * i) for i in range(3)]
    downs = {conn_id: os.urandom(120_000 + 11 * conn_id) for conn_id in ends}
    for conn_id in ends:
        relay.owner.admit(conn_id)
    results, seen = {}, {}

    def owner_side(conn_id, end):
        seen[conn_id] = read_all(end)
        end.sendall(downs[conn_id])
        end.close()

    def client_side(i, sock):
        sock.sendall(ups[i]); sock.shutdown(socket.SHUT_WR)
        results[i] = read_all(sock)
        sock.close()
    workers = [threading.Thread(target=owner_side, args=item) for item in ends.items()]
    workers += [threading.Thread(target=client_side, args=item) for item in enumerate(clients)]
    for w in workers:
        w.start()
    for w in workers:
        w.join(STEP)
    check("concurrent-uploads-each-intact", sorted(seen.values()) == sorted(ups))
    check("concurrent-downloads-each-intact", sorted(results.values()) == sorted(downs.values()))
    by_upload = {seen[conn_id]: downs[conn_id] for conn_id in ends}
    check("concurrent-no-cross-talk", all(results[i] == by_upload[ups[i]] for i in range(3)))
    check("concurrent-frees-everything", relay.settles_at(*relay.baseline))


def churn(relay):
    """Connections opened beyond the limits, cut at deadlines, closed by the
    owner: copy threads never exceed two per total permit; descriptors never
    exceed two per permit, plus owner ends on the relay's side (queued, held by
    the door writer, just made: one count, bounded by the pending limit) and the
    one connection being accepted. A /proc sample every 5 ms, not a proof of the
    peak: the exact peak is counted by the unit tests relay::peak_tests."""
    base_tasks, base_fds = relay.baseline
    peak = [0, 0]
    stop = threading.Event()

    def sample():
        while not stop.is_set():
            try:
                peak[0] = max(peak[0], relay.tasks()); peak[1] = max(peak[1], len(relay.fds()))
            except OSError:
                pass
            time.sleep(0.005)  # Test-side sampling of /proc.
    sampler = threading.Thread(target=sample)
    sampler.start()
    held = []
    try:
        for round_ in range(3):
            for _ in range(LIFE * 2):
                held.append(relay.client())
            if round_ == 1:
                # Admit and then close from the owner: the other way to free.
                while not relay.owner.got.empty():
                    conn_id, end = relay.owner.next()
                    relay.owner.admit(conn_id)
                    end.close()
            time.sleep(LIFE_HANDSHAKE + 0.5)
            held = [c for c in held if not closed(c, 0.01)]
        while not relay.owner.got.empty():
            relay.owner.next()[1].close()
    finally:
        for c in held:
            c.close()
        settled = relay.settles_at(base_tasks, base_fds)
        stop.set(); sampler.join(STEP)
    check("churn-threads-within-total", peak[0] <= base_tasks + 2 * LIFE, f"peak {peak[0]}, base {base_tasks}")
    fd_budget = base_fds + 2 * LIFE + LIFE + 1
    check("churn-fds-within-budget", peak[1] <= fd_budget, f"peak {peak[1]}, budget {fd_budget}")
    check("churn-returns-to-baseline", settled, f"{relay.tasks()} tasks, {len(relay.fds())} fds")


def thread_start_failure(relay):
    """The kernel refuses the relay new threads: the connection is cut, the slot freed."""
    # Only the soft limit: raising a hard limit back would need a capability.
    old = resource.prlimit(relay.pid, resource.RLIMIT_NPROC)
    resource.prlimit(relay.pid, resource.RLIMIT_NPROC, (1, old[1]))
    try:
        shut, took = closed_after(relay.client())
        check("thread-start-failure-cuts-connection", shut and took < AT_ONCE, f"{shut}, {took:.2f} s")
    finally:
        resource.prlimit(relay.pid, resource.RLIMIT_NPROC, old)
    while not relay.owner.got.empty():
        relay.owner.next()[1].close()
    check("thread-start-failure-frees-slot", relay.settles_at(*relay.baseline))
    client = relay.client()
    _, end = relay.owner.next()
    client.sendall(b"threads again")
    check("thread-start-recovers", end.recv(64) == b"threads again")
    client.close(); end.close()
    check("thread-start-recovery-frees", relay.settles_at(*relay.baseline))


def stalled_owner(binary, fixture):
    """The owner stops reading its door: new connections are refused at once
    once the queue is full, and after the door limit the relay leaves, cutting all."""
    limits = ["--max-connections", "16", "--max-unauthenticated", "4", "--handshake-limit-secs", "60",
              "--door-limit-secs", str(DOOR_LIMIT)]
    relay = Relay(binary, fixture, limits, door_sndbuf=1, reads=False)
    try:
        clients, refused_fast = [], 0
        started = time.monotonic()
        while relay.process.poll() is None and time.monotonic() - started < STEP:
            try:
                sock = relay.client()
            except OSError:
                break
            if closed(sock, 0.05):
                refused_fast += 1
            else:
                clients.append(sock)
            time.sleep(0.02)  # Paces the client loop only.
        check("stalled-owner-queue-bounded", refused_fast > 0 and len(clients) <= 16, f"{refused_fast} refused, {len(clients)} held")
        code, err = relay.finish()
        took = time.monotonic() - started
        text = err.decode(errors="replace")
        check("stalled-owner-relay-leaves-with-reason", code == 1 and f"within {DOOR_LIMIT} s" in text, f"exit {code}: {text[:200]}")
        check("stalled-owner-left-within-limit", took < DOOR_LIMIT + 5, f"{took:.1f} s")
        check("stalled-owner-clients-cut", all(closed(c, AT_ONCE) for c in clients))
    finally:
        relay.kill()


def door_half_closed(binary, fixture, how):
    relay = Relay(binary, fixture, LIFE_LIMITS)
    name = {socket.SHUT_WR: "owner-stops-writing", socket.SHUT_RD: "owner-stops-reading"}[how]
    try:
        client = relay.client()
        if how == socket.SHUT_WR:
            conn_id, _end = relay.owner.next()
            relay.owner.admit(conn_id)
            time.sleep(0.3)  # The admission crosses the door before it closes.
            relay.owner_door.shutdown(how)
            check(f"door-{name}-cuts-clients", closed(client, AT_ONCE))
            code, _ = relay.finish()
            check(f"door-{name}-relay-exits-0", code == 0, f"exit {code}")
        else:
            relay.owner_door.shutdown(how)
            try:
                # Racing the relay's exit, this connect may be refused, reset,
                # closed, or (kernel race: completed into the backlog of the
                # listener being torn down) left with no server side at all.
                late = relay.client()
            except (ConnectionResetError, ConnectionRefusedError):
                late = None
            check(f"door-{name}-cuts-the-existing-client", closed(client, AT_ONCE))
            code, err = relay.finish()
            check(f"door-{name}-relay-fails-with-reason", code == 1 and b"owner door:" in err, f"exit {code}: {err[:200]!r}")
            # Whatever the late connect saw, the relay is gone and carries nothing.
            check(f"door-{name}-late-client-not-carried", relay.owner.got.empty() and relay.process.poll() is not None)
            if late is not None:
                late.close()
    finally:
        relay.kill()


def run_all(binary, fixture):
    relay = Relay(binary, fixture, LIFE_LIMITS)
    try:
        check("lifecycle-relay-started", relay.pid is not None and all(relay.probe["checks"].values()))
        relay.baseline = (relay.tasks(), len(relay.fds()))
        owner_close_cuts_silent_client(relay)
        owner_orderly_end_delivers_tail(relay)
        late_admission_is_inert(relay)
        concurrent_payloads(relay)
        churn(relay)
        thread_start_failure(relay)
        relay.owner_door.shutdown(socket.SHUT_RDWR)
        code, _ = relay.finish()
        check("lifecycle-relay-exits-0", code == 0, f"exit {code}")
        check("lifecycle-door-records-well-formed", not relay.owner.errors, repr(relay.owner.errors))
    finally:
        relay.kill()
    owner_close_under_backpressure(binary, fixture)
    stalled_owner(binary, fixture)
    door_half_closed(binary, fixture, socket.SHUT_WR)
    door_half_closed(binary, fixture, socket.SHUT_RD)
