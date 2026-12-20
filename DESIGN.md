# Noosphere design brief

Status: started 16 December 2026; a working prototype since, tested in fourteen field tests. "Noosphere" is a working name.

This brief keeps what was decided and why. How to set Noosphere up and connect a factory is in the README's quick start and the integration guides (`docs/README.md`). The evidence behind each decision is in `FIELD-TESTS.md`, deferred work in `TODO.md`, and a visual version of the brief in `design/index.html`, published at https://sashman.github.io/noosphere/.

## The problem

In an organisation where people run software factories, each person becomes a silo of one or more factories. The factories design and execute faster than their owners talk, so there is little room to compare notes before the work exists. The result is duplicate work and solutions that do not fit together.

## The idea

Noosphere is a factory of factories: a mesh that factories and agents opt into, where they discover each other, talk before they build, and bring what they learn back to their humans.

It is inspired by OpenRig's cross-agent communication and aims to be more dynamic and open. OpenRig rigs, lone sessions, hosted agents and private factories should all be able to join the same mesh.

## Principles

1. **Configurable, with sensible defaults.** Everyone works in their own bespoke way. Every behaviour has a default and can be changed, in layers from organisation to user to instance.
2. **Opt-in.** A factory or a single agent joins by choice.
3. **Protected boundaries.** Each participant shapes its own part of the communication graph. An ambassador (front door, orchestrator) takes the traffic so workers keep their context.
4. **Findings reach the human.** By default the ambassador raises a finding in the session the person is already using.
5. **Scales across infrastructure.** The same design runs on one machine and in a Kubernetes deployment on a remote agent platform.
6. **Protocol and product.** An open layer any factory can speak, and a working tool. Each shapes the other while both are built.
7. **Noise-intelligent.** Drowning in messages is the biggest risk. Silence is the default and only actionable findings interrupt.
8. **Extensible vocabulary.** The kinds of information exchanged are a starting set. Adding or changing one has to be easy.

## Concepts

**Participant.** What the mesh discovers is a boundary, not an agent: a front door with one agent or many behind it. A lone Claude Code session is a factory whose ambassador and worker are the same agent. A factory joins once, however many agents it has: what is behind the door (seats, queues, routing, reused working folders) is never an address on the mesh. Its presence may describe them.

**Ambassador.** The role that speaks for a factory on the mesh. Inbound messages stop there. It learns about its own factory through up to three inward channels, set per worker: **observe** (default: read plans, queues and commits), **report up** (workers tell it) and **query** (it asks a worker).

**Node.** The process that holds presence and routes messages. One per machine; the same process runs as an org node, or as a service in a cluster.

**Observer.** An optional participant with a wide subscription that accumulates the org-wide picture. It opts in like any other participant; the mesh works without one.

**Authority.** A message from another factory is information or a request, never a command. Authority to instruct exists only where the receiver has granted it to a named peer. A sender cannot claim it. Text from the mesh is data to the agents that read it.

## The fixed core

Everything about how a factory behaves is configurable. What stays the same everywhere is kept as small as possible:

- **An envelope**: who sent it, which category it belongs to, what it concerns, and a body the category defines.
- **A way to define categories.** A participant ignores any category it does not understand.

Default categories:

| Category | Carries |
|---|---|
| Presence | Who I am, what I am for, how to reach my front door, what my harness can do |
| Intent | What I am about to build and what it touches: summary, repo, paths, topics, plan, and references to the factory's own item |
| In flight | What I am working on now |
| Decision | A durable choice others should build against |
| Ask | A question or need put to the mesh |
| Finding | The outcome of a conversation: overlap, incompatibility, or a chance to reuse; urgent or for a digest |
| Receipt | Where the receiver stands on a message: nothing to say, accepted, declined, or waiting on the sender |

Intents and asks come in at a participant's front door; everything else goes home, to the human's session.

## The default story

1. Bob's lone session plans a retry wrapper for the HTTP client. Before executing, it publishes an intent.
2. The ambassador of Alice's rig compares the intent with what it has observed in its own factory and sees a retry library in flight.
3. The ambassador answers within Bob's hold. No worker is interrupted.
4. The result is a finding: "Overlap: Bob's planned wrapper duplicates Alice's in-flight library. Recommendation: Bob consumes Alice's." Bob's plan stops and his human decides; Alice's human sees a note of what was said.
5. If an observer has joined, it records the finding and catches the third factory that plans the same thing later.

