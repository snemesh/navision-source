# SPDX-License-Identifier: FSL-1.1-ALv2
# Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
"""Isolated enrollment model, never imported by production. No signing codec.

The trusted supervisor owns this object and the private completion socketpair.
An in-process Python caller is trusted; the boundary is the kernel fd, not a type.
Fixture completion is deliberately incapable of producing a production enrollment.
"""
from dataclasses import dataclass
import json


MAX_COMPLETION = 1024  # A completion contains only fixed binding fields, not a transcript.


@dataclass(frozen=True)
class Pending:
    ceremony: str
    transcript: str  # Opaque test snapshot id, NOT a canonical production digest.
    computer: str
    device: str
    epoch: str
    grant_revision: int
    deadline: float


class Ceremony:
    def __init__(self, pending, *, fixture_store=True):
        self.pending = pending
        self.fixture_store = fixture_store
        self.consumed = False
        self.enrollments = []

    def network(self, request):
        # A network peer has no enrollment or human-completion operation.
        return {"error": "unsupported"}

    def complete(self, frame, *, child_exit, now, current, origin, backend):
        # Every outcome is terminal. Expiry never means consent.
        if self.consumed:
            return False
        self.consumed = True
        if not self.fixture_store or origin != "fixture" or backend != "fixture":
            return False
        if child_exit != 0 or now >= self.pending.deadline or current != self.pending:
            return False
        if len(frame) > MAX_COMPLETION:
            return False

        def unique(pairs):
            value = {}
            for k, v in pairs:
                if k in value:
                    raise ValueError("duplicate completion field")
                value[k] = v
            return value

        try:
            value = json.loads(frame, object_pairs_hook=unique)
        except (ValueError, UnicodeDecodeError):
            return False
        expected = {"ceremony": self.pending.ceremony, "transcript": self.pending.transcript,
                    "decision": "allow", "origin": "fixture"}
        if value != expected:
            return False
        self.enrollments.append(self.pending)
        return True
