"""The Noosphere gate for the OpenAI Agents SDK.

Two pieces, because the SDK splits the check in two:

- `needs_approval_for(name)`: give it to a tool's `needs_approval`. When the
  gate says `ask` or `defer`, the run stops with the call in
  `result.interruptions`; a person approves or rejects it through the run
  state, which can be saved and resumed later. Call `record(...)` with their
  answer so the finding's sender hears it.
- `noosphere_guardrail`: a tool input guardrail. When the gate says `deny`,
  the call is replaced by the reason, which goes back to the model.

    from agents import function_tool
    from noosphere_openai_agents import needs_approval_for, noosphere_guardrail

    @function_tool(needs_approval=needs_approval_for("write_file"),
                   tool_input_guardrails=[noosphere_guardrail])
    def write_file(path: str, text: str) -> str: ...
"""

from __future__ import annotations

import asyncio
import json
from typing import Any

from agents import ToolGuardrailFunctionOutput
from agents.decorators import tool_input_guardrail

from noosphere_gate import answer, decide

#: The last gate answer that asked for approval, by tool call id, so the
#: person's answer can be recorded against its findings.
pending: dict[str, dict[str, Any]] = {}


def needs_approval_for(name: str):
    async def needs_approval(ctx: Any, params: dict[str, Any], call_id: str) -> bool:
        decision = await asyncio.to_thread(decide, name, params, call=call_id)
        if decision.get("verdict") in ("ask", "defer"):
            pending[call_id] = {**decision, "tool": name}
            return True
        return False

    return needs_approval


def record(call_id: str, approved: bool, note: str | None = None) -> int:
    """Tells the mesh what the person decided about an approval the gate
    asked for. Returns how many finding senders were told."""
    decision = pending.pop(call_id, None)
    if not decision:
        return 0
    return answer(decision, decision["tool"], approved, note)


@tool_input_guardrail
def noosphere_guardrail(data: Any) -> ToolGuardrailFunctionOutput:
    ctx = data.context
    try:
        args = json.loads(ctx.tool_arguments or "{}")
    except (TypeError, ValueError):
        args = {"raw": ctx.tool_arguments}
    decision = decide(ctx.tool_name, args, call=getattr(ctx, "tool_call_id", None))
    if decision.get("verdict") == "deny":
        return ToolGuardrailFunctionOutput.reject_content(decision.get("reason") or "Noosphere: denied.")
    return ToolGuardrailFunctionOutput.allow()
