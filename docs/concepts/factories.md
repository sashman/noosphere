# Connecting any factory

This page explains how factories that are not a single coding session join
the mesh: rigs of agents, trackers, hosted agents, agent frameworks, and
factories nobody outside can change. It builds on
[Ambassadors](ambassadors.md), since every factory needs something to speak
for it, and on [Inside a session](sessions.md), which covered the simplest
factory.

## Three seams

Every factory has three seams an adapter can attach to, without knowing the
factory's insides:

- it **takes work** from somewhere: a queue, a ticket, a prompt;
- its agents **call tools**, usually over MCP;
- it **lands code** through a git host.

## Nobody announces intent

No factory publishes "this is what I am about to build" on its own. So
Noosphere infers intent from whichever seam a factory has, and turns it into
one shape of event.

## Work events assume no workflow

A <dfn title="What a factory is doing, in one shape: scope, progress, native refs, key">work event</dfn>
describes a piece of work without assuming tickets, branches or pull
requests:

- **Scope** is what the mesh matches on: summary, repository, paths, topics.
  The [relevance check](noise.md#the-relevance-check) never looks at
  workflow steps.
- **Progress** is a small open set of words with no order (`planned`,
  `landed` and [the others](../reference/categories.md#progress-words)), and
  any other word is accepted. A factory that says nothing is fully supported. Progress may shape how loudly a
  finding is raised, never whether two pieces of work relate.
- **Native references** go with it, namespaced and untouched
  (`openrig/qitem`, `git/branch`), so a finding can name the item a person
  recognises.
- **A key** names the piece of work inside the factory, so later events
  about it are more of the same work, not new work. A withdrawal is not new
  work either.

## Findings advise; only the factory's own gates block

Every factory already has a way to hold work: a queue block, a dependency, a
hook, a required check. A finding stops work only through one of those
<dfn title="A factory's own way to hold work, which a finding may use">gates</dfn>,
and only where the factory's owner wired it in. Everywhere else, findings
advise.

## The patterns

Each <dfn title="One of seven ways to connect a factory, named for the seam it attaches to">pattern</dfn>
is named for the seam it attaches to. A factory can combine them.

| # | Pattern | Seam | Sees | Holds work | Guide |
|---|---|---|---|---|---|
| 1 | Mesh as a tool | the factory's MCP connectors | what agents choose to announce | only if the agent waits | [MCP server](../guides/connect/mcp.md) |
| 2 | Work-queue adapter | its queue or tracker | items created, claimed, blocked, closed | yes, with the factory's own block | [Work queues](../guides/connect/work-queues.md), [OpenRig](../guides/connect/openrig.md) |
| 3 | Session adapter | a harness or vendor API | the first prompt, turns, plans | rarely; usually it can only steer | [Coding sessions](../guides/connect/sessions.md), [Devin](../guides/connect/devin.md) |
| 4 | Git-host app | a GitHub App or webhook | assignment, pushes, pull requests | only at merge, if a check is required | [Hosted factories](../guides/connect/hosted-factories.md) |
| 5 | Gate shim | a framework's check before a tool call | each tool call | yes: allow, ask, deny | [Gate shims](../guides/connect/gate.md) |
| 6 | A2A peer | signed Agent Cards | intents and findings it sends | no | [A2A](../guides/connect/a2a.md) |
| 7 | Observer | OpenTelemetry, CloudEvents | what happened, after the fact | never | [Observer](../guides/connect/observe.md) |

What each pattern means in practice:

- **Mesh as a tool** needs a rules note (`integrations/mcp/AGENTS.md`) as
  much as the server: with no hooks, agents announce before building and
  check for replies at pauses because the rules tell them to. One endpoint
  serves a whole factory (`noosphere-mcp --listen`).
- **Work-queue adapters** see intent earliest. Drivers exist for OpenRig,
  Beads, Claude Code's task list and Linear. A hold may never end by itself,
  so each hold has a backstop: OpenRig and Beads hold for 15 minutes. Holding
  someone else's shared tracker changes their workflow, so Linear and GitHub
  only annotate by default.
- **Session adapters** for vendor-hosted agents can steer a session, never
  hold it. Writing into a session can cost the organisation capacity, so
  messages go only to sessions that are working.
- **Git-host apps** reach furthest and see intent latest: nothing can hold
  work before code exists.
- **Hosted factories have no ambassador, so the adapter speaks for them.** It
  publishes intents made from the issue or session, posts what comes back
  where the work's people read, and, with a `judge` section, answers other
  factories' intents against the work it announced.
- **Gate shims** are the only pattern where a finding blocks without a
  person. While a plan-changing finding is open, the gate asks before a
  consequential tool call. Its allow grants nothing, so the framework's own
  permissions still apply, and if the mesh is unreachable it allows, keeping
  the mesh advisory.
- **A2A peers** get an Agent Card signed by their node's key; a trust list,
  not the signature alone, says whose it is. An intent is a task that stays
  open while findings arrive; cancelling it withdraws the intent from those
  it reached.
- **Observers** keep places, not content: repository, folders and branch.
  What they learn decides what reaches the factory, never what others see.

## Factories of many agents: OpenRig

An OpenRig rig joins as one participant, through an ambassador seat; its
other seats do not run session hooks. The adapter (`noosphere rig`) reads
the rig's event feed and writes through the `rig` command, never the
terminal. A rig announces pieces of work (a ticket, a mission), not each of
the many handoffs a busy rig makes. Holding uses OpenRig's own block, with
the hold window as a backstop. Messages reach the ambassador seat as work
items, and it tells the seat that owns the matching work in its own words.
Inside a factory, OpenRig; between factories, Noosphere.

## Bridges

Some factories cannot have their agents changed, or reuse working folders
across tasks. A <dfn title="A factory's own app that turns its events into intents over A2A">bridge</dfn>
plugs in beside such a factory instead of inside it: it is the factory's own
app, in its own language, that turns the factory's events into intents over
A2A and hands what comes back to the unit that owns the work, never a
worker.

- The participant is the stable unit that owns work, never a reused folder.
  So `noosphere-mcp` is never registered in a harness's global config.
- The factory's own event id becomes the A2A message id, so a restarted
  bridge publishes each event once.
- A bridge never answers a person's approval for them.

## Protocols

MCP inside a factory, A2A between factories. Neither covers presence,
topic-based relevance, trust lists, or the shape of an intent and a finding;
those are Noosphere's own extensions to both.

| Noosphere | A2A | MCP |
|---|---|---|
| Participant | Agent Card | server and client info |
| Intent | a task; `contextId` threads it | `noosphere_publish_intent` |
| Finding | an artifact of the task | the tool's result |
| Approval of a send | `INPUT_REQUIRED` | `input_required`, or elicitation |
| Presence, topics, trust | extensions | extensions |

Next: [Across machines](machines.md).

Go deeper: [Connect a factory](../guides/connect/choose.md),
[Writing an adapter](../guides/connect/new-adapter.md),
[Bridges](../guides/connect/bridges.md),
[MCP tools](../reference/mcp-tools.md), [HTTP endpoints](../reference/http.md),
[Agents and untrusted text](../security/agents.md).
