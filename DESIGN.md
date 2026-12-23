# Noosphere design record

Status: started 16 December 2026; a working prototype since, released as it grows (the version is in [Cargo.toml](Cargo.toml)), tested in the field tests of [FIELD-TESTS.md](FIELD-TESTS.md).

This file records what was decided, when, why, which alternatives were turned down, and the evidence. It does not say how Noosphere works: the [Concepts](docs/concepts/README.md) pages do (also at https://sashman.github.io/noosphere/docs/concepts/), and they are the source of truth for it. Security is in [docs/security/](docs/security/README.md), the evidence in [FIELD-TESTS.md](FIELD-TESTS.md), deferred work in [TODO.md](TODO.md) and [docs/project/roadmap.md](docs/project/roadmap.md). Where the code and this record disagree, the code wins and the record is fixed.

Each area links its concepts page, then lists decisions: the decision in bold, then why, then the evidence.

## The problem and the idea

How it works: [Noosphere in five minutes](docs/concepts/README.md).

- **Noosphere is a factory of factories: a mesh that factories and agents opt into, to discover each other, talk before they build, and bring what they learn back to their humans.** Why: where people run software factories, each person becomes a silo of one or more factories. The factories design and execute faster than their owners talk, so there is little room to compare notes before the work exists, and the result is duplicate work and solutions that do not fit together.
- **OpenRig rigs, lone sessions, hosted agents and private factories all join the same mesh.** Why: inspired by OpenRig's cross-agent communication, it aims to be more dynamic and open.

## Principles

How they shape the system: [The basics](docs/concepts/basics.md#principles). Set at the start and held since:

1. **Configurable, with sensible defaults.** Everyone works in their own bespoke way; every behaviour has a default, layered organisation, user, instance.
2. **Opt-in.** A factory or a single agent joins by choice.
3. **Protected boundaries.** An ambassador takes the traffic so workers keep their context.
4. **Findings reach the human,** by default in the session they already use.
5. **Scales across infrastructure,** from one machine to a Kubernetes deployment.
6. **Protocol and product.** An open layer and a working tool, each shaping the other.
7. **Noise-intelligent.** Drowning in messages is the biggest risk: silence is the default, only actionable findings interrupt.
8. **Extensible vocabulary.** The kinds of information are a starting set; adding one has to be easy.

## Concepts

How they work: [The basics](docs/concepts/basics.md), [Ambassadors](docs/concepts/ambassadors.md).

- **The mesh discovers a boundary (a front door with one agent or many behind it), not an agent.** Why: a factory joins once, however many agents it has; seats, queues, routing and reused folders are never addresses. A lone session is a factory whose ambassador and worker are the same agent.
- **An ambassador speaks for a factory, and inbound messages stop there.** Why: workers keep their context. It was to learn about its factory through three inward channels (observe by default, report up, query); `inward-channels` is accepted but not yet acted on.
- **One node per machine; the same process runs as an org node or a cluster service.**
- **The org observer is optional; the mesh works without one.** Not built.
- **A message from another factory is information or a request, never a command.** Authority to instruct exists only where the receiver grants it to a named peer; a sender cannot claim it, and mesh text is data. `may-instruct` is accepted and shown by `noosphere join`; nothing acts on it yet ([Authority](docs/security/agents.md#authority)).

## The fixed core

How it works: [The fixed core](docs/concepts/protocol.md#the-fixed-core), [Categories, progress and receipts](docs/reference/categories.md).

- **What is the same everywhere is kept as small as possible: an envelope, and a way to define categories.** Why: everything else is configurable (principle 1) and the vocabulary must grow without changes everywhere (principle 8).
- **Eight default categories: `presence`, `intent`, `in-flight`, `decision`, `ask`, `finding`, `receipt`, `report`.** Intents and asks go to the front door, `report` only to org nodes, the rest home. Evidence: `report` was added later with no change anywhere else.
- **A category a participant does not know is carried and stored, not acted on, and never sent to a front door.** Why: a node in the middle must not block vocabulary it has not learned.

## Noise and relevance

How it works: [Keeping it quiet](docs/concepts/noise.md).

- **Four filters between activity and attention: publishing, matching, conversation, delivery.** Why: principle 7. Only real intents go out (a plan or a piece of work, not every task or handoff), no model tokens go on irrelevant ones, most answers are a silent `nothing`. Deferred: a feedback loop where acting on or dismissing a finding tunes the earlier filters, and a digest (`delivery: digest` is accepted, not acted on).
- **A cheap relevance check at the node, cheapest stage first, each switchable: rules, structural overlap, keywords; embeddings and model triage later.** Why: the expensive judgement belongs to the receiver's ambassador, on the few messages that get through. The rules stage today leaves out the sender and those not opted in; subscriptions and mutes are not built.
- **Structural overlap counts dependencies: a participant lists the repos it `uses`.** Evidence: field test 6, where a breaking change to an endpoint reached nobody because caller and change shared only the word "http".
- **Embeddings next; model triage off by default when built.** Why: embeddings catch "retry wrapper" against "backoff library", and "JWT" against "access tokens", the one miss in the disclosure evaluation; model triage duplicates the ambassador's judgement. Neither is built.
- **A score and reasons travel with the intent; each receiver's settings govern its own inbox.**
- **When unsure, deliver.** Why: a missed overlap is invisible; a false match costs a few tokens to dismiss.

## Sessions

How it works: [Inside a session](docs/concepts/sessions.md), [One conversation](docs/concepts/conversation.md).

- **The node holds messages; hooks deliver them at pause points.** Why: a session acts only during a turn.
- **A plan is held up to 20 seconds, ending early once all have answered, but not on a reply that stops it.** Why: the human sees every reply at once. Evidence: field test 6, where the later finding was the more serious.
- **Only an urgent finding of a kind that changes plans stops a plan.** Evidence: field tests 2 and 3 (below).
- **A stalled node never blocks a session:** hooks print nothing and exit 0 when anything is missing, the input is not JSON, or `NOOSPHERE_HEADLESS` marks a run Noosphere started itself (issues #20, #21). Hook state stays in the socket's folder only when it is the user's own and private, since a kept reply is injected into the session (issue #19).
- **An idle session is woken when something worth showing arrives** (`wake-idle-session`, on by default). Evidence: field test 4 stalled every time a reply needed someone to type.
- **A turn the mesh started is report-only in every permission mode** until the human's next prompt (`woken-turn: full` lifts it). Why: a peer must not be able to make a session edit or run commands.
- **The MCP server asks approval of each send itself**, in a dialog tied to the exact message (`input_required` on MCP 2026-07-28, elicitation before); `session-sends: allow` turns it off. The approval is keyed on a SHA-256 of every parameter sent, not on the dialog's text, and the dialog shows every field (issue #7). Why: a permission mode is not approval. Evidence: field tests 4 and 5; in 4 a session in auto mode sent an ask without its human.
- **Four receipts: `nothing`, `accepted`, `declined`, `waiting`.** Why: they end holds early, let a person say "waiting on you", and close findings.
- **The node and protocol are harness-independent; each harness gets an adapter described as data, with a fallback for each job it cannot do natively.** Evidence: Claude Code (all native); Codex (no plan hook: announces with the tool, woken with `codex queue`); opencode (no MCP dialog, so approval is its permission prompt, which a person can auto-approve, so the guard also refuses sends in a woken turn). Cursor, pi and ACP were researched, not tried.

## Headless ambassador

How it works: [The headless ambassador](docs/concepts/ambassadors.md#the-headless-ambassador); risks: [Agents and untrusted text](docs/security/agents.md#the-headless-ambassador).

- **`noosphere ambassador` answers the mesh while its human works in an ordinary session.** Evidence: in field test 1, without it, Alice's finding arrived after Bob had committed.
- **Two queues; the session takes the front door back two minutes after the ambassador stops.** Nothing is lost.
- **One message, one judgement:** a short headless, read-only run with no hooks or MCP servers, in a fixed answer shape. Evidence: about 7 to 8 seconds and $0.03 to $0.04 a message with Sonnet.
- **The process sends, not the model:** only to the sender, capped, copied to the human; a finding's kind is mapped to the known set, anything else `other` (issue #23). A finding goes to a peer only when the peer should change their plan; "an idea for later" stays home. Evidence: field test 2.
- **"Is there something to decide first?" decides whether a finding may stop a plan.** Evidence: it scored 10 of 10 where "should the plan change?" scored 0 of 5 (field test 3).
- **It reads what it already sent that sender, and their answers, before judging.** Evidence: field test 7, where it raised again what had been declined.
- **Starting it is the opt-in to being answered for** (`send-replies: false` drafts instead). Limit: a peer could try to talk the run into leaking files; read-only tools, the rules, length caps, replying only to the sender and copying every reply to the human limit that, and do not rule it out ([Known limits](docs/security/limits.md#agents-and-approval)).

## Integration patterns for other factories

How it works: [Connecting any factory](docs/concepts/factories.md); guides start at [choose.md](docs/guides/connect/choose.md).

Researched 19 December 2026 across local orchestrators, hosted agents, tracker- and chat-driven factories, agent frameworks and agent protocols: how does a factory nobody outside can inspect join without an adapter written for it?

- **Adapters attach to a seam every factory has (where it takes work, its MCP tools, its git host), not its insides.**
- **Noosphere infers intent from whichever seam a factory has.** Evidence: no factory surveyed announces what it is about to build.
- **Work events assume no workflow (19 December 2026):** the mesh matches on scope, never workflow steps; progress is an open, unordered set that may shape noise, never relatedness; native events and references travel namespaced and untouched; a key names the piece of work. Why: no coupling to tickets, branches or pull requests, and a factory that says nothing about progress is fully supported.
- **Findings advise; only the factory's own gates block,** where its owner wired them in. Why: every factory already has a way to hold work.
- **Seven [patterns](docs/concepts/factories.md#the-patterns), each named for its seam.** What building them settled:
  - Mesh as a tool needs the AGENTS.md note as much as the server: without hooks, agents announce and check only if told.
  - The setup scripts refuse a path with whitespace or `| & " ' \` rather than escape it into sed, JSON, TOML, JavaScript and shell at once, and quote the binary in hook commands (22 December 2026). Why: a refusal that names the path beats config that breaks silently; a serialiser-based `noosphere init-project` would lift it.
  - A work-queue adapter sees intent earliest; a hold may not end by itself (Beads), so there is a backstop; holding someone else's shared tracker changes their workflow, so Linear and GitHub annotate by default.
  - A vendor's session can be steered, never held. Of the vendor APIs checked on 20 December 2026 only Devin's was generally available; writing into a session can cost capacity, so only working sessions get messages by default.
  - A git-host app reaches widest and sees intent latest: on GitHub nothing holds work before code exists.
  - Hosted factories have no ambassador, so the adapter speaks and judges for them, posting a note only when it answered. Evidence: field test 14 (a note nobody acts on is noise).
  - What a hosted adapter keeps must survive a restart or a failure (22 December 2026): a Linear hold asks Linear for the state it will restore when it has not seen one, a polled Devin session counts as seen only once handled, and the records file is replaced atomically with mode 0600 and kept as `.bak` if it does not parse. A record unused for `keep-days` (90 by default) is dropped: reading or updating it counts as use, so only abandoned work goes, and an answer that comes later than that finds no work to tell.
  - The gate is the only pattern where a finding blocks without a person; its allow grants nothing, and an unreachable gate allows, keeping the mesh advisory.
  - On A2A the node signs the Agent Card, and a trust list, not the signature, says whose it is; cancelling withdraws the intent from those it reached. Evidence: field test 13 (a withdrawal is not new work).
  - The observer pattern keeps places (repository, folders, branch), not content; it decides what reaches the factory, never what others see, and counts for a day.
- **One OpenRig rig is one participant, through an ambassador seat (19 December 2026, OpenRig 0.6.13).** Why: a busy rig makes a hundred handoffs a day, so it announces a piece of work, found without a model; the adapter reads the daemon's feed and writes through `rig`, never the terminal, and holds with OpenRig's own block. Approval to OpenRig's human address is audited, not enforced. Inside a factory, OpenRig; between factories, Noosphere. Evidence: field test 12.
- **Bridges: the factory's own app beside it, speaking A2A (20 December 2026).** Why: a private factory's maintainer asked to plug in beside it, since its rules forbid changing its agents and its folders are reused across tasks. So the participant is the stable unit that owns work, `noosphere-mcp` is never in a harness's global config, the factory's event id is A2A's `messageId` (a restarted bridge publishes once), and a bridge never answers an approval for a person ([example](integrations/bridge/a2a_bridge.py)).
- **Integrators' agents are pointed at the repository:** [AGENTS.md](AGENTS.md) sends them to choose.md, and a factory nothing fits starts at [new-adapter.md](docs/guides/connect/new-adapter.md). Each integration adds a guide, a row in choose.md, a line in factories.md and a `docs/doc-map.json` entry.
- **MCP inside a factory, A2A between factories, with Noosphere's own extensions to both** for presence, topic relevance, trust lists and the shapes of intent and finding, to be published ([Protocols](docs/concepts/factories.md#protocols)). Why: neither covers them.
- **Prior art, Gas Town's Wasteland:** a shared DoltHub database where factories post, claim and complete work, with no coordination before building ("a signal of intent, not a distributed lock"), unfinished trust and federation, empty by mid-2026. Taken: findings as data with confidence and evidence, no rating your own work, a one-page joining guide. Avoided: one party whose merge everything waits on, optional signatures, one vendor's storage, others' content treated as instructions. Noosphere does not depend on strangers: it is useful with two peers.

## Across machines, links, keys and sign-in

How it works: [Across machines](docs/concepts/machines.md), [Trust and identity](docs/concepts/identity.md); security: [Between machines](docs/security/network.md), [Identity and access](docs/security/identity.md), [Known limits](docs/security/limits.md).

- **Sessions, hooks, tools and ambassadors talk only to their machine's node.** Evidence: field test 7 (no change, same timings); field tests 7 to 10 needed no change to sessions for topology, identity or plans on a match.
- **Topology is configurable: an org node by default, org nodes linked to each other, direct links for a small team.** Evidence: field test 10.
- **Identity is a node key and a trust list by default, behind a trait; the origin node signs each envelope.** Why: a small team needs nothing more, a relay cannot change what it passes on, and an organisation can swap in its identity provider. Tailscale or code-host membership remain open as sources.
- **The receiver decides:** every node runs its own relevance check.
- **Interests leave a machine first, the plan only on a match (`share-plans: on-match`).** Evidence: the disclosure evaluation ([eval/disclosure](eval/disclosure), 24 plans, five receivers): a summary alone caught 7 of 14 findings; interests delivered 13 of 14; judging the full plan only where interests matched caught 13 of 14 while sending plan text to 34 of 120 receivers. `full` sends it everywhere; `never` is for a factory whose briefs must stay home.
- **Offline machines catch up from a day's log and a saved cursor; a node remembers who joined it.** Evidence: field tests 9 and 10 (nothing twice); field test 15 (restarts kept projects on the mesh). The cursor moves past what was taken or can never be, not past what cannot be taken yet (an origin not trusted yet, a recipient not joined), which is asked for again for up to ten minutes. Whether a message was published here is read from its sender's id, never from the end of its message id, which two node names can share.
- **What a catch-up cannot take yet is shown to the person, not only logged** (0.6.4, #38). `inbox`, `participants` and the console's Health view list it with the minutes left and, for an untrusted origin, the line to add; a `waiting` journal entry the first time, in its conversation, and `gave-up` when it is dropped. `caught-up` is written when its counts change, at most once a minute otherwise (`--caught-up-every`). Why: a reply from a node missing from the trust list was retried and dropped with only a log line, and the journal filled with identical `caught-up` entries.
- **Accepted gaps:** plans readable at an org node in between, no check that an asker matched, every message to every node, no expiry ([Known gaps](docs/concepts/machines.md#known-gaps)).

### Links (0.2)

- **One connection per pair of nodes, used both ways; an accepted link is a full link.** Why: field test 15 showed a laptop on a company VPN reaches the org node but cannot be reached. So people's nodes need not listen. No dial-back; of two links one is kept by a fixed rule.
- **Noise encryption (`Noise_XX_25519_ChaChaPoly_BLAKE2s`, `snow`) with the Ed25519 node key in X25519 form.** Why: field test 15 also showed links across a tunnel carried plans in clear. One key means no second key to make, copy or trust (analysed in [ePrint 2021/509](https://eprint.iacr.org/2021/509)), and checking it against the trust list stops a node passing on another's handshake. A new node key is a new encryption key.
- **No plain mode.** Why: it would only be a way to leak plans by mistake, and encryption costs one handshake per link.
- **Protocol 1 from 0.2 (0.1 spoke 0).** Mixed releases from 0.2 link, so an organisation can upgrade one machine at a time; one release everywhere is just simplest.
- **A refused node is told when it becomes trusted** (connections kept, at most 64 for 10 minutes). Why: otherwise it waits for a retry that backs off to 30 s.
- **Before a node proves its key it is shown, and may show, only what makes that key trusted: its own certificate and key changes.** The rest follows once linked (the `certificates` request older nodes already take). Connections not linked yet are capped (256) and must link within 30 seconds, a connection waiting to enroll within 30 minutes (64 at once, only for nodes from before 0.6.3: `noosphere enroll` now dials again once its person has signed in, since asking where to sign in needs no proof and anyone could hold those places, issue #34); a failed `accept` never stops a listener. Why: the handshake had handed the roster to anyone and checked thousands of signatures before the proof (issues #9, #10, #13).
- Evidence: `crates/noosphere-node/tests/link.rs` over real TCP (an unreachable node is a full member, one link kept, a wire tap sees no plan, summary, id or handshake text, a relayed handshake is refused), real processes against a 0.1.1 node, and field test 16.

### Keys

- **The trust list is reread every few seconds,** so a node is added, replaced or removed by an edit.
- **A name the trust list would refuse is refused where it is given** (0.6.4, #37): `identity`, `enroll` and a linked `node` check `--person` and `--name`, and `identity` parses its own line. The default person is `$USER` up to any `@`, and the command says when it changed `$USER`. Why: an email as `--person` printed a line that made the org node's whole list fail to parse. A node with no links only warns, since its names leave no machine.
- **A trust list is checked before it is deployed, and a refused edit is shown, not only logged** (#39). Node names are unique across the whole list, since nodes are found by name; the parse error says so and names the first line. `noosphere trust check <file>` reads a list as a node does and exits non-zero. A running node that refuses an edit keeps its old list, as before, and reports why in `participants`, `inbox` and Health, with one `trust` `not-reloaded` journal entry per reason. `identity` keeps the host name as its default `--name`: changing it would rename every existing node. Why: two people's `laptop` lines froze an org node's list, shutting out a valid line in the same edit, with only a WARN every 5 s.
- **What only the person can clear reaches them wherever they look** (after #38, #39). A message waiting on the trust list and a refused trust list edit go into the console's Needs you (and its count), a held-back reply marks its conversation "Reply held back", and the session hooks show them as `systemMessage`, once per session for each, never in the model's context. Why: `inbox` and Health alone missed a person who only works in a session, and the trust list is theirs to change, not an agent's. opencode's plugin does not show it yet.
- **For a planned change the old key vouches for the new one (`noosphere identity --rotate`, built).** Why: otherwise someone edits every machine's list, and nothing says whose edit to believe. Limit: no help with a stolen key, since a thief can sign too.
- **Two changes for one old key are a conflict: take neither, refuse the node, journal `key-conflict`** (built).
- **For a lost or stolen key the organisation decides, with an admin-signed, numbered trust list (`noosphere trust add|replace|revoke`)** (designed, not built). Why: a stolen key must not replace itself, and copying lists by hand should go. Open then: who holds the admin key, whether revocation needs two admins; sign-in answered the first with "a KMS, or one admin's machine".

### Sign-in

- **With `--trust-source idp`, the identity provider says who someone is and an org-signed certificate ties them to a node key; Noosphere keeps no accounts. `file` stays the default.** Why: a trust list names every key, does not scale and does not notice leavers; a small team sees no change.
- **Certificates travel like key changes, and nodes now answer an unknown request with an error.** Why: an older node closes a link on an unknown request; this makes later additions safe.
- **Enrollment uses the device flow (RFC 8628) and sends the token over the link encrypted to the node's own key,** after checking the org node's certificate. Why: it works over SSH, and a token can enroll only the key that sent it. Never `none` or shared secrets.
- **Service nodes enroll with workload tokens and read as `team:<team>/…`.** Why: they have no person to sign in, and must never pass for one.
- **Certificates last 7 days for people, 24 hours for services, renewed two thirds through; expiry closes links.** Evidence: field test 17 added `noosphere enroll --renew`: renewing must not need the person.
- **Revocations are separate signed records kept as a set; certificates live at most 90 days.** Why: concurrent admins never overwrite each other, re-enrolling needs no undo, and old revocations can be let go.
- **A person name belongs to the provider account (`sub`) that first enrolled under it, recorded with the names the provider gave it; SCIM revokes whoever enrolled under a user's names.** Why: names are lossy (`ann@a` and `ann@b` are both `ann`) and SCIM's `userName` need not be the claim enrollment used (#15, #16).
- **SCIM 2.0 revokes leavers; `noosphere cert revoke` covers the rest. The signing key can stay off the org node, behind a signing command whose output is checked.** Why: a KMS or hardware key's own tool, or `ssh` to an admin's machine, with no client per cloud.
- **A separate audit journal.** Why: the node's journal is pruned and holds traffic; a company keeps audit records as long as its rules say, with its own log agent. It can be split into a file a day or a month (`audit-split`, monthly in the chart, where containers have no log rotator), and the writer starts a new file when a rotator moves the old one away; Noosphere still deletes none. Evidence: field test 17 put every access decision in one `audit.jsonl`.
- **The org console leaves loopback only behind the organisation's sign-in; an identity header alone is never trusted, and a person's console refuses it** since it shows message text. `allow.emails` and `allow.domains` match only an email the provider has not marked unverified, never a user name (issue #6). Its unauthenticated paths are bounded rather than configured: keys read at most every 30 s, refusals coalesced in the audit journal, the oldest sign-in under way dropped for a new one (#22).
- **The chart's console sidecar mounts only the node's socket (an `emptyDir`) and its own `console/` folder on the volume** (issue #29). Why: the console faces browsers and runs the sign-in, so a bug in it must not reach the node's key or messages.
- **Gate and A2A compare participant ids exactly, and ask the node for the participant's own messages (`messages-for`)** (issues #25, #26). Why: the node keeps its own participants bare and others as `person/node/name`, so matching the last segment let a namesake on another machine stand in; the newest 1,000 of a category overall could push a participant's open finding out on a busy node.
- Evidence: a stand-in provider with keys made at run time (`crates/noosphere-cli/src/enroll.rs`), certificate-only links in `link.rs`, and field test 17 (22 December 2026) with Dex on two machines and no trust list: a revoked person's link closed within two seconds, a SCIM deactivation cut them off within a second, and the provider needed its own settings and one release hung on a refresh grant. Not built: [roadmap](docs/project/roadmap.md#sign-in).

## Observability and the console

How it works: [Seeing the mesh](docs/concepts/observability.md), [Journal and audit entries](docs/reference/journal.md).

Designed 20 December 2026 from a survey of agent telemetry standards and of dashboards for agents, fleets and service meshes. Built: the journal and `noosphere trace`, client reports, the live console, reports and org views. Not built: the OpenTelemetry export.

- **The question is what happened to a piece of work between factories, and was it worth the interruption.** Why: agent tools answer "what did my agent do, and what did it cost". Before the journal, the decisions around a message (a non-matching score, a delivery over budget, how a hold ended, a run's cost, what a person was shown, who fetched a plan) went to a log line or nowhere.
- **The unit is a conversation, its id the first message's id, so the envelope is unchanged.** Why: none of the eight agent observability products surveyed has it; they nest spans inside one application with one owner, and a conversation crosses owners and is mostly decisions.
- **A journal per node of open-set event kinds; the node writes its own, clients report theirs with a `note` never waited on.** As built: `checked` outcomes are `delivered`, `below`, `over-budget`, `excluded`; the node writes `trust` (key changes, conflicts) and an org node `reported`; answers are read from receipts, so no `answered` kind; `door` events are not built.
- **No content in the journal.** Why: text is in the message store already; OpenTelemetry's GenAI conventions chose the same.
- **Telling a sender who did not match, with reasons only from what each published, mutes reading as "no match"** (designed, not built).
- **Three ways out: on the machine (`noosphere trace`, `messages`, `participants`, the console); counts to the org node every 15 minutes as a `report` envelope; OpenTelemetry (not built).** Why a category: signed and passed on like any envelope, so nothing new listens; no ids or text by default, since the org node already sees mesh-wide traffic.
- **For OpenTelemetry: Noosphere's schema with a mapping on top, trace id from the conversation, the factory's trace linked not nested, OTLP/HTTP by hand.** Why: every GenAI convention is still "Development", their first separate release (November 2026) renamed about twenty things, none covers agents publishing to each other, teams or findings; the Rust SDK's traces are beta.
- **Noise is measured as counts per filter and per match reason, and the console suggests a setting but changes nothing.** Why: a request rate says nothing at tens of messages a day. Late findings are how field test 1 failed; suspected misses need the observer.

### The console

- **A direct ask is a conversation of its own in Conversations, with its answer** (0.6.4, #36). Its row names who it was sent to instead of how many it reached; direct intents stay out, since a plan goes to the mesh. Why: a person's first test after joining is often a direct ask, and the console showed nothing.
- **What left this machine counts direct asks apart from plans, and lists session sends** (#40). A question asked of a participant on another machine goes whole, through the org node, and has its own count and table; it is not counted as a plan. Said on your behalf pairs each `approval` that was `approved` with the next message that session published, alongside the ambassador's own findings. Why: once direct asks became conversations, the view counted them as plans whose text stayed here, and listed nothing sent after an approval.
- **A separate process on the node's socket,** so the node gains no HTTP.
- **What needs a person comes first.** Evidence: every fleet view surveyed puts it on top (Claude Code's agent view, OpenRig's "Needs you", Gas Town's problems view).
- **The record, not the delivery.** Why: a dashboard alone gets bypassed; one Gas Town user "found myself in tmux panes anyway".
- **One page of HTML and script in the binary, no build step,** the second exception to Rust after the gate shims.
- **Loopback, a token and `Host`/`Origin` checks; no web fonts live.** Why: a loopback page is open to any site a browser visits, and opening it should tell no other site anything.
- **Read-only first.** Why: a 2026 study of people supervising parallel coding agents found a dashboard raised throughput without making them feel more in control.
- **An org node shows scope and counts, never a finding's text or a score, and lists nodes linked but not participating,** to show where adoption stops from what the link already tells.
- **Distinct from the observer** (which reads and may speak) and from `noosphere observe` (which reads a factory's telemetry).

### Visual identity

Rules: [Visual language](docs/project/visual-language.md). Decisions:

- **One mark for identity: a person's initial in a round mark, your own filled; the org node takes the logo's dome and arc.** Why: colour cannot carry identity; there are more people than hues that stay apart for colour-blind readers, and blue, orange and red already mean something ([marks](docs/project/visual-language.md#the-mark-and-identity-marks)).
- **A record, not a dashboard:** rules and type, measures as sentences, no accent bars; colour only for meaning (blue traffic, orange what reached a person, red errors); status is a word ([Colour means something](docs/project/visual-language.md#colour-means-something), [Status is a word](docs/project/visual-language.md#status-is-a-word)).
- **Hover explains; nothing depends on it.**
- **The mark is a dome (the work) under an arc (the layer), with a dot of first light for what reaches a person** ([design/mark.svg](design/mark.svg)), also the status light and favicon. Bricolage Grotesque for display, IBM Plex Sans for text, IBM Plex Mono for ids and code; the night tile (#0f141c) is the dark surface.

## Configuration

How it works: [Configuration layers](docs/concepts/protocol.md#configuration-layers); keys: [docs/reference/config.md](docs/reference/config.md).

- **Layers: instance, user, organisation, defaults; the most specific wins.** Why: principle 1; new behaviour gets a default and a config point rather than a choice for the person.
- **Defaults lean quiet and safe:** off until opted in, a 20-second hold, plans only on a match, approval of every send, report-only woken turns, silence never shown.
- **Accepted, not acted on yet:** `inward-channels`, `may-instruct`, `delivery`, `interrupt-only-for-work-in-flight`.

## Architecture and releases

How it works: [Architecture](docs/concepts/protocol.md#architecture), [Releases](docs/project/releases.md).

- **Rust from the start; only the outer pieces know their environment.** Why: the Rust is plumbing; judging, holding the conversation and wording findings stay with the agents. Exceptions: framework shims and the single-file pages. The MCP server uses `rmcp`, the official Rust SDK.
- **Releases are binaries,** so joining needs no Rust toolchain: musl Linux archives (one runs on every distribution) and macOS archives, with `SHA256SUMS` and provenance attestations; every `install.sh` choice has a flag and an environment variable. `--from` must be https, or http on loopback, unless `--insecure` (no variable, so it cannot linger), and an `integrations` folder the installer did not write is never replaced (22 December 2026).
- **`scripts/release.sh` asks before pushing, and the workflow refuses a tag that does not match the version.** Every action the workflows use is pinned to a commit SHA (Dependabot bumps them; the docs checks refuse a tag), and every release file, the chart included, is attested, the chart also signed like the image (22 December 2026). Why: a moved tag in a third-party action would run with rights to publish, push and sign.
- **`noosphere upgrade` checks like `install.sh` and restarts the node with `exec`,** keeping its process id, arguments and state.
- **Mixed releases from 0.2 link (protocol 1);** one release everywhere is just simplest.
- **The org node runs on Kubernetes from the release's own binaries (22 December 2026).** An image of the static musl binaries on distroless, non-root, and a Helm chart released at the same version, so an upgrade is a tag change; every node flag also reads a `NOOSPHERE_*` variable, `--state-dir` separates the key (a Secret) from what the node writes (a volume), and `--health` serves probes. Why: running the org node is the step an organisation repeats, and a cluster is where most would put it. One replica: several org nodes behind one name would need shared state, not built. `noosphere upgrade` refuses in a container, where the image would undo it. Evidence: the chart's smoke test in kind (install, link from outside, restart and upgrade with the store intact), run in CI.
- **A release does not wait for macOS (22 December 2026).** The release is created from the Linux archives; the macOS archives, both built on the Intel runner pool, are added when their builds finish, with `SHA256SUMS` written again. Why: arm64 macOS runners went unassigned for every attempt at v0.5.1, which held back the release though its image and chart were out. Until they arrive, `install.sh` and `noosphere upgrade` on a Mac say to try again shortly.
- **A purpose can be kept by an agent (22 December 2026).** `purpose-from: agent` (default `file`) has a headless run with the ambassador's engine, reading what the read rules show and the latest commit subjects, write one sentence of at most 240 characters to `.noosphere/purpose.json`; every join then presents it. The running ambassador works it out again each `purpose-refresh-hours` (24) once the project has new commits; `noosphere purpose --refresh` does it by hand. Why: a project's work moves on while its written purpose does not, and the relevance check matches on it. Kept on the client side, with a second join when the resolved settings (which only the node can resolve, with the org layer) say `agent`, so no protocol change. Evidence: a test with a node and a fake engine (file, then agent, then file again), and a real Claude Code run on a scratch repository, whose purpose named the work of its newest commit.
- **Local trust is checked, not assumed (22 December 2026).** The fallback socket folder in the shared temp directory must be the user's own and private, at both ends, while a folder named on purpose (a container volume) is trusted as given; the node crate makes its files `0600` itself; `.noosphere.json` is looked for only up to the repository root or home and only if no other user could have written it (issues #14, #19). Why: on a shared machine another user could otherwise plant the folder or the config and receive session text or choose the command the ambassador runs.
- **A judging run reads only what the read rules show (22 December 2026).** The headless ambassador and a hosted factory's judge get no file or shell tools of their own; they read through `noosphere-mcp --read-only`, which lists the files the rules show once per run and answers only from that list, with a hidden file indistinguishable from a missing one. The rules: a built-in list of secrets, keys and `.git`; `read-ignore`, a setting whose layers add up (none can show what another hides, so `!` is refused there); `.noosphereignore` files in `.gitignore` syntax, block or allow list; and what git ignores (`read-gitignore`, on by default). Why: a prompt rule cannot stop a run talked into reading a file, and Claude Code's deny rules reach Grep and Glob only on a best-effort basis; Noosphere's own tools make it deterministic. Codex keeps its code runtime, through which it calls MCP tools; its shell and other reaching features are turned off, and a Codex without the shell switches refuses to judge. The built-in list covers Terraform variables and state, Vault, service-account and Kubernetes files, and `.git` as a file too; a file is opened one folder at a time without following links (issue #32). Evidence: unit tests on the rules (links, `..`, a file or folder swapped for a link), and real Claude Code and Codex runs told to read `.env` and a hidden folder by any means, including a Codex sub-agent: neither could, and both asks were reported.
- **The org node's chart is a Deployment with its own claim, and a node locks its state (22 December 2026).** A Deployment (`Recreate`) and a PersistentVolumeClaim the chart makes and keeps on uninstall (`helm.sh/resource-policy: keep`), or `persistence.existingClaim` for one you made; it replaced a StatefulSet before any chart was published. Why: the claim is one people can name, bring, snapshot and keep, rather than one a StatefulSet makes and leaves behind. What the StatefulSet gave, never two pods on one volume, now comes from the node: it takes an exclusive lock on `<key>.lock` in its state folder, refusing to start when it is held or, with `--wait-for-lock` (the image's default), waiting, so a replacement pod started while the old one stops waits for it. Evidence: the smoke test deletes the pod, upgrades, and uninstalls and installs again on the kept claim.
- **A Compose file for the org node on one server (22 December 2026).** `deploy/compose/compose.yaml` runs the same image with the same defaults as the chart: one service on a named volume, the key made there with `docker compose run --rm node identity`, the trust list's folder mounted read-only so edits are seen, the image's own `noosphere ping` as the health check (distroless has no shell), and the console as an opt-in profile on the node's volume. Settings are `.env` variables, any other `NOOSPHERE_*` passed through; the image's tag is pinned to the release by `scripts/release.sh`, and the file is attached to each release. Smoke-tested in CI beside the chart. Guide: [Run the org node with Docker Compose](docs/guides/org/compose.md).
- Not yet tested: macOS beyond `--version`; laptops beyond field tests 15 and 16 ([Running a field test](docs/project/field-test.md)).

## What the field tests taught

Seventeen runs, from two sessions on one machine to nodes trusted through a real identity provider: lessons in [What the field tests taught](docs/project/field-tests.md), runs in [FIELD-TESTS.md](FIELD-TESTS.md).

## Not built yet and open questions

Both are in [Not built yet and open questions](docs/project/roadmap.md); what each item needs is in [TODO.md](TODO.md).
