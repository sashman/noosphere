# Noosphere design brief

Status: started 16 December 2026; a working prototype since, tested in sixteen field tests.

This brief keeps what was decided and why. How to set Noosphere up and connect a factory is in the README's quick start and the integration guides (`docs/README.md`). The evidence behind each decision is in `FIELD-TESTS.md`, deferred work in `TODO.md`, and a visual version of the brief in `design/index.html`, published at https://sashman.github.io/noosphere/. The observability layer is built up to the OpenTelemetry export; its page, `design/console.html`, is served live by `noosphere console` and shows sample data when opened on its own.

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
- **Identity: a node key and a trust list by default.** Each node makes an Ed25519 key pair; the trust list names each trusted node's key, person and name. Linking is a two-way challenge inside an encrypted connection (below), and a link may only list, relay, fetch and catch up. The node an envelope starts on signs it, so a relay can pass it on but not change it, and ids are scoped by person (`sash/prime/alice`). A running node reads its trust list again every few seconds (`--reload-trust-every`), so a node is added, has its key replaced or is removed by editing the list, and the links of a key taken off it close at once. A node replacing its own key signs the change with the old one, and nodes that trust the old key take the new one without an edit (Replacing keys). Instead of a trust list, an organisation can trust nodes through its identity provider: a node holding a certificate from the organisation's signing key is trusted (Sign-in). Tailscale or code-host membership could be other identity sources.
- **The receiver decides.** A mesh-wide envelope goes to every node, and each runs its own relevance check against its own participants.
- **What leaves a machine: interests first, the plan on a match.** In the disclosure evaluation (`eval/disclosure`, 24 plans against five receivers), a summary alone caught 7 of 14 findings; interests (repo, paths, topics) delivered 13 of 14, and judging the full plan only where interests matched caught 13 of 14 while sending plan text to 34 of 120 receivers. So by default (`share-plans: on-match`) an intent leaves without its plan, and a node where someone matches fetches it from the sender's node. `full` sends it everywhere. `never` keeps it home even on a match, for a factory whose briefs must stay there; the receiver is told so.
- **Offline machines catch up.** Every node keeps a day's log of what it passed on (on disk), and asks each link for what it missed from a saved cursor. A node that was away, a message addressed to someone away, and a machine just started all catch up, and nothing arrives twice (field tests 9 and 10). A node also remembers who had joined it, so a restart does not take its projects off the mesh (field test 15).
- **Gaps.** A plan fetched through an org node is readable there: links are encrypted, but not end to end. The sender's node cannot check that a plan's asker really matched. Every message still goes to every node. Intents do not expire for receivers. The cluster layout is untested on Kubernetes.

### Two-way, encrypted links

Field test 15 showed that a laptop on a company VPN often reaches the org node but cannot be reached by it, and that links crossing a tunnel carried plans in clear. Since 0.2 both are handled in the link itself.

- **One connection per pair of nodes, used both ways.** Each request on a link carries an id and each response names the id it answers, so either node asks over the connection, whichever opened it, and answers may overtake each other. The node that accepts a link treats it exactly as one it dialled: it lists that node's participants, relays to it and counts what it delivers there, fetches plans from it, and catches up from it. So a node that cannot be reached is a full member through its `--peer`, and people's nodes need not listen at all when there is an org node.
- **No dial-back, one link kept.** A node never dials the address another advertises (`--advertise` is only shown in logs and journals). If two nodes end up with two links (both `--peer` each other, or a node restarted and its old connection lingers), both keep the one dialled by the node whose name sorts first, and of equals the newest; the other closes quietly, and its side dials again only once the kept link is lost.
- **Encrypted with the keys in the trust list.** Before any message, the dialler sends one plain line naming the protocol and the two nodes run a Noise handshake (`Noise_XX_25519_ChaChaPoly_BLAKE2s`, the `snow` crate). Each node's static key is its Ed25519 node key in X25519 form, as libsodium converts it, so there is no second key to make, copy or trust (using one key for both is analysed in [ePrint 2021/509](https://eprint.iacr.org/2021/509)). The hello and link challenge then run inside the encrypted connection, and each side also checks that the key the connection is encrypted to is the X25519 form of the key the trust list names for the node that claims it, so no node can pass on another's handshake. Data is split into Noise messages of at most 64 KiB; nothing above the transport changed.
- **No plain mode.** Encryption has no off switch: a plain link would only be a way to leak plans by mistake, and its cost is one handshake per link.
- **Versions.** Links speak protocol 1 from 0.2; 0.1 nodes spoke 0. A 0.2 node that gets a plain hello answers, in the old protocol, that it needs 0.2 or newer, and logs and journals the older node once; a 0.2 node whose preamble gets a plain error back says the peer runs an older noosphere. Every node in an organisation moves to 0.2 together.
- **A refused node is told when it is trusted.** A node that refuses a key it does not trust keeps the refused connection open (at most 64, for at most 10 minutes) and, when its trust list changes, says so on it; the refused node dials again at once instead of at its next retry, which backs off to 30 s. An older node closes the connection instead, and the refused node waits as before.
- **Tested** in `crates/noosphere-node/tests/link.rs`, with real TCP: a node with no listener is listed elsewhere, its intent is counted and its plan fetched through the org node, what it published while the org node was down arrives once after an in-process org restart, two nodes that dial each other keep one link, a tap on the wire sees no plan, summary, id or handshake text, and a handshake passed on over a connection encrypted to another key is refused. The same ran with real processes and a 0.1.1 node (both version errors).

