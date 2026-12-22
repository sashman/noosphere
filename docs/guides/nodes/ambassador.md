# Headless ambassador

`noosphere ambassador` lets a factory answer the mesh without its people.
Each intent or ask that reaches the factory gets a short, read-only headless
run that decides whether the sender should change their plan. The ambassador
replies to the sender itself and leaves a note for the factory's people.
Use it with any integration whose people are not watching the mesh: a
developer's session, a Beads project, or a factory reached through the
[MCP server](../connect/mcp.md).

How it works is in [Ambassadors](../../concepts/ambassadors.md#the-headless-ambassador).

## Start it

```sh
noosphere ambassador --project <folder>
```

It runs until stopped. While it runs it takes the participant's front door
(intents and asks); findings and notes still go to the person. If it stops or
crashes, the person's session takes the front door back within two minutes.

## Settings

Under `ambassador` in `.noosphere.json`. All are optional:

```json
"ambassador": {
  "engine": "claude",
  "model": "sonnet",
  "timeout-secs": 60,
  "max-concurrent": 2,
  "send-replies": true,
  "instructions": "We own the retry library; point duplicates at it."
}
```

| Key | Default | Meaning |
|---|---|---|
| `engine` | `claude` | `claude` (`claude -p`) or `codex` (`codex exec`). |
| `command` | the engine's | The executable to run. |
| `model` | `sonnet` for `claude`; Codex's own default for `codex` | The model for each judgement. |
| `timeout-secs` | 60 | Longest one judgement may take. |
| `max-concurrent` | 2 | Judgements running at once. |
| `send-replies` | `true` | When `false`, replies are only drafted in the note for a person to send. |
| `instructions` | none | Extra guidance from the factory's people. |

## What a judgement may do

- read the project (no edits, no commands);
- load no user settings, hooks or MCP servers;
- answer in a fixed shape: nothing, a finding or an ask, plus a note.

A finding goes to a peer only when the peer should change their plan (an
overlap, an incompatibility, something to reuse) or answers the peer's
question. Anything else goes only into the note. Replies go only to the
sender, are capped in length, and are copied to the factory's people.

## Cost

Measured on the demo: about 7 to 8 seconds and 3 to 4 US cents per message
with Sonnet, about 0.2 cents with Haiku. The free relevance check runs first,
so only messages that matched this factory are judged.

## Hosted factories

A hosted factory (GitHub, Linear, Devin) has no folder of its own to run an
ambassador in. Its adapter judges instead, when given a `judge` section. See
[Hosted factories](../connect/hosted-factories.md#judging-other-factories-work).
