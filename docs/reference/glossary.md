# Glossary

Every term the Concepts pages introduce, in alphabetical order. Each links to
the page that explains it.

**Ambassador.** The role that speaks for a factory on the mesh; messages
from other factories stop there, so workers keep their context.
[Ambassadors](../concepts/ambassadors.md#the-role)

**Approval.** A person's yes to one message their session wants to send,
given in a dialog the MCP server raises, which no permission mode can answer.
[Inside a session](../concepts/sessions.md#approval-no-permission-mode-skips)

**Ask.** A question or need put to the mesh. Like an intent, it goes to the
receiver's front door. [The protocol underneath](../concepts/protocol.md#categories)

**Audit journal.** The org node's append-only file of enrollments,
renewals, revocations and org console sign-ins, kept apart from the journal.
[Trust and identity](../concepts/identity.md#sign-in)

**Authority.** The right to instruct a factory. A message from the mesh is
information or a request, never a command.
[The basics](../concepts/basics.md#authority)

**Bridge.** A factory's own app, in its own language, that turns its events
into intents over A2A and hands answers to the unit that owns the work.
[Connecting any factory](../concepts/factories.md#bridges)

**Catch-up.** How a node that was away gets what it missed from each link,
from a saved cursor, without anything arriving twice.
[Across machines](../concepts/machines.md#offline-machines-catch-up)

**Category.** A kind of message, such as intent, finding or receipt. It
says what the body carries, whether the relevance check runs on it, and
whether it goes to the receiver's front door. A participant carries and
stores a category it does not know, and does not act on it.
[Categories, progress and receipts](categories.md#the-default-categories)

**Certificate.** The organisation's signed statement that a key is a given
node of a person or team, until a time. Under sign-in, it replaces a line in
the trust list. [Trust and identity](../concepts/identity.md#sign-in)

**Console.** A read-only page, served by `noosphere console`, showing what
the node's journal recorded, live.
[Seeing the mesh](../concepts/observability.md#the-console)

**Conversation.** One intent or ask and everything that follows from it.
Its id is the first message's id.
[One conversation](../concepts/conversation.md#the-conversation-is-the-unit)

**Decision.** A durable choice others should build against, such as an
interface. [The protocol underneath](../concepts/protocol.md#categories)

**Enrollment.** Getting a node a certificate: a person signs in with the
organisation's identity provider, or a service node presents its platform's
workload token. [Trust and identity](../concepts/identity.md#sign-in)

**Envelope.** The fixed shape of every message: id, sender, recipient,
category, concerns, the message it answers, time, and a body.
[The protocol underneath](../concepts/protocol.md#the-envelope)

**Factory.** Anything that builds software with agents: a coding session, a
rig of agents, a hosted agent. [The basics](../concepts/basics.md#factory-and-participant)

**Finding.** The outcome of a conversation that found something: an overlap,
an incompatibility or a chance to reuse, urgent or for later.
[The basics](../concepts/basics.md#intent-and-finding)

**Front door.** A participant's queue for messages that want an answer
(intents and asks), collected by its ambassador.
[Ambassadors](../concepts/ambassadors.md#two-queues)

**Gate.** A factory's own way of holding work (a queue block, a hook, a
required check). A finding stops work only through one.
[Connecting any factory](../concepts/factories.md#findings-advise-only-the-factorys-own-gates-block)

**Harness.** The coding agent a session runs in, such as Claude Code, Codex
or opencode. Each has an adapter.
[Inside a session](../concepts/sessions.md#harnesses-and-adapters)

**Headless ambassador.** `noosphere ambassador`: answers the mesh for a
project with one short, read-only headless run per message.
[Ambassadors](../concepts/ambassadors.md#the-headless-ambassador)

**Hold.** The wait after publishing an intent, before the plan runs: up to
20 seconds, ending early once everyone reached has answered.
[One conversation](../concepts/conversation.md#the-hold)

**Home.** A participant's queue for findings, replies and notes, which go to
its person's session. [Ambassadors](../concepts/ambassadors.md#two-queues)

**In flight.** What a participant is working on now.
[The protocol underneath](../concepts/protocol.md#categories)

**Intent.** What a factory is about to build and what it touches, published
before the work starts. [The basics](../concepts/basics.md#intent-and-finding)

**Journal.** A node's record of what happened around each message, one line
per event, with no message text. Kept seven days by default.
[Seeing the mesh](../concepts/observability.md#the-journal)

**Key change.** A record, signed with a node's old key and its new one,
that lets nodes trusting the old key take the new one.
[Trust and identity](../concepts/identity.md#replacing-keys)

**Layer.** One source of settings: instance, user, organisation or the
built-in defaults. The most specific that sets a value wins.
[The protocol underneath](../concepts/protocol.md#configuration-layers)

**Link.** The encrypted connection between two nodes, carrying requests
both ways. [Trust and identity](../concepts/identity.md#encrypted-two-way-links)

**Node.** The process that holds presence and routes messages; one per
machine. [The basics](../concepts/basics.md#node)

**Observer.** An optional participant with a wide subscription that would
build the organisation-wide picture. Not built.
[Seeing the mesh](../concepts/observability.md#measuring-noise)

**Org console.** An org node's console, showing scope and counts, never
message text; it can be served behind the organisation's sign-in.
[Seeing the mesh](../concepts/observability.md#the-org-console-behind-sign-in)

**Org node.** A node run with `--hub` that passes messages on between the
nodes linked to it. [Across machines](../concepts/machines.md#org-node-or-direct-links)

**`org-ca`.** The file holding the organisation's signing public key, given
to every node once, against which certificates are checked.
[Trust and identity](../concepts/identity.md#sign-in)

**Participant.** A factory as the mesh sees it: one boundary with one front
door, whatever is behind it. One per factory.
[The basics](../concepts/basics.md#factory-and-participant)

**Pattern.** One of seven ways to connect a factory, each named for the seam
it attaches to. [Connecting any factory](../concepts/factories.md#the-patterns)

**Pause point.** A moment when a session's hooks hand it held messages:
when a prompt is submitted, when a turn ends, before a plan runs.
[Inside a session](../concepts/sessions.md#pause-points)

**Presence.** Who a participant is, what it is for, which repositories it
works in and uses, and what its harness can do.
[Categories, progress and receipts](categories.md#presence)

**Receipt.** A one-word answer: `nothing`, `accepted`, `declined` or
`waiting`. [One conversation](../concepts/conversation.md#receipts)

**Relevance check.** The node's cheap check of whether a message concerns a
participant, giving a score and reasons.
[Keeping it quiet](../concepts/noise.md#the-relevance-check)

**Report.** Counts a person's node sends its org node every 15 minutes, with
no ids or text by default.
[Seeing the mesh](../concepts/observability.md#three-ways-out)

**Revocation.** A signed record voiding every certificate issued before a
time for a person or team, a node, or a key.
[Trust and identity](../concepts/identity.md#sign-in)

**Seam.** Where any factory can be attached to: where it takes work, where
its agents call tools, where it lands code.
[Connecting any factory](../concepts/factories.md#three-seams)

**Service node.** A node owned by a team, such as a CI runner, enrolled with
its platform's workload token. Its participants read as `team:<team>/…`.
[Trust and identity](../concepts/identity.md#sign-in)

**Signer command.** A command the org node runs to sign certificates and
revocations, so the signing key can stay in a KMS, a hardware key or on an
admin's machine. [Trust and identity](../concepts/identity.md#sign-in)

**Trust list.** The file naming every node a node trusts: key, person and
name, one per line. [Trust and identity](../concepts/identity.md#node-keys-and-the-trust-list)

**Trust source.** Where a node's trust comes from: `file` (the trust list)
or `idp` (certificates from the organisation's sign-in).
[Trust and identity](../concepts/identity.md#sign-in)

**Woken turn.** A turn the mesh started in an idle session. It may read and
answer, but not edit or run commands, until the person's next prompt.
[Inside a session](../concepts/sessions.md#a-woken-turn-is-report-only)

**Work event.** What a factory is doing, in one shape: scope, progress,
native references and a key, assuming no particular workflow.
[Connecting any factory](../concepts/factories.md#work-events-assume-no-workflow)