### Replacing keys

Reloading the trust list (above) makes replacing a key an edit, but someone still has to make that edit on every machine, and nothing tells a node whose edit to believe. Two steps follow, both through the identity-source trait, so nothing above it changes. The first is built.

- **A planned change: the old key vouches for the new one (built).** `noosphere identity --rotate` makes a new key pair and a record, "node X's key is now N", signed with the old key and the new one, kept next to the node key (`<key file>.key-changes.jsonl`). The record goes into the link handshake both ways (`challenge` and `link` carry every change the node knows of). A node that trusts the old key for X takes the new one, keeps the change next to its trust list (`<trust list>.changes`; the list itself is left as the person wrote it), journals it, closes links on the old key and refuses it from then on. A node that takes a change passes it on at once to its other links, and shows it in every handshake after, so the org node spreads it and nodes that were away get it when they next link. Changes chain (A to B, then B to C) and are taken in any order. `--take-key-changes off` turns this off; a new key then goes in the list by hand. This cannot recover from a stolen key, since the thief can sign a record too.
- **A lost or stolen key: the organisation decides.** An org admin key, kept off the org node (on a person's machine, or a hardware key), signs the trust list as a numbered document. Every node is given the admin public key once, when it is set up; `noosphere trust add|replace|revoke` makes the next version, the org node passes it on, and a node takes a newer version only if the admin key signed it. Revoking a stolen key is publishing a version without it: its links close everywhere within seconds, and nodes that were away learn it when they catch up. The field test's step of copying the list by hand goes too.
- **Defaults.** With an org admin key, the signed list is the identity source, and a self-vouched change counts only once the admin key has signed a list with it, so a stolen key cannot replace itself. Without one (a small team, no org node), the plain file stays the source and self-vouched changes are taken. `trust-source: file | org-signed` at the org layer picks.
- **Conflicts (built).** Two different changes for the same old key mean someone else holds it: the node takes neither, refuses that node, journals a `key-conflict`, and passes both on, so every node refuses it. A person settles it by editing the list and the changes file.
- **Encryption follows.** A link's encryption key is the node key in X25519 form, so a new node key is a new encryption key.

Open: who holds the admin key, and where; whether to require two admins to sign a revocation. Sign-in (below) proposes answers.

### Sign-in

A trust list names every key, which does not scale to an organisation, and does not notice when someone leaves. With `--trust-source idp`, the organisation's identity provider says who someone is and a certificate ties that person to a node key. Noosphere keeps no accounts. Built: certificates, the `idp` source, enrollment of people and of service nodes, renewal, revocation (by hand and over SCIM), a signing key kept off the org node, the audit journal, and sign-in for the org console. Guides: `docs/sign-in.md`, and `docs/enterprise.md` for a rollout.

- **Certificates.** The organisation has one signing key; every node is given its public half once (`org-ca`). A certificate says "key K is node N of person P (or of team T, for a service node), until time E", signed by that key (`noosphere-node-cert-v1`, then the other fields as canonical JSON). A node with `--trust-source idp` trusts any node holding a valid one, and a trust list, if present, still counts and comes first.
- **Passed on like key changes.** Certificates travel in the link handshake (`challenge` and `link`) and as a `certificates` request as soon as a node takes one, and each side sends all it knows again once a link is up, so a node learns of nodes it never linked to and can check what they sign. Certificates go only to nodes that showed some in their handshake: an older node closes a link on a request it does not know. Since this release a node answers an unknown request with an error instead, so later additions are safe.
- **Expiry closes links.** A node lets go of an expired certificate at its next trust reload, and links on that key close everywhere. A newer certificate for the same node replaces the older one, which is how a key is replaced under sign-in.
- **Enrolling a person's node.** `noosphere enroll --org <host:port>` asks the org node where to sign in, signs the person in with the OAuth device flow (RFC 8628, so it works over SSH), and sends the ID token over the link connection. That connection is encrypted to the node's own key, so a token can only enroll the key that sent it. Before sending, the node checks that the org node holds a certificate from `org-ca`, marked `org`, for the key the connection is encrypted to. The org node (`--enroll <settings>`) checks the token against the provider's published keys (issuer, audience, expiry, signature; never `none` or shared secrets), requires a group (`noosphere-members`), names the person from `preferred_username` or `email`, and signs a certificate for 7 days. It trusts the node at once and passes the certificate on. A node name belongs to one person or team at a time.
- **Enrolling a service node.** A CI runner or cloud agent has no person to sign in. The org node's settings hold service rules: an issuer (GitHub Actions, a Kubernetes cluster, any OIDC workload issuer), an audience, claims that must match, the owning team, a node-name prefix and a lifetime (24 hours). A matching workload token gets a `service` certificate, and the node's participants read as `team:<team>/<node>/…`, so a service never passes for a person. `noosphere enroll --workload github-actions` asks the job for its token.
- **Renewal.** A running node renews two thirds of the way through its certificate's life, the way it enrolled (`node-key.enroll.json`): with the provider's refresh token, a token file read again, or a fresh GitHub Actions token. The new certificate goes out to every node before the old one runs out, so links stay up. If renewal fails, the certificate expires and the node is refused until someone enrolls it again.
- **Revocation.** A revocation, signed with the organisation's key, voids every certificate issued before a time for a person or team, a node, or a key (all that it names must match). Revocations are separate records, kept as a set, so two admins revoking at once never overwrite each other. They spread like certificates: when a link comes up (before certificates, so a void one is never taken) and as soon as a node takes one. Enrolling again later issues a newer certificate, which is not covered, so a revocation needs no undo. Certificates last at most 90 days, so a revocation older than that is let go.
- **Leaving the company.** The org node can take SCIM 2.0 pushes from the provider (`scim` in the enrollment settings, behind a bearer token). A user deactivated or deleted, a user removed from the group that may enroll, or a service team's group emptied or deleted, is revoked at once. It keeps only each user's id, name and whether they are active, and each group's members. `noosphere cert revoke` writes a revocation to a file the org node reads (`--revocations`), for a stolen key or a provider without SCIM.
- **The signing key off the org node.** Instead of a key file, the org node can use a command that signs stdin and prints the signature: a KMS's or a hardware key's own tool, or `ssh` to an admin's machine running `noosphere cert sign`. Every signature is checked against the configured public key before use. This answers "who holds the admin key, and where" with a default of "a KMS, or one admin's machine", without a client for each cloud.
- **The audit journal.** The org node appends a JSON line for each enrollment (enrolled, renewed or refused, with why), each revocation it takes and where from, and each sign-in to, refusal by, opening of and sign-out from the org console. It is a file apart from the node's journal, which is pruned after days and holds traffic: a company keeps the audit journal as long as its rules say and ships it with the log agent it already runs. `audit` in the enrollment and console settings, `audit.jsonl` by default, `off` for none. The OpenTelemetry export, when built, can carry it too.
- **The org console, from other machines.** `noosphere console --sign-in <settings>` serves an org node's console to the people the organisation's sign-in admits; a person's console refuses the flag, since it shows message text. Two ways in, one picked in the settings: the console signs people in itself (authorization code flow with PKCE, nonce checked, sessions in memory for 8 hours, a `__Host-` cookie), or a sign-in proxy does (Cloudflare Access, Google IAP, Pomerium, oauth2-proxy) and the console checks the signed token it attaches to each request against the proxy's keys. An identity header on its own is never trusted. `allow` lists emails, verified email domains and groups; empty admits nobody. The `Host` and `Origin` checks take the public address, and it stays read-only.
- **Defaults.** `--trust-source file` stays the default, so a small team sees no change. Person certificates last 7 days and service certificates 24 hours, both set in the enrollment settings.
- **Tested** with a stand-in provider that signs tokens with a key made at run time (`crates/noosphere-cli/src/enroll.rs`): a member signs in through the device flow and her node links with only its certificate; tokens outside the group, for another client, expired, from another issuer, signed with an unpublished key or unsigned get nothing; a node given another organisation's key sends no token; a CI token enrolls a team's service node only for the matching repository and name prefix. `crates/noosphere-node/tests/link.rs` links three nodes over TCP with certificates only, refuses one signed by another key, checks a message signed on one node against its certificate on another, and closes a link when its certificate expires. Field test 17 ran it all with a real provider (Dex) on two machines: people enrolled through the device flow, renewed with the refresh token, were revoked by hand and over SCIM, a CI-style service node enrolled with a client-credentials token, and the org console signed people in.

Not built yet (in order): a group poll for providers that cannot push SCIM; roles from groups (member, observer, admin), with observer replacing the console's `allow`; approvals for a service node routed to its owning team, and service nodes drafting replies by default; trusting another organisation's signing key for named groups; tests with Okta, Entra ID and a real sign-in proxy.

## Observability

Designed 20 December 2026, from a survey of agent telemetry standards and of the dashboards built for agents, fleets of agents and service meshes. Steps 1 to 4 of the build order are built: the node keeps the journal, clients report to it, `noosphere trace` reads it, `noosphere console` serves every view live, and people's nodes report counts to their org node, whose console shows the org scope. `design/console.html` is the page for both: served by the console it reads the node, opened on its own it shows every view with sample data.

**What it has to answer.** Tools that watch agents answer "what did my agent do, and what did it cost". The mesh's question is different: what happened to a piece of work between factories, and was it worth the interruption. Three people ask it:

- **A person:** what is waiting for me, what happened to my plan, and why did nobody tell me.
- **A factory's owner:** is my front door answering in time, what did it say for me, and what left my machine.
- **The organisation:** is the mesh useful or noisy, and are the nodes linked.

**What is lost today.** The node keeps envelopes and who collected them. The decisions around them go to a log line or nowhere: the score of a participant that did not match, a delivery dropped by the hourly budget, how a hold ended, what an ambassador's run took and cost, whether a person was shown a finding, which node fetched a plan.

### The unit is a conversation

One intent or ask and everything that follows from it: who was considered, who heard it and why, who answered, how the hold ended, what the person did. Its id is the first message's id, and replies already point back with `in_reply_to`, so the envelope does not change.

None of the eight agent observability products surveyed has this unit. They all nest spans in a trace in a session inside one application, with one owner. A conversation crosses owners, and most of it is decisions, not model calls.

### The journal

Each node keeps a journal on disk beside its message store: one line per event, for seven days by default. The kinds of event are an open set, named like categories.

| Event | Written by | Says |
|---|---|---|
| `published` | the node | who, which category, what left the machine with it |
| `checked` | the node | for each participant considered: the score, the threshold, the reasons, and whether it was delivered, fell below the threshold, went over the hourly budget or was muted |
| `passed-on`, `plan-fetched` | the node | to or by which node, for which participant |
| `collected` | the node | by which seat |
| `held` | a hook, a queue adapter, the gate | the window, how it ended, after how long |
| `judged` | an ambassador, a hosted adapter | the engine, the seconds, the cost, the kind of answer, any error |
| `shown` | a hook or adapter | where a person was shown a finding |
| `answered` | from receipts | accepted, declined or waiting |
| `approval` | the MCP server | a send approved or refused |
| `link`, `caught-up` | the node | linked, lost, refused and why; how many entries arrived |
| `door` | an adapter | that it is alive, and its errors: a webhook refused, a poll that failed |

- **The node writes what it does; clients report theirs** with one new request, `note`, sent without waiting for an answer. A journal that cannot be written never delays a session, as with every hook.
- **No content.** An entry holds ids, scope, scores, reasons, timings and kinds. Text stays in the message store, where it already is; the console joins the two for the person whose machine it is. OpenTelemetry's GenAI conventions made the same choice: content is captured only when asked for.
- **Read like the inbox.** `journal { after, wait_ms }` returns the entries after a sequence number and waits for more, the shape `inbox` and `catch-up` already have. A jump in the numbers tells a reader it missed something.

**A sender learns who did not match.** "Why did nobody hear about my plan?" needs the checks other nodes ran. A node already answers a relay with who matched; it adds, for those who did not, the score and the reasons (`explain-checks: reasons`). The reasons come only from what the participant published. A mute or a private rule reads as "no match" and is never named. `matched-only` keeps today's answer.

### Three ways out

1. **On the machine.** The command line (`noosphere trace <id>`, `noosphere watch`, `noosphere status`) and the console read the node on its socket. Nothing leaves.
2. **To the organisation, as counts.** A node linked to an org node sends it a report every fifteen minutes (`report: counts`): how many plans passed each filter, how answers timed against holds, and the health of its doors. No ids and no text. It is an envelope of a new category, `report`, signed and passed on like any other, so the vocabulary carries it and nothing new listens. `off` sends nothing; `conversations` adds a line per conversation with its scope and outcome. The org node already sees every mesh-wide envelope that crosses it; a report adds only what happened at the edges.
3. **To the organisation's own tools, as OpenTelemetry** (`telemetry.otlp-endpoint`, off by default). A conversation becomes a trace, a step in it a span or a span event.
   - **Noosphere's own schema underneath, a mapping on top.** Every GenAI semantic convention is still marked "Development", and their first separate release (November 2026) renamed about twenty things. There are conventions for A2A calls and for an agent's planning step, and none for agents publishing to each other, for teams, or for anything like a finding. The export uses the messaging conventions for publish and deliver, the A2A ones on the A2A endpoint, and `noosphere.*` attributes for the rest, and says which version it follows.
   - **The trace id comes from the conversation's id,** so every node writes into the same trace with no new field on the envelope.
   - **Linked to the factory's own trace, not nested in it.** MCP carries `traceparent` in a request's `_meta`, and Claude Code and Codex hand hooks a `TRACEPARENT`. The intent's journal entry keeps it and the export makes it a span link, so a harness's trace leads to the conversation it started.
   - **Written by hand as OTLP over HTTP,** the format `noosphere observe` already reads. The Rust SDK's traces are still beta.

### Measuring noise

Each of the four filters gets a count: plans announced, reached another factory, got more than silence, stopped a plan; then what people did with the findings.

- **Precision:** of the findings a person answered, how many they accepted.
- **Answers inside the hold:** an answer after the hold is one the plan did not wait for.
- **Late findings:** a finding that arrived after the plan ran, which is how field test 1 failed.
- **Suspected misses:** two pieces of work that landed touching the same paths with no conversation between them. This needs the org observer.

Counted per reason for the match, these are what "learning from receipts" needs. The console proposes a setting ("plans delivered on shared words alone led to no accepted finding: raise `relevance-threshold` here") and changes nothing itself.

Service-mesh dashboards colour a line by its request rate, which says nothing at tens of messages a day. Everything here is a count or a single conversation.

### The console

`noosphere console` serves the front end. Like the MCP server it is a separate process that reads the node on its socket, so the node gains no HTTP.

| View | Answers | For |
|---|---|---|
| Needs you | findings waiting for an answer, sends waiting for approval, and what the ambassador handled alone | a person |
| Conversations | one row per plan; a sequence diagram of what happened; who heard it, with scores and reasons | a person, an owner |
| Mesh | a ring of front doors grouped by machine, a line for each pair that heard each other, bending through the org node that passed it on | everyone |
| Noise | the funnel and the measures above | an owner, the organisation |
| What left this machine | which plan texts were read on which machines and why; what was said on your behalf | an owner |
| Health | the node, its links, each door and how fast it answers | an owner, the organisation |

- **What needs a person comes first.** Every fleet view surveyed ends up with the group that blocks a person on top (Claude Code's agent view, OpenRig's "Needs you", Gas Town's problems view).
- **The console is the record, not the delivery.** A dashboard alone gets bypassed: one Gas Town user "found myself in tmux panes anyway". Findings keep reaching the session, and the same journal feeds one line for a status bar or a tab title.
- **One page of plain HTML and script built into the binary, with no build step.** It is the second exception to Rust only, after the gate shims. Live updates are server-sent events fed by the journal's long poll.
- **Loopback, a token and a host check.** It binds to this machine, puts a random token in its link and refuses a request whose `Host` or `Origin` is not its own, since a loopback page is otherwise open to any site a browser visits. An org console binds wider only behind the organisation's own sign-in (`--sign-in`, Sign-in).
- **Read-only first** (`console: read-only`). Answering a finding from the console comes next (`answer`): a 2026 study of people supervising parallel coding agents found a dashboard raised throughput and did not make them feel more in control.
- **An org node shows scope and counts.** The same views, fed by what crossed the node and what nodes reported: never a finding's text, a score, or what is behind a door.
- **The org node also shows who is linked but not taking part.** A node that links and has no participant joined is in the mesh and has opted in nowhere. It hears and says nothing, and the org console lists it, so an organisation can see where adoption stops. That is all the org node already knows from the link; nothing more is reported.
- **One mark for identity.** A person is a round mark with their initial (two letters, set smaller, where initials collide), and your own mark is filled. The org node's mark is the logo's dome and arc, since it is the layer that passes plans on. A machine is the person's mark and the machine's name; a front door is the person's mark and the door's name; in a sentence a machine reads as a possessive ("Cy's cloud"). The same mark heads a lane in the sequence diagram, a door on the mesh and a name in every table; the node's own lane is a plain ring, so it never reads as a second copy of the door. Colour cannot carry identity: an organisation has more people than hues that stay apart for colour-blind readers, and blue, orange and red already mean something here. Full ids show only in tooltips and where you would copy them.
- **A record, not a dashboard.** Rules and type instead of boxes, measures as sentences instead of tiles, no accent bars, and colour only where it means something: blue for traffic, orange for what reached a person (a late finding included), red only for an error. Status is a word: quiet outcomes in regular weight, warnings in bold slate with a word ("Check"), never a colour of their own. A selected thing (a row, a door) takes a blue tint; a control that is on takes a grey fill. Tables of numbers size to their content.
- **Hover explains, the page stays plain.** Every mark, door, relative time, column header and status word has a tooltip: the full id and state, the exact time, what a column measures, what a word means. Nothing on the page depends on it.
- **The identity.** The mark is a dome (the work) under an arc (the layer over it), with a dot of first light for what reaches a person (`design/mark.svg`). It is also the status light in the bar and the favicon: a blue arc while the node talks, the orange dot when something needs you, a red dot for an error. Type is Bricolage Grotesque for display, IBM Plex Sans for text, IBM Plex Mono for ids and code only; the night tile (#0f141c) is the dark surface.

### Next to the observer

The org observer (Concepts) is a participant that reads what it is sent and may speak. This layer reads no content and says nothing. `noosphere observe` (Pattern 7) reads a factory's telemetry to learn where it works; this writes the mesh's own.

### Defaults

| Setting | Default |
|---|---|
| Journal | On, seven days kept (`journal: off`) |
| Telling a sender why nobody matched | Score and reasons; mutes and private rules read as no match (`explain-checks: reasons`) |
| Reports to the org node | Counts only (`report: counts`) |
| OpenTelemetry export | Off |
| Console | Not running until started; this machine only; read-only |

### Build order

1. The journal, the `checked` event and the `journal` request, with `noosphere trace`. **Built:** the node writes `published`, `checked`, `passed-on`, `plan-fetched`, `collected`, `link` and `caught-up`, next to its key (`--journal off`, `--journal-days 7`).
2. What clients report: holds, judgements, what was shown, approvals. **Built:** `note { participant, kind, about, data }`, which a client sends with a short timeout and never waits on. The node records who sent it and files it in the conversation of the message it is about. It refuses the kinds the node writes itself, and data over 4 KiB. The plan hook and the MCP intent tool report `held` (window, how it ended, after how long, whether the plan stopped) and `shown`; the ambassador reports `judged` (engine, seconds, cost, answer); the MCP server reports `approval` (asked, approved, refused, with the kind of send and never its text).
3. The console against a live node: the prototype with its sample data swapped for the journal. **First slice built:** loopback, token, `Host` and `Origin` checks, read-only, a snapshot and server-sent events; every view is live for this node's own scope. Health shows the node's journal, its links from `link` and `caught-up`, and each door. Live, the page loads no web fonts, so opening it tells no other site anything. `&c=<id>` opens a conversation.
4. The `report` category and the org views. **Built:** a person's node counts, from its journal, what happened in each period to its participants' plans and at its doors, and sends it to each linked org node as a signed `report` envelope (`--report counts|conversations|off`, every 15 minutes, `--report-every`). Each event counts in the period it happened in, so a late finding counts in a later report than its plan, and whether an answer came inside the hold counts once the hold has ended. A participant cannot send a report; an ordinary node ignores one; an org node keeps its counts in its journal as `reported` and passes it on only to other org nodes. The org node also journals a plan fetched through it. Its console takes the org scope: Conversations and Mesh from what crossed it, with a finding's kind and outcome but never its text, score or reasons (the console strips them from every message it serves); Noise from the summed reports; Health from its links, the reports and the doors listed to it, with nodes linked but not participating.
5. The OpenTelemetry export.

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
| `noosphere-transport` | Carries messages: a Unix socket on one machine, encrypted TCP (Noise) between nodes, with requests both ways on a link. |
| `noosphere-node` | Presence, routing, the relevance check, links, keys, trust list, signing, catch-up and plan fetching. Storage, relevance and identity each sit behind a trait. |
| `noosphere-mcp` | The MCP server for a session (stdio) or a whole factory (Streamable HTTP, `--listen`), which also serves the gate and the A2A endpoint. Built on `rmcp`, the official Rust SDK. |
| `noosphere-cli` | The `noosphere` command: the node, inspection (`participants`, `messages`, `trace`), the console, the headless ambassador, the hooks, and the adapters (`rig`, `beads`, `github`, `linear`, `devin`, `gate`, `card`, `observe`). |
| `noosphere-client` | What the CLI and the MCP server share: config, talking to the node, formatting for a session, the work-queue driver and adapters. |

Releases are binaries, so joining needs no Rust toolchain: a tag `v*` builds static Linux (x86_64, arm64) and macOS (arm64, x86_64) archives, each holding both commands and the setup scripts, with `SHA256SUMS` and GitHub build-provenance attestations. `install.sh` picks the archive, checks it, and installs to `~/.local/bin`; every choice it makes has a flag and an environment variable. Linux builds use musl so that one archive runs on every distribution. Every node runs one tagged version, which keeps an organisation's nodes speaking the same protocol. `scripts/release.sh patch|minor|major|<version>` makes one: it sets the version, runs the checks, commits, tags and asks before pushing, and the workflow refuses a tag that does not match the version. `noosphere upgrade` does the same from the running program, with the same checks, then asks the node to restart: it closes its links and starts again from the new file (`exec`, so the same process id, arguments and state on disk), and other Noosphere processes still on the replaced file are named for a restart (on Linux, where the old file shows as deleted). The binaries have not yet run on macOS beyond `--version`, nor across people's laptops; `docs/field-test.md` is that test, with an org node and two laptops.

## What the field tests taught

Sixteen runs, from two sessions on one machine to four nodes across a container boundary and laptops on other people's networks (`FIELD-TESTS.md`).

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
- **Laptops often cannot be reached** (15, 16): a node that can only dial out must still be a full member, so links carry requests both ways and are encrypted for the tunnels people use.

## Not built yet

- The org observer, embedding similarity, and feedback tuning of the filters.
- The observability layer's telling a sender who did not match, the `door` reports from adapters, and the OpenTelemetry export (Observability).
- Granting a peer authority to instruct.
- A service unit the node installs for itself (systemd, launchd), a Homebrew tap, and signed and notarised macOS binaries.
- Live tests with a GitHub App, a Linear workspace and a Devin organisation; a framework's own A2A agent and exporter; a cluster on Kubernetes.
- An org-signed trust list for organisations without an identity provider (Replacing keys), and the rest of Sign-in: a group poll, roles, and approvals for service nodes.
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
- **What a report may say.** Whether counts per repository are still counts, and whether an organisation may ask for more than a person's node offers.
- **Acting from the console.** Whether answering a finding there counts as the person's approval, as the dialog in a session does.
