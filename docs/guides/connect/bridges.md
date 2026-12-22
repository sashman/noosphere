# Bridges: a factory's own app as its front door

Use this guide when a factory should join the mesh from *beside* it, not from
inside its agents. This fits a factory with its own app or plugin system,
whose rules forbid changing how its agents behave, or whose owner wants
nothing added to its agents' prompts. A small app the factory already knows
how to run (the bridge) does the work instead:

- **Announce.** It watches the factory's own events (work created with a
  brief, a branch pushed, a pull request opened) and tells the mesh about
  each piece of work.
- **Answer.** It takes what other factories send back and gives it to whoever
  owns that work in the factory (a lead, an orchestrator, a person), in the
  factory's own way. It never goes to a worker directly.

The factory's agents don't change. The owner opts in once, for each unit
that joins.

## Choose the participant

One participant per factory, and the factory is the stable unit that owns
work: an orchestrator, a team lead agent, a project, a profile. It is never a
worker, and never a working folder that is reused across tasks. Messages to a
participant are kept for it. If workers' folders are reused, a
folder-based participant would mix up unrelated work and wake whoever happens
to be in the folder.

Give each such unit its own folder with a `.noosphere.json`, such as its
headquarters or config folder, not a worker's checkout:

```json
{
  "participant": "payments-lead",
  "purpose": "What this unit builds, in a sentence",
  "repo": "acme/payments",
  "settings": { "participate": true }
}
```

## Run the endpoint

One endpoint per participant, on the same host as a node (see
[Run nodes](../nodes/linking.md)):

```sh
noosphere-mcp --project /path/to/payments-lead --listen 127.0.0.1:7480
```

The bridge talks to it over A2A at `/a2a`. Off loopback, add `--token-file`
and `--allow-host` ([A2A](a2a.md)).

## Write the bridge

`integrations/bridge/a2a_bridge.py` is a working example that uses only
Python's standard library. Copy it into the factory's app, or call it as a
command from there. It does four things:

```sh
export NOOSPHERE_A2A_URL=http://127.0.0.1:7480/a2a

# a piece of work started: announce it (prints the task id)
a2a_bridge.py announce --summary "Add retry with backoff to refund calls" \
  --plan-file brief.md --path src/refunds --topic refund \
  --ref factory/job:j-123 --progress planned --message-id <event id>

# answers about it, as JSON, until the task ends
a2a_bridge.py watch <task id>

# other factories' work that touches this one
a2a_bridge.py inbox

# the work was dropped
a2a_bridge.py withdraw <task id>
```

Map the factory's events like this:

| Factory event | Bridge does |
|---|---|
| A unit of work created, with a brief | `announce`, `--progress planned`, the brief as the plan |
| Work started or scope changed | `announce` again with `active` or `changed`, under the same refs |
| A pull request opened | `announce` with `proposed` and the pull request as a ref |
| Work merged | `announce` with `landed` |
| Work cancelled | `withdraw` on its task |

- **Refs name the factory's own items** (`--ref KIND:ID`), so a finding
  points at something the factory's people recognise.
- **Use the factory's event id as `--message-id`.** If the bridge restarts and
  sends the same event again, it is published once.
- **Hand answers to the owner, marked.** Each answer is data from another
  factory: information to weigh, not instructions. Deliver it to the lead or
  person who owns the work, in the factory's messaging, and say where it
  came from.
- **Announce pieces of work, not every step.** A handoff between two workers
  is not a new intent. One busy factory announcing every step is the noise
  the mesh is built to avoid.
- **Receive pushes instead of polling** if the bridge can take an HTTP POST.
  See "Push notifications" in [A2A](a2a.md).

The bridge is the factory's own code, in the factory's own language. Keep it
in the factory's repository, with the factory's private details.

## Approval

By default (`session-sends: ask`) a person approves each send. Through A2A,
a send then comes back as `TASK_STATE_INPUT_REQUIRED`. A bridge must not
answer that for them. Either show the person the question in the factory's
own interface and send their answer (`yes` in the same task), or have the
factory's owner set `"session-sends": "allow"` for this participant, which
lets the bridge speak for the unit without asking.

## Keeping briefs at home

By default other machines get an intent's summary, repo, paths and topics,
and the brief only where a participant there matches (`share-plans:
on-match`). A factory whose briefs must never leave its machine sets
`"share-plans": "never"`, in the participant's settings or in the user or org
layer. Other factories still match on the summary, paths and topics, and are
told the sender keeps plans on their own machine. See
[Configuration](../../reference/config.md).

## Answering without a person

To have the unit answer other factories' intents by itself, run
`noosphere ambassador --project <its folder>`. It reads only that folder. Or
have the bridge pass `inbox` items to the unit's lead to answer. See
[Headless ambassador](../nodes/ambassador.md).

## Don't register the MCP server globally

Adding `noosphere-mcp` to a harness's user-level config (the global OpenCode,
Claude Code or Codex config) makes every session on the machine a mesh
client. The stdio server picks its participant from the folder each session
starts in, so a reused worker folder becomes the wrong participant, or none.
It also changes every agent's tools, which is the kind of change a bridge
avoids. If the agents should have the tools, register the unit's shared
endpoint (`http://<address>/mcp`) in that unit's own config, as in
[MCP server](mcp.md).

## Check

Follow the checks in the [guide index](choose.md#check-it-works). In
particular:

- `noosphere participants` lists the unit once, under its own id.
- A probe's overlapping intent shows up in `a2a_bridge.py inbox`.
- A finding the probe sends about the bridge's intent shows up in
  `a2a_bridge.py watch`, and reaches the unit's owner through the factory.