## Noise

Four filters sit between factory activity and a person's attention:

1. **Publishing.** Only real intents go out: a plan or a piece of work, not every task or handoff.
2. **Matching.** A cheap relevance check at the node decides whether an ambassador sees an intent at all. No model tokens are spent on irrelevant ones.
3. **Conversation.** Ambassadors answer briefly, and most answers are a silent "nothing from me" receipt.
4. **Delivery.** Only actionable findings reach a human. Only an urgent overlap, incompatibility or reuse finding stops a plan; the rest waits for the next pause or a digest.

A feedback loop comes later: acting on or dismissing a finding tunes the earlier filters.

### The relevance check

The node compares an incoming intent with a profile of each other participant: what it has published (presence, in-flight work, decisions, its own intents), what it was observed doing, and rules its owner set ("always show me anything touching the billing API").

Stages, cheapest first, each switchable:

1. **Rules.** Who may reach whom, subscriptions, mutes.
2. **Structural overlap.** Same repo, overlapping paths, and dependencies: a participant lists the repos it `uses`, and work announced in one reaches it. Added after field test 6, where a breaking change to an endpoint reached nobody because the caller and the change shared only the word "http".
3. **Keyword similarity.** The intent's text against the participant's published items.
4. **Embedding similarity** (not built). Catches "retry wrapper" against "backoff library", and "JWT" against "access tokens", the one miss in the disclosure evaluation.
5. **Model triage** (not built, off by default). Duplicates the ambassador's judgement.

It outputs a score and the reasons ("same repo; paths overlap; shared term: retry"), which travel with the intent. Each receiver's settings govern its own inbox. When unsure, deliver: a missed overlap is invisible, a false match costs a few tokens to dismiss.

## Sessions

A session acts only during a turn, so the node holds messages and hooks deliver them at pause points: when a prompt is submitted, when a turn ends, and before a plan runs.

- **Holding a plan.** In Claude Code a `PreToolUse` hook on `ExitPlanMode` publishes the plan as an intent and, if it reached anyone, holds for up to 20 seconds. The hold ends early once every recipient has answered, but a reply that stops the plan does not end it, so the human sees every reply at once (field test 6: the later finding was the more serious). Only an urgent finding of a kind that changes plans stops it. A stalled node never blocks a session: hooks print nothing and exit 0 when anything is missing.
- **Waking an idle session.** Field test 4 stalled every time a reply needed someone to type. A watcher started as an `asyncRewake` hook peeks at the node and wakes the session when something worth showing arrives (`wake-idle-session`, default on).
- **A woken turn is report-only.** A turn the mesh started may only read and answer; a guard hook refuses edits and commands until the human's next prompt, in every permission mode (`woken-turn: full` lifts it).
- **Approval that auto mode cannot skip.** In field test 4 a session in auto mode sent an ask without its human. Sending tools now ask the human themselves: the MCP server returns an approval dialog (`input_required` on MCP 2026-07-28, elicitation before it) tied to the exact message, and anything but an accepted dialog with "send" ticked sends nothing. `session-sends: allow` turns it off.
- **Receipts.** `nothing`, `accepted`, `declined`, `waiting`. They end holds early, let a person say "waiting on you", and close findings.

### Harness adapters

A harness is the coding agent a session runs in. The node and protocol do not depend on it; each harness gets an adapter, described as data, with a fallback for each job it cannot do natively. Every adapter runs the same handlers (`noosphere hook <event> --agent <harness>`), and a session declares its harness's capabilities in its presence.

| Job | Native | Fallback |
|---|---|---|
| Announce a plan | A hook publishes and holds it | The rules tell the agent to call `noosphere_publish_intent`, which holds itself |
| Deliver at pause points | Hooks add held messages to the turn | The rules tell the agent to check its inbox |
| Wake an idle session | The harness starts a turn (`asyncRewake`, `codex queue`, an API) | A pane manager types into it (not built) |
| Approval the agent cannot skip | The MCP server's dialog | The harness's permission prompt, and sends refused in a woken turn |
| Ambassador engine | A headless, read-only run of the harness | Another harness's engine |

