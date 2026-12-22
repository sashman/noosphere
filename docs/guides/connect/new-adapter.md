# Writing an adapter for a private factory

Use this guide when no existing guide fits the factory: an in-house
orchestrator, a job queue, a chat bot that starts agents, a CI system that
runs them. Try the options in order. Each one costs more to build than the
one before.

## Option 1: no new code

Most private factories can join without new code:

- **Its agents can take an MCP server?** Run one shared
  [MCP server](mcp.md) for the factory (`noosphere-mcp --listen`) and add
  `integrations/mcp/AGENTS.md` to the agents' instructions. The agents
  announce work with `noosphere_publish_intent` and read replies with
  `noosphere_replies` and `noosphere_inbox`.
- **It can run a command?** Wherever the factory starts a piece of work (a
  job runner, a bot handler, a CI step), call the CLI from the same folder as
  its `.noosphere.json`:

  ```sh
  noosphere intent "Add retry with backoff to refund calls" \
    --path src/refunds --topic refund --topic retry --plan-file plan.md
  noosphere inbox --wait 20 --json      # replies, as JSON
  ```

  Pair it with a [headless ambassador](../nodes/ambassador.md) to answer what other
  factories send.
- **It emits OpenTelemetry or CloudEvents?** Point them at the
  [Observer](observe.md), so other factories' intents reach it even though
  it never announces anything.
- **It has its own app or plugin system?** Write a small [bridge](bridges.md)
  there, starting from `integrations/bridge/a2a_bridge.py`.
- **It speaks A2A?** Use the [A2A endpoint](a2a.md).
- **Its agents run on the Claude Agent SDK, OpenAI Agents SDK or LangGraph?**
  Add a [gate shim](gate.md), so a finding can pause a consequential tool call.

## Option 2: a work-queue adapter

When the factory has a queue or tracker that work waits in, an adapter can
see each piece of work before an agent starts it, and hold it with the
factory's own block. Every built-in queue adapter implements one Rust trait,
`noosphere_client::queue::WorkQueue` (`crates/noosphere-client/src/queue.rs`),
and shares one driver (`crates/noosphere-cli/src/factory.rs`). Adapters are
written in Rust. A thin shim in the factory's own language is fine where the
hook can only be written in that language, as the gate shims are.

| Method | Do this in your factory's terms |
|---|---|
| `system()` | A short name that namespaces events and refs: `acme-jobs`. |
| `ready()` | For a polled queue: events since the last call. Leave empty if you have a feed. |
| `handled(event)` | Optional, for a polled queue: the driver dealt with an event from `ready()`. Mark it seen here, not in `ready()`, so an event whose announce failed comes again. |
| `read(event)` | Turn one native event into `Seen::Work(WorkEvent)`, `Seen::Inside` (a step inside known work), `Seen::Released` (someone released a hold), or `Seen::Nothing`. |
| `announce(work, on_new)` | Ask whoever speaks for the factory to tell the mesh. Return a handle; closing it releases held work. |
| `hold(work, handle)` | Park the work with the factory's own block until the handle closes. |
| `annotate(work, note)` | Add a note without changing the work's state. |
| `release(handle, resolution)` | Close the handle. |
| `backstop()` | If your block never expires on its own, how long before the driver releases it. |
| `tell(about, summary, body)` | Hand the factory's front door a message from the mesh, the way the factory hands out work. |
| `collects()` | `true` if the adapter is the only reader of the participant's messages (no ambassador). |

A `WorkEvent` (`crates/noosphere-core/src/work.rs`) carries:

- `key`: what groups events into one piece of work (a ticket, a job, an epic);
- `scope`: summary, repo, paths and topics, which is what the mesh matches on;
- `progress`: optional, any of `planned`, `active`, `changed`, `proposed`,
  `landed`, `withdrawn`, or your own word;
- `native`: the factory's own event name, namespaced (`acme-jobs/job.created`);
- `refs`: the factory's own items, namespaced (`acme-jobs/job` plus id), so a
  finding names something its people recognise;
- `owner`, `source`, `detail`.

Don't encode a workflow. The mesh never looks at steps, and a factory that only
ever says `active`, or nothing, is fully supported.

### Start from the closest existing adapter

| Your factory | Copy |
|---|---|
| Polled queue, CLI or HTTP | Beads: `crates/noosphere-client/src/beads.rs`, `crates/noosphere-cli/src/beads.rs` |
| Event feed (SSE, websocket) | OpenRig: `crates/noosphere-client/src/openrig.rs`, `crates/noosphere-cli/src/rig.rs` |
| Webhooks from a hosted tracker | GitHub or Linear: `crates/noosphere-client/src/github.rs`, `linear.rs`, `crates/noosphere-cli/src/hosted.rs` |
| A vendor session API, no holding | Devin: `crates/noosphere-client/src/devin.rs` |

Then:

1. Add a config section to `ProjectConfig` (`crates/noosphere-client/src/project.rs`),
   with serde `kebab-case` and `deny_unknown_fields`, and a default for every
   field except what identifies the factory.
2. Add a subcommand in `crates/noosphere-cli/src/main.rs` that joins, checks
   `participate`, builds `Factory::new(queue, …)` and runs its loops
   (`poll` or your feed, `mesh_to_factory`, `backstop`) in a `select!`, as
   `crates/noosphere-cli/src/beads.rs` does.
3. Test against recorded events and a stand-in for the factory's API, with a
   scratch node. The existing adapters' tests show the pattern. Never test
   against the real factory's credentials or user-level config.
4. Run the checks: `cargo fmt --all --check`,
   `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`.
5. Document it in `docs/`, link it from [the guide index](choose.md), add
   it to [Connecting any factory](../../concepts/factories.md), and record the
   decision in DESIGN.md.

Keep private factory details (hosts, internal names, private APIs) in the
private fork or config. This repository is public.

## Option 3: a session adapter

When the factory runs sessions you can read and message, but not hold
(vendor agents, an internal agent platform), follow the Devin adapter. It is
the same trait with holding refused: new work is announced and left running,
and what comes back is sent into the session as a message marked as coming
from another factory.

## Rules

An adapter keeps the [rules every integration
keeps](choose.md#rules-every-integration-keeps), and [one participant per
factory](choose.md#before-any-guide), through one front door. For an
adapter that means holding only with the factory's own block, annotating by
default where the queue is shared with other teams, and fencing text from
other factories wherever it posts it. Besides those:

- Raise each piece of work once; handoffs inside it are `Inside`, not new
  intents.
