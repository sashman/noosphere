"""The Noosphere gate as a Claude Agent SDK PreToolUse hook.

    from claude_agent_sdk import ClaudeAgentOptions, HookMatcher
    from noosphere_claude_agent_sdk import noosphere_pre_tool_use

    options = ClaudeAgentOptions(hooks={
        "PreToolUse": [HookMatcher(hooks=[noosphere_pre_tool_use])],
    })

The gate's `allow` adds nothing: the call goes on to the SDK's own
permission checks, so the mesh never grants a permission. `ask` and `deny`
become the hook's own decisions, with the findings as the reason. `defer`
ends the turn (`stop_reason` "tool_deferred"), which the SDK supports in
non-interactive runs; resume the session once a person has answered.

A hook that raises lets the call through by default. To fail closed, set
NOOSPHERE_GATE_ON_ERROR=deny, or register the matcher with
`on_failure="block"`.
"""

from __future__ import annotations

import asyncio
from typing import Any

from noosphere_gate import decide


def to_hook_output(decision: dict[str, Any]) -> dict[str, Any]:
    """The hook's return value for a gate answer."""
    verdict = decision.get("verdict", "allow")
    if verdict == "allow":
        return {}
    out: dict[str, Any] = {"hookEventName": "PreToolUse", "permissionDecision": verdict}
    reason = decision.get("reason") or (
        f"Noosphere: held until a person answers (token {decision.get('token')})."
        if verdict == "defer"
        else None
    )
    if reason:
        out["permissionDecisionReason"] = reason
    return {"hookSpecificOutput": out}


async def noosphere_pre_tool_use(input_data: dict[str, Any], tool_use_id: str | None, context: Any) -> dict[str, Any]:
    decision = await asyncio.to_thread(
        decide,
        input_data.get("tool_name", ""),
        input_data.get("tool_input", {}),
        call=tool_use_id,
        session=input_data.get("session_id"),
    )
    return to_hook_output(decision)
