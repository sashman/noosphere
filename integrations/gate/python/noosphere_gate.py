"""Asks the Noosphere gate before an agent acts. Standard library only.

The gate answers from the mesh's side: whether findings from other
factories that change plans are still unanswered (docs/guides/connect/gate.md). This module
only carries the question and the answer; the framework shims beside it turn
the answer into the framework's own allow, refusal, question or pause.

Where the gate is:
- NOOSPHERE_GATE_URL (with NOOSPHERE_GATE_TOKEN off loopback): the `/gate`
  route of `noosphere-mcp --listen`, for a factory on another machine.
- Otherwise the `noosphere gate` command (NOOSPHERE_BIN, default
  `noosphere`), for the project in NOOSPHERE_PROJECT or the current folder.

If the gate cannot be asked, the answer is NOOSPHERE_GATE_ON_ERROR:
`allow` (the default: the mesh is advisory) or `deny` (fail closed).
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import urllib.request
from typing import Any

__all__ = ["decide", "answer", "ask_gate"]


def ask_gate(request: dict[str, Any], timeout: float = 10.0) -> dict[str, Any]:
    """Sends one request to the gate and returns its JSON answer."""
    url = os.environ.get("NOOSPHERE_GATE_URL")
    try:
        if url:
            headers = {"Content-Type": "application/json"}
            token = os.environ.get("NOOSPHERE_GATE_TOKEN")
            if token:
                headers["Authorization"] = f"Bearer {token}"
            req = urllib.request.Request(
                url, data=json.dumps(request).encode(), headers=headers, method="POST"
            )
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                return json.loads(resp.read())
        cmd = [os.environ.get("NOOSPHERE_BIN", "noosphere")]
        if os.environ.get("NOOSPHERE_PROJECT"):
            cmd += ["--project", os.environ["NOOSPHERE_PROJECT"]]
        out = subprocess.run(
            cmd + ["gate"],
            input=json.dumps(request),
            capture_output=True,
            text=True,
            timeout=timeout,
            check=True,
        )
        return json.loads(out.stdout)
    except Exception as e:  # noqa: BLE001 - any failure falls back to the owner's choice
        verdict = os.environ.get("NOOSPHERE_GATE_ON_ERROR", "allow")
        reason = f"Noosphere: the gate could not be asked ({e})."
        print(f"{reason} Answering {verdict!r} (NOOSPHERE_GATE_ON_ERROR).", file=sys.stderr)
        return {"verdict": verdict, "reason": reason, "error": str(e)}


def decide(tool: str, args: Any = None, **meta: Any) -> dict[str, Any]:
    """Asks about one tool call. Returns `{"verdict": "allow" | "ask" |
    "deny" | "defer", "reason"?, "token"?, "findings"?}`. `meta` may carry
    `call`, `session` and `token` (from an earlier defer)."""
    return ask_gate({"tool": tool, "args": args if args is not None else {}, **meta})


def answer(decision: dict[str, Any], tool: str, approved: bool, note: str | None = None) -> int:
    """Tells the mesh what a person decided about the findings behind an
    `ask` or `defer`: letting the call go ahead declines them, stopping it
    takes them up. Returns how many senders were told."""
    ids = [f["id"] for f in decision.get("findings", [])]
    if not ids:
        return 0
    req: dict[str, Any] = {"op": "answer", "tool": tool, "findings": ids, "approved": approved}
    if note:
        req["note"] = note
    return int(ask_gate(req).get("answered", 0))
