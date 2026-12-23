# Seeing the mesh

This page explains how you find out what happened on the mesh: the journal
each node keeps, the three ways what it records can leave a machine, the
console, and how to tell whether the mesh is useful or noisy. It builds on
[One conversation](conversation.md#the-conversation-is-the-unit), whose
conversation is the unit of everything here, and on [Trust and
identity](identity.md), since the org console sits behind the organisation's
sign-in.

## What it has to answer

Tools that watch agents answer "what did my agent do, and what did it
cost". The mesh's question is different: what happened to a piece of work
between factories, and was it worth the interruption. Three people ask it:

- **A person:** what is waiting for me, what happened to my plan, and why did
  nobody tell me?
- **A factory's owner:** is my front door answering in time, what did it say
  for me, and what left my machine?
- **The organisation:** is the mesh useful or noisy, and are the nodes
  linked?

## The conversation is the unit

Everything is recorded and shown per
[conversation](conversation.md#the-conversation-is-the-unit): one intent or
ask and everything that followed, across owners and machines, under the
first message's id.

## The journal

Each node keeps a
<dfn title="A node's record, one line per event, of what happened around each message; no content">journal</dfn>
on disk next to its key: one line per event, kept for a few days. The kinds
of event are an open set, named like categories. The node writes what it
does to a message: `published`, `checked` (each participant considered,
its score, the reasons and the outcome), `passed-on`, `plan-fetched`,
`collected`, `link`, `caught-up`, `waiting` and `gave-up` (what a linked
node offered that this one could not take yet, and what it dropped),
`trust`, and `reported` on an org node.
Clients write what they did: `held` (a plan held and how the hold ended),
`judged` (the headless ambassador), `shown` and `approval`. Every kind and
its fields, where the file is and how long it is kept, are in
[Journal and audit entries](../reference/journal.md#journal).

Answers are read from the receipts in the message store.
<strong class="st">Not built.</strong> `door` events from adapters (that
they are alive, and their errors).

- **The node writes what it does; clients report theirs** with a `note`
  request, sent with a short timeout and never waited on. The node records
  who sent it, files it in the right conversation, and refuses kinds only it
  may write. A journal that cannot be written never delays a session or
  stops the node.
- **No content.** An entry holds ids, scope, scores, reasons, timings and
  kinds. Message text stays in the message store, where it already is; the
  console joins the two only for the person whose machine it is.
- **Read like the inbox.** A reader asks for the entries after a sequence
  number and waits for more. A jump in the numbers tells it that it missed
  something.

<strong class="st">Not built.</strong> Telling a sender who did not match.
A node already answers a relay with who matched; it does not yet add, for
those who did not, the score and the reasons, so "why did nobody hear about
my plan?" is answered only from your own node's journal.

## Three ways out

1. **On the machine.** `noosphere trace <id>` shows one conversation as this
   node recorded it; `noosphere messages` and `noosphere participants` list
   what the node holds; the console shows it all live. They read the node on
   its socket, and nothing leaves.
2. **To the organisation, as counts.** A node linked to an org node sends it
   a report every 15 minutes in which something happened (`--report counts`,
   `--report-every 900`): how many plans passed each filter, how answers
   timed against holds, and how fast each door answered. No ids and no text.
   A report is an envelope of its own category, `report`, signed and passed
   on like any other; only org nodes keep it, and a participant cannot send
   one. `--report conversations` adds a line per plan with its id and how
   its hold ended; `--report off` sends nothing.
3. <strong class="st">Not built.</strong> **To the organisation's own tools,
   as OpenTelemetry.** A conversation would become a trace, with its id from
   the conversation's id so every node writes into the same trace, linked to
   the factory's own trace rather than nested in it.

What reports contain, exactly, is in [What leaves your
machine](../security/what-leaves.md).

## The console

`noosphere console` serves a page fed live by the node's journal. Like the
MCP server, it is a separate process that reads the node on its socket, so
the node itself serves no HTTP.

| View | Answers | For |
|---|---|---|
| Needs you | findings waiting for an answer, sends waiting for approval, messages held back by the trust list and a refused trust list edit, what the ambassador handled alone | a person |
| Conversations | one row per plan or direct ask; a sequence diagram of what happened; who heard it, with scores and reasons (a direct ask shows the one it was addressed to, and the answer) | a person, an owner |
| Mesh | front doors grouped by machine, and a line for each pair that heard each other | everyone |
| Noise | the funnel and the measures below | an owner, the organisation |
| What left this machine | which plan texts were read on which machines and why; questions sent whole to one participant on another machine; what was said on your behalf, after your approval in a session or by your ambassador | an owner |
| Health | the node, its links, each door and how fast it answers; messages a link offered that the node cannot take yet, and what it dropped; a trust list edit the node refused | an owner, the organisation |

Its rules:

- **What needs a person comes first.**
- **The console is the record, not the delivery.** Findings keep reaching
  the session; nobody has to watch the page.
- **Read-only, on this machine, behind a token.** A page on loopback is
  otherwise open to any site a browser visits, so it checks a token, the
  `Host` and the `Origin` of every request; how is in
  [Local surfaces](../security/local.md#the-console).
  <strong class="st">Not built.</strong> Answering a finding from the
  console.
- **An org node shows scope and counts.** On an org node the same views show
  the org scope, from what crossed the node and what nodes reported: a
  plan's summary, repository and paths, a finding's kind and outcome, never
  a finding's text, a score or a reason.
- **Linked but not participating.** The org console also lists nodes that
  are linked but have no participant joined: they are on the mesh and have
  opted in nowhere, which shows where adoption stops.

## The org console behind sign-in

`noosphere console --sign-in <settings>` serves an org node's console to the
people the organisation's [sign-in](identity.md#sign-in) admits, instead of
on loopback with a token; a person's own console refuses the flag, since it
shows message text. The console signs people in itself or trusts a sign-in
proxy's signed token, stays read-only, and records each sign-in in the
audit journal: see [Identity and access](../security/identity.md#the-org-console)
and [The org console](../guides/org/console.md).

## Measuring noise

Each of the [four filters](noise.md#four-filters) gets a count: plans
announced, plans that reached another factory, plans that got more than
silence, plans that were stopped. Then what people did with the findings:

- **Precision:** of the findings a person answered, how many they accepted.
- **Answers inside the hold:** an answer after the hold is one the plan did
  not wait for.
- **Late findings:** a finding that arrived after the plan ran.

Counted per reason for the match, these show which matches are worth
delivering. When plans delivered on shared words alone led to no accepted
finding, the Noise view suggests raising `relevance-threshold`; it changes
nothing itself. Everything is a count or a single conversation, since rates
mean little at tens of messages a day.

<strong class="st">Not built.</strong> Suspected misses (two pieces of work
that landed on the same paths with no conversation between them), which need
an <dfn title="An optional participant with a wide subscription that builds the org-wide picture">observer</dfn>:
an optional participant that opts in with a wide subscription and builds the
organisation-wide picture. The mesh works without one. It is not the same as
`noosphere observe`, which reads one factory's telemetry
([Connecting any factory](factories.md#the-patterns)).

Next: [The protocol underneath](protocol.md).

Go deeper: [Watch the mesh](../guides/watch/console.md),
[Trace a conversation](../guides/watch/trace.md),
[Read the audit journal](../guides/watch/audit.md),
[The org console](../guides/org/console.md),
[Journal and audit entries](../reference/journal.md),
[Audit and compliance](../security/audit.md).