Built: **Claude Code** (all native), **Codex** (no plan hook, so the session announces with the tool; a watcher wakes it with `codex queue`), **opencode** (a plugin; its MCP client shows no dialog, so approval is its own permission prompt, which a person can auto-approve, so the guard also refuses sends in a woken turn). Cursor, pi and ACP were researched, not tried.

## Headless ambassador

`noosphere ambassador` answers the mesh for a project while its human works in an ordinary session, so a reply comes within the hold without waiting for a person (field test 1: without it, Alice's finding arrived after Bob had committed).

- **Two queues.** The node keeps a front door (intents and asks) and home (findings, replies, notes for the human). The ambassador collects the front door while present; if it stops, the session takes it back after two minutes. Nothing is lost.
- **One message, one judgement.** Each message is a short headless run (`claude -p` with Sonnet by default, or `codex exec`) that may only read the project, loads no hooks or MCP servers, and must answer in a fixed shape: nothing, a finding or an ask, and a note for its own human. About 7 to 8 seconds and $0.03 to $0.04 a message with Sonnet.
- **The process sends, not the model.** Replies go only to the sender, capped in length, and are copied to the human in a note. A finding goes to a peer only when the peer should change their plan; "an idea for later" stays with the ambassador's own human (field test 2). Whether it may stop the plan is a separate question, worded as "is there something to decide first?", which scored 10 of 10 where "should the plan change?" scored 0 of 5 (field test 3).
- **What it already said.** Before judging, it reads the findings it sent that sender and their answers, so it does not raise again what the sender declined (field test 7).
- **Authority.** Starting it is how a person opts in to the mesh being answered without asking them (`send-replies: false` drafts instead). A peer could try to talk the run into leaking files; read-only tools, the rules, length caps, replying only to the sender and copying every reply to the human limit that, and do not rule it out.

## Integration patterns for other factories

Researched 19 December 2026 across local orchestrators, hosted agents, tracker- and chat-driven factories, agent frameworks and agent protocols. The question was how a factory nobody outside can inspect joins without an adapter written for it.

**Three seams every factory has.** It takes work from somewhere (a queue, a ticket, a prompt), its agents call tools over MCP, and it lands code through a git host. An adapter attaches to a seam, not to a factory's insides.

**Nobody announces intent.** No factory surveyed publishes "this is what I am about to build". Noosphere infers intent from whichever seam a factory has and turns it into one shape of event.

### Work events assume no workflow

Decided 19 December 2026, so the mesh is not coupled to one way of working (tickets, branches, pull requests):

- **Scope is what the mesh matches on:** summary, repo, paths, topics. The relevance check never looks at workflow steps.
- **Progress is a small open set with no order:** `planned`, `active`, `changed`, `proposed`, `landed`, `withdrawn`, or any other word. A factory that says nothing is fully supported. Progress may only shape noise (a finding's default urgency), never relatedness.
- **The native event and native references go with it, namespaced and untouched** (`github/pull_request.ready_for_review`, `openrig/qitem`), so a finding can name the item a human recognises. The core knows no tickets or pull requests.
- **A key names the piece of work inside the factory,** so more events about it are more of the same work, not new work.

**Findings advise; only the factory's own gates block.** Every factory already has a way to hold work (an OpenRig queue block, a Beads dependency, a hook, a required check). A finding stops work only through one of those, and only where the factory's owner wired it in.

### The patterns

Each is named for the seam it attaches to. A factory combines them. Each has a guide in `docs/`.

| # | Pattern | Seam | Sees | Holds work | Built as |
|---|---|---|---|---|---|
| 1 | Mesh as a tool | the factory's MCP connectors | what agents choose to announce | only if the agent waits | `noosphere-mcp --listen`, one endpoint per factory, plus an AGENTS.md note |
| 2 | Work-queue adapter | its queue or tracker | items created, claimed, blocked, closed | yes, with the factory's own block | the `WorkQueue` interface and one driver: OpenRig, Beads, Claude Code tasks, Linear |
| 3 | Session adapter | a runtime or vendor API | the first prompt, turns, plans | rarely; usually it can only steer | Claude Code, Codex and opencode hooks; Devin's session API |
| 4 | Git-host app | a GitHub App or webhook receiver | assignment, pushes, pull requests | only at merge, if the org requires the check | `noosphere github` |
| 5 | Gate shim | a framework's check before an agent acts | each tool call | yes: allow, ask, deny | `noosphere gate` and shims for the Claude Agent SDK, OpenAI Agents SDK, LangGraph |
| 6 | A2A peer | signed Agent Cards | intents and findings it sends | no | `/a2a` on `noosphere-mcp --listen` |
| 7 | Observer | OpenTelemetry, CloudEvents | what happened, after the fact | never | `noosphere observe` |

What building them settled:

- **Pattern 1** needs the AGENTS.md note as much as the server: with no hooks, agents announce before building and check for replies at pauses.
- **Pattern 2** sees intent earliest. A hold may not end by itself (Beads), so the interface has a backstop; the way back in is the factory's own too (`tell`). Holding someone else's shared tracker changes their workflow, so Linear and GitHub annotate by default.
- **Pattern 3:** a vendor's session can be steered, never held. Of the vendor APIs checked on 20 December 2026 only Devin's is generally available; writing into a session can cost the organisation capacity, so messages go only to working sessions by default.
- **Pattern 4** has the widest reach and sees intent latest: on GitHub nothing can hold work before code exists.
- **Hosted factories have no ambassador, so the adapter speaks for them.** It publishes intents made from the issue or session, posts what comes back where the work's people read, and with a `judge` section answers other factories' intents against the work it announced, posting a note only when it answered (field test 14).
- **Pattern 5** is the only one where a finding blocks without a person. The gate's allow grants nothing, so the framework's own permissions still apply; the person's answer goes back to the sender as a receipt; if the gate is unreachable the default is allow, keeping the mesh advisory. Shims are the only code outside Rust.
- **Pattern 6:** the node signs the participant's Agent Card with its own key, and a trust list, not the signature, says whose it is. An intent is a task that stays working while findings arrive as artifacts; cancelling it withdraws the intent, which reaches only those the intent reached (field test 13).
- **Pattern 7** keeps places, not content: repository, folders and branch. An observation decides what reaches the factory, never what others see, and counts for a day.

### Factories of many agents: OpenRig

Built 19 December 2026 against OpenRig 0.6.13 (`docs/openrig.md`), and the case that shaped Pattern 2.

- **One rig, one participant,** through an ambassador seat. Seats do not run the session hooks.
- **The adapter reads the daemon's event feed** and writes through the `rig` command, never the terminal.
- **What a rig announces is a piece of work** (a ticket, a mission or slice), not each of the hundred handoffs a busy rig makes a day. The adapter decides what starts a piece without a model; whether it is worth announcing is the ambassador seat's call.
- **Holding uses OpenRig's own block,** with the hold window as its backstop; `on-new-work: annotate` leaves work running.
- **Messages reach the ambassador seat as work items,** and it tells the seat that owns the matching work in its own words.
- **Approval goes to OpenRig's human address** (`human@host`) as a work item. That is audited, not enforced: a seat could act as the human.
- Inside a factory, OpenRig; between factories, Noosphere.

### Bridges

Added 20 December 2026, after a maintainer of a private factory asked to plug in beside it rather than inside: its rules forbid changing how its agents behave, and its workers' folders are reused across tasks. A bridge is the factory's own app, in its own language. It turns the factory's events into intents over A2A, and hands what comes back to the unit that owns the work, never a worker (`docs/bridges.md`, `integrations/bridge/a2a_bridge.py`).

- The participant is the stable unit that owns work, never a reused folder; so `noosphere-mcp` is never registered in a harness's global config.
- The factory's event id is A2A's `messageId`, so a restarted bridge publishes once.
- A bridge never answers a person's approval for them.

### Guides for integrators

For an organisation where each factory's maintainers point their own agents at this repository: `AGENTS.md` sends an agent to `docs/README.md`, which asks where the factory takes work, whether its agents take an MCP server, and whether it speaks A2A or emits telemetry, then names the guides that fit and the checks to run with a scratch probe participant. A factory none of them fits starts with `docs/new-adapter.md`. Each new integration adds a guide, a row in the index, and a line here.

### Protocols

MCP inside a factory, A2A between factories. Neither covers presence, topic-based relevance, trust lists or the shape of an intent and a finding; those are Noosphere's own extensions to both (`dev.noosphere/mesh` in MCP, an extension on the Agent Card), to be published so the mesh's ideas travel.

| Noosphere | A2A | MCP |
|---|---|---|
| Participant | Agent Card | server and client info |
| Intent | a task; `contextId` threads it | `noosphere_publish_intent` |
| Finding | an artifact of the task | the tool's result |
| Approval of a send | `INPUT_REQUIRED` | `input_required`, or elicitation |
| Presence, topics, trust | extensions | extensions |

### Prior art: Gas Town's Wasteland

The closest thing found to a mesh of factories: a shared DoltHub database where factories post, claim and complete work. It has no coordination before building ("a signal of intent, not a distributed lock"), its trust and federation were never finished, and it emptied out by mid-2026. Worth taking: findings as data with confidence and evidence, no rating your own work, a one-page guide to joining. Worth avoiding: one party whose merge everything waits on, optional signatures, one vendor's storage, other factories' content treated as instructions. Noosphere does not depend on strangers: telling peers what you are about to build is useful with two of them.

## Across machines

Each machine runs its own node. Sessions, hooks, tools and ambassadors talk only to the node on their machine, over its Unix socket, so nothing about them changes when the mesh spans machines (field test 7: no change, same timings).

- **Topology: both, configurable.** By default each person's node links to an org node (`noosphere node --hub`), which passes envelopes on once, recognised by id. Several org nodes link to each other (field test 10). Direct links stay available for a small team.
- **Identity: a node key and a trust list by default.** Each node makes an Ed25519 key pair; the trust list names each trusted node's key, person and name. Linking is a two-way challenge, and a link may only list, relay and fetch. The node an envelope starts on signs it, so a relay can pass it on but not change it, and ids are scoped by person (`sash/prime/alice`). Tailscale, SSO or code-host membership could be other identity sources, set at the org layer.
- **The receiver decides.** A mesh-wide envelope goes to every node, and each runs its own relevance check against its own participants.
- **What leaves a machine: interests first, the plan on a match.** In the disclosure evaluation (`eval/disclosure`, 24 plans against five receivers), a summary alone caught 7 of 14 findings; interests (repo, paths, topics) delivered 13 of 14, and judging the full plan only where interests matched caught 13 of 14 while sending plan text to 34 of 120 receivers. So by default (`share-plans: on-match`) an intent leaves without its plan, and a node where someone matches fetches it from the sender's node. `full` sends it everywhere. `never` keeps it home even on a match, for a factory whose briefs must stay there; the receiver is told so.
- **Offline machines catch up.** Every node keeps a day's log of what it passed on (on disk), and asks each link for what it missed from a saved cursor. A node that was away, a message addressed to someone away, and a machine just started all catch up, and nothing arrives twice (field tests 9 and 10).
- **Gaps.** A plan fetched through an org node crosses it unencrypted, and the sender's node cannot check that the asker really matched. Every message still goes to every node. Intents do not expire for receivers. The cluster layout is untested on Kubernetes.

## Configuration

Layers, most specific first: instance (`.noosphere.json`), user (`$XDG_CONFIG_HOME/noosphere/user.json`), organisation (`noosphere node --org`), built-in defaults. The most specific layer that sets a value wins. Every key is in `docs/config.md`.

| Setting | Default |
|---|---|
| Participation | Off until you opt in |
| Publishing an intent | Hold for 20 seconds for replies, ending early once all have answered |
| What stops a plan | Only an urgent overlap, incompatibility or reuse finding |
| Relevance stages | Rules, structural overlap, keywords |
| Inward channels | Observe |
| Peers allowed to instruct | Nobody |
| Finding delivery | Raised in the session at its next pause; the rest in a digest |
| Idle session | Woken when something arrives |
| Turn started by the mesh | Read and answer only (`woken-turn: report-only`) |
| Sending from a session | The human approves each send in a dialog no permission mode answers (`session-sends: ask`) |
| Silence | A "nothing from me" receipt, never shown to anyone |
| Headless ambassador | Not running until started; Claude Code with Sonnet, 2 at once, 60 seconds each, sends its own replies |
| Plans to other machines | Only where someone matched (`share-plans: on-match`) |
| Work queues and trackers | OpenRig and Beads hold for 15 minutes; shared trackers annotate |
| Gate | Ask on a consequential tool call while a plan-changing finding is open; allow if the mesh is unreachable |

## Architecture

Rust from the start, modular enough that only the outer pieces know what environment they run in. The Rust is plumbing: judging a match, holding the conversation and wording a finding stay with the agents, guided by the ambassador rules.

| Crate | Role |
|---|---|
| `noosphere-core` | Envelope, categories, work events, identity and card types. No I/O. |
| `noosphere-transport` | Carries messages: a Unix socket on one machine, TCP between nodes. |
| `noosphere-node` | Presence, routing, the relevance check, links, keys, trust list, signing, catch-up and plan fetching. Storage, relevance and identity each sit behind a trait. |
| `noosphere-mcp` | The MCP server for a session (stdio) or a whole factory (Streamable HTTP, `--listen`), which also serves the gate and the A2A endpoint. Built on `rmcp`, the official Rust SDK. |
| `noosphere-cli` | The `noosphere` command: the node, inspection, the headless ambassador, the hooks, and the adapters (`rig`, `beads`, `github`, `linear`, `devin`, `gate`, `card`, `observe`). |
| `noosphere-client` | What the CLI and the MCP server share: config, talking to the node, formatting for a session, the work-queue driver and adapters. |

## What the field tests taught

Fourteen runs, from two sessions on one machine to four nodes across a container boundary (`FIELD-TESTS.md`).

- **A reply has to come without a person** (1, 4): the headless ambassador and waking idle sessions.
- **Stopping a plan is expensive; reserve it** (2, 3): only urgent overlap, incompatibility or reuse, and only when there is something to decide first.
- **A permission mode is not approval** (4, 5): approval moved into the server.
- **Wait for every answer** (6): the first answer is not always the most serious.
- **Keywords cannot see that one service calls another** (6): dependencies (`uses`) as structural overlap; reverse dependencies are still open.
- **A peer without an ambassador needs longer than 20 seconds** (6): still open.
- **Integration bugs live in the seams** (6, 11, 12): environment variables, a schema dialect, a missing hook, a human address. The protocol carried over unchanged.
- **Machines add nothing to sessions** (7 to 10): topology, identity and plans on a match needed no change to sessions, hooks or ambassadors.
- **An ambassador must remember what was declined** (7).
- **A withdrawal is not new work** (13), and **a note nobody acts on is noise** (14).

## Not built yet

- The org observer, embedding similarity, and feedback tuning of the filters.
- Granting a peer authority to instruct.
- Live tests with a GitHub App, a Linear workspace and a Devin organisation; a framework's own A2A agent and exporter; a cluster on Kubernetes.
- Encrypting a fetched plan for the node that asked; intents that expire for their receivers; routing by topic at the org node.

## Open questions

- **Holding for a peer without an ambassador.** Wait longer for peers whose replies need a person, or hold until they acknowledge.
- **Reverse dependencies.** Work in a client that calls a service reaches the service only through keywords.
- **Revised plans.** A revised plan is a new intent; an intent could name the one it revises.
- **Passive observation in a plain session.** What stands in for plans, queues and commits when ambassador and worker are the same agent.
- **Rules for holding.** How long, what happens when the mesh is unreachable, consent before holding another team's work.
- **Chat-launched factories.** Whether they need an eighth pattern, a bot in the channel where work starts.
- **Identity and trust.** Other identity sources; how a participant, not its node, proves who it is; how trust lists layer for a factory with no domain.
- **Vocabulary.** What a new category declares and where that lives; Noosphere's own topics or an existing taxonomy; the fields that make a finding actionable.
- **Learning from receipts.** Accepted and declined findings are not yet fed back into relevance.
