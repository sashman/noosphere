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
ask and everything that followed. A conversation crosses owners and
machines, and most of it is decisions (who matched, how a hold ended), not
model calls. Its id is the first message's id, so nodes on different
machines record the same conversation under the same id without changing
the envelope.

## The journal

Each node keeps a
<dfn title="A node's record, one line per event, of what happened around each message; no content">journal</dfn>
on disk next to its key: one line per event, for seven days by default
(`--journal-days 7`, `--journal off` for none). The kinds of event are an
open set, named like categories.

| Event | Written by | Says |
|---|---|---|
| `published` | the node | who, which category, what left the machine with it |
| `checked` | the node | for each participant considered: the score, the threshold, the reasons, and the outcome: `delivered`, `below` the threshold, `over-budget`, or `excluded` by a rule |
| `passed-on`, `plan-fetched` | the node | to or by which node, for which participant |
| `collected` | the node | by which seat: the ambassador or the session |
| `link`, `caught-up` | the node | linked, lost, refused and why; how many entries arrived |
| `trust` | the node | a key change taken, a key conflict |
| `reported` | an org node | the counts a linked node reported |
| `held` | the plan hook, the intent tool | the window, how it ended, after how long, whether the plan stopped |
| `judged` | the headless ambassador | the engine, the seconds, the cost, the kind of answer, any error |
| `shown` | a hook | where a person was shown a finding |
| `approval` | the MCP server | a send asked, approved or refused, with its kind and never its text |

Answers are read from the receipts in the message store.
<strong class="st">Not built.</strong> `door` events from adapters (that
they are alive, and their errors).

- **The node writes what it does; clients report theirs** with a `note`
  request, sent with a short timeout and never waited on. The node records
  who sent it, files it in the right conversation, and refuses kinds only it
  may write and data over 4 KiB. A journal that cannot be written never
  delays a session or stops the node.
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
| Needs you | findings waiting for an answer, sends waiting for approval, what the ambassador handled alone | a person |
| Conversations | one row per plan; a sequence diagram of what happened; who heard it, with scores and reasons | a person, an owner |
| Mesh | front doors grouped by machine, and a line for each pair that heard each other | everyone |
| Noise | the funnel and the measures below | an owner, the organisation |
| What left this machine | which plan texts were read on which machines and why; what was said on your behalf | an owner |
| Health | the node, its links, each door and how fast it answers | an owner, the organisation |

Its rules:

- **What needs a person comes first.**
- **The console is the record, not the delivery.** Findings keep reaching
  the session; nobody has to watch the page.
- **Loopback, a token and a host check.** It binds to 127.0.0.1, puts a
  random token in its address (new each run), and refuses a request without
  it, or whose `Host` or `Origin` is not its own: a page on loopback is
  otherwise open to any site a browser visits. Live, it loads no web fonts,
  so opening it tells no other site anything.
- **Read-only.** It answers `GET` and nothing else.
  <strong class="st">Not built.</strong> Answering a finding from the
  console.
- **An org node shows scope and counts.** On an org node the same views show
  the org scope, from what crossed the node and what nodes reported: a
  plan's summary, repository and paths, a finding's kind and outcome, never
  a finding's text, a score or a reason.
- **Linked but not participating.** The org console also lists nodes that
  are linked but have no participant joined: they are on the mesh and have
  opted in nowhere, which shows where adoption stops.

See [Local surfaces](../security/local.md) for the console's protections.

## The org console behind sign-in

`noosphere console --sign-in <settings>` serves an org node's console to the
people the organisation's [sign-in](identity.md#sign-in) admits, instead of
on loopback with a token. A person's own console refuses the flag, since it
shows message text. Either the console signs people in itself (the
authorization code flow, sessions of 8 hours, held in memory), or a sign-in
proxy does and the console checks the signed token it attaches to each
request. An identity header on its own is never trusted. `allow` lists
emails, verified email domains and groups; empty admits nobody. The console
stays read-only, and each sign-in, refusal, page opened and sign-out goes in
the [audit journal](identity.md#sign-in).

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
