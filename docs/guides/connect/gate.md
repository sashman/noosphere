# The gate: a framework's check before an agent acts

A factory built on an agent framework can have Noosphere checked before each
consequential tool call ([Pattern 5](../../concepts/factories.md#the-patterns)). It is the one place a
finding can stop work without a person stepping in first, and only because
the factory's owner installed the check and chose its answers. Findings
themselves still only advise.

## What the gate answers

The gate looks only at the mesh's side: findings sent to this participant
that change plans (an overlap, an incompatibility, something to reuse), sent
as urgent, in the last day, and not yet answered here. While one is open, a
consequential tool call gets the owner's chosen answer, `ask` by default:
the framework asks a person, showing the findings. Everything else is
allowed, and so is every call that is not consequential (reading, searching).

When the person answers, the shim passes it back (`answer`). Letting the
call go ahead declines the findings, and stopping it takes them up. Each
sender gets a receipt saying which, and the gate stops asking about them.

| Answer | Meaning | Shim |
|---|---|---|
| `allow` | go ahead | adds nothing: the framework's own permissions still apply |
| `ask` | a person decides, with the findings as the reason | the framework's question or approval |
| `deny` | do not go ahead; the reason goes back to the agent | the framework's refusal |
| `defer` | pause; ask again later with the token | the framework's pause and resume |

## Settings

A `gate` section in `.noosphere.json`, all optional:

```json
{
  "gate": {
    "tools": ["Write", "Edit", "Bash", "*write*", "*commit*", "*push*"],
    "on-finding": "ask",
    "unannounced": "allow",
    "announced-hours": 24,
    "on-unreachable": "allow",
    "all-findings": false,
    "finding-hours": 24
  }
}
```

- `tools`: the calls the gate has an opinion on, as names with `*`, matched
  regardless of case. The default covers Claude's file and shell tools,
  `apply_patch`, and names with shell, write, edit, commit, push,
  pull_request, merge, deploy or delete in them.
- `on-finding`: the answer while a finding is open.
- `unannounced`: the answer when this participant has published no intent
  in `announced-hours`. `ask` makes agents announce before they act.
- `on-unreachable`: the answer when the node cannot be reached. `allow`
  keeps the mesh advisory; `deny` fails closed.
- `all-findings`: count findings sent as digest too, not only urgent ones.

## Where it runs

- `noosphere gate --project <folder>` reads one request on stdin and prints
  the answer, for a factory on the same machine as its node.
- `POST /gate` on `noosphere-mcp --project <folder> --listen <address>`,
  beside `/mcp` and behind the same bearer token, for a factory elsewhere
  (a container, a cluster).

The request is `{"tool", "args", "call"?, "session"?, "token"?}`; to record a
person's answer, `{"op": "answer", "tool", "findings": [ids], "approved"}`.

## Shims

In `integrations/gate/`, each a few dozen lines in the framework's own
language. Noosphere itself stays in Rust; a framework's check can only be
written in that framework's language. The Python shims share
`noosphere_gate.py`, which needs only the standard library. Each finds the
gate through `NOOSPHERE_GATE_URL` (and `NOOSPHERE_GATE_TOKEN`), or else runs
`noosphere gate` (`NOOSPHERE_BIN`, `NOOSPHERE_PROJECT`). If the gate cannot
be asked, it answers `NOOSPHERE_GATE_ON_ERROR` (`allow` by default) and says
so on stderr.

**Claude Agent SDK** (`noosphere_claude_agent_sdk.py`, and
`typescript/noosphere-gate.mjs`): a `PreToolUse` hook.

```python
options = ClaudeAgentOptions(hooks={"PreToolUse": [HookMatcher(hooks=[noosphere_pre_tool_use])]})
```

`ask`, `deny` and `defer` become the hook's `permissionDecision`. `defer`
ends the turn with `stop_reason` "tool_deferred", in non-interactive runs;
resume the session after the person answers. A hook that raises lets the
call through unless the matcher has `on_failure="block"`. The SDK gives the
hook no way to see the person's answer to an `ask`, so this shim does not
send receipts; the session can, with `noosphere_acknowledge`.

**OpenAI Agents SDK** (`noosphere_openai_agents.py`): two pieces, as the SDK
splits its check. `needs_approval_for("write_file")` goes in a tool's
`needs_approval`: on `ask` or `defer` the run stops with the call in
`result.interruptions`, and its state can be saved and resumed later. Call
`record(call_id, approved)` with the person's answer. `noosphere_guardrail`
is a tool input guardrail: on `deny` the call is replaced by the reason.

```python
@function_tool(needs_approval=needs_approval_for("write_file"),
               tool_input_guardrails=[noosphere_guardrail])
def write_file(path: str, text: str) -> str: ...
```

**LangGraph** (`noosphere_langgraph.py`): `NoosphereGate()`, agent
middleware for `create_agent`. `deny` answers the call with the reason;
`ask` and `defer` pause with `interrupt`, which needs a checkpointer and a
thread id. Resume with `Command(resume={"approved": True})` (or `False`),
and the answer goes back to the mesh.

## Tested

On 19 December 2026, against a scratch node, with each framework's own run
loop and a scripted model in place of a real one: claude-agent-sdk 0.2.200
(the hook, called as the SDK calls it), openai-agents 0.28.0 (a run paused, its state serialized,
then rejected and resumed; a denial through the guardrail) and langchain
1.7 with langgraph 1.3.5 (paused, then approved and rejected).
