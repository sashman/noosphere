"""The Noosphere gate as LangChain agent middleware (LangGraph underneath).

    from langchain.agents import create_agent
    from langgraph.checkpoint.memory import InMemorySaver
    from noosphere_langgraph import NoosphereGate

    agent = create_agent(model, tools, middleware=[NoosphereGate()],
                         checkpointer=InMemorySaver())

`deny` answers the call with the reason instead of running it. `ask` and
`defer` pause the run with `interrupt`, which needs a checkpointer and a
thread id; resume it with `Command(resume={"approved": True | False})`.
The person's answer is passed back to the mesh. On resume LangGraph runs the
node again, so the gate is asked again and the same question is answered by
the resume value.
"""

from __future__ import annotations

from typing import Any, Callable

from langchain.agents.middleware import AgentMiddleware
from langchain_core.messages import ToolMessage
from langgraph.types import interrupt

from noosphere_gate import answer, decide


class NoosphereGate(AgentMiddleware):
    def _check(self, request: Any) -> tuple[dict[str, Any], ToolMessage | None]:
        call = request.tool_call
        name, call_id = call["name"], call.get("id")
        decision = decide(name, call.get("args", {}), call=call_id)
        verdict = decision.get("verdict", "allow")
        if verdict == "allow":
            return decision, None
        if verdict == "deny":
            return decision, ToolMessage(content=decision.get("reason") or "Noosphere: denied.", tool_call_id=call_id, name=name)
        # ask or defer: a person decides. Not inside try/except: interrupt
        # works by raising.
        reply = interrupt({"noosphere": decision, "tool": name, "args": call.get("args", {})})
        approved = bool(reply.get("approved")) if isinstance(reply, dict) else bool(reply)
        answer(decision, name, approved, reply.get("note") if isinstance(reply, dict) else None)
        if approved:
            return decision, None
        return decision, ToolMessage(content="A person stopped this call after reading the mesh's findings.", tool_call_id=call_id, name=name)

    def wrap_tool_call(self, request: Any, handler: Callable[[Any], Any]) -> Any:
        _, stop = self._check(request)
        return stop if stop is not None else handler(request)

    async def awrap_tool_call(self, request: Any, handler: Callable[[Any], Any]) -> Any:
        _, stop = self._check(request)
        return stop if stop is not None else await handler(request)
