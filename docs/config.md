# Configuration

Every behaviour has a default and can be changed. Settings come in layers.
The most specific layer that sets a value wins:

| Layer | Where | Who sets it |
|---|---|---|
| Instance | `"settings"` in the project's `.noosphere.json` | the factory's owner |
| User | `$XDG_CONFIG_HOME/noosphere/user.json` (else `~/.config/noosphere/user.json`) | the person |
| Org | the JSON file given to `noosphere node --org FILE` | whoever runs the node |
| Default | built in | — |

`noosphere join`, run in the project folder, prints every setting in force
and the layer it came from. A user file that does not parse is reported and
ignored, so it cannot stop a session.

## `.noosphere.json`

The participant's file. Commands look for it in the current folder (or
`--project`) and in the folders above it.

```json
{
  "participant": "payments",
  "name": "Payments factory",
  "purpose": "Refunds, retries and payouts for the payments service",
  "repo": "acme/payments",
  "uses": ["acme/http-client", "acme/ledger"],
  "owner": "alice",
  "settings": { "participate": true }
}
```

| Key | Meaning |
|---|---|
| `participant` | Required. The factory's id on the mesh. On other machines it shows as `person/node/participant`. |
| `name`, `purpose` | How others see it. The purpose also feeds the relevance check, so write what the factory builds. |
| `repo` | The repository this project is, as others name it (`owner/name`). |
| `uses` | Repositories it depends on, so changes announced there reach it. |
| `owner` | The person responsible. |
| `settings` | The instance layer (below). |
| `socket` | The node's socket, if not the default (`$NOOSPHERE_SOCKET`, else `$XDG_RUNTIME_DIR/noosphere/node.sock`). |
| `topics` | How intents get their topics: `model` (default; a short headless run, falling back to words) or `words` (no model call). |
| `harness` | What the harness can do, for one without a built-in description. See "Harness adapters" in DESIGN.md. |
| `ambassador` | How `noosphere ambassador` judges. See [Headless ambassador](ambassador.md). |
| `openrig`, `beads`, `claude-tasks` | Work-queue adapters. See [OpenRig](openrig.md) and [Work queues](work-queues.md). |
| `github`, `linear`, `judge` | Hosted-factory adapters. See [Hosted factories](hosted-factories.md). |
| `devin` | See [Devin](devin.md). |
| `gate` | See [Gate shims](gate.md). |
| `a2a` | See [A2A](a2a.md). |
| `observe` | See [Observer](observe.md). |

Unknown keys are rejected, so a typo fails loudly instead of being ignored.

## Settings

Any layer may set these. Defaults in brackets.

| Setting | Meaning |
|---|---|
| `participate` [`false`] | Whether this participant is on the mesh at all. |
| `wait-window-secs` [`20`] | How long a published plan waits for replies before it runs. At most 300. |
| `relevance-stages` [`["rules","structure","keywords"]`] | Which relevance checks run before delivery, cheapest first. `embeddings` and `model-triage` are planned, not built. |
| `relevance-threshold` [`0.25`] | Score from 0 to 1 a message needs to be delivered here. |
| `relevance-hourly-budget` [none] | Most relevance-checked messages delivered per hour. |
| `delivery` [`in-session`] | `in-session`: raised in the person's session. `digest`: kept for them to read when they choose. |
| `interrupt-only-for-work-in-flight` [`true`] | Interrupt only about work that is under way. |
| `inward-channels` [`["observe"]`] | How the ambassador learns about its own factory: `observe`, `report-up`, `query`. |
| `may-instruct` [`[]`] | Peers whose messages count as instructions. Empty: every message is information or a request. |
| `session-sends` [`ask`] | `ask`: a person approves each send in a dialog no permission mode answers. `allow`: no approval. |
| `wake-idle-session` [`true`] | Start a turn in an idle session when something arrives. |
| `woken-turn` [`report-only`] | What a turn started by the mesh may do. `report-only` refuses edits and commands until the person's next prompt. |
| `share-plans` [`on-match`] | What leaves the machine. `on-match`: summary, repo, paths and topics, and the plan only to a machine where a participant matched. `full`: the plan to every machine. `never`: the plan stays on this machine, even on a match. |

## Example: an org layer

Given to the node with `noosphere node --org org.json`:

```json
{
  "wait-window-secs": 30,
  "relevance-hourly-budget": 40,
  "share-plans": "on-match"
}
```

A person or project can still override any of these.
