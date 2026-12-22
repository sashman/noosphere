# One conversation

This page follows one intent from the moment a factory publishes it to the
moment its plan runs or stops: the hold, the answers that come back, and what
decides whether a plan stops. It builds on [The basics](basics.md), which
introduced participants, intents and findings.

## Publishing an intent

When a factory is about to build something, it publishes an
[intent](basics.md#intent-and-finding) to its node: a summary, the
repository, the paths and topics it touches, and the plan. The node decides
which other participants should see it (the next page, [Keeping it
quiet](noise.md), explains how) and delivers it to their front doors.

Only real pieces of work are published: a plan, a ticket, a mission. Not
every task or handoff inside a factory.

## The hold

If the intent reached anyone, the publishing factory holds its plan for a
short while, waiting for answers, before the work starts.

- The <dfn title="The wait after publishing an intent, before the plan runs">hold</dfn>
  lasts up to 20 seconds (`wait-window-secs`, at most 300).
- It ends early once every participant the intent reached has answered.
- A reply that stops the plan does not end the hold early. The hold still
  waits for the others, so the person sees every reply at once. Why: the
  first answer is not always the most serious one.
- If the intent reached nobody, there is no hold at all.
- A hold never blocks on a missing node. If the node is not running or
  cannot be reached, the plan runs as if Noosphere were not there.

Answers that arrive after the hold still arrive. They are shown at the next
pause, as late findings.

## Receipts

Most answers are not findings. A
<dfn title="A short answer that needs no reply: nothing, accepted, declined or waiting">receipt</dfn>
says where the receiver stands, in one word:

| Receipt | Means |
|---|---|
| `nothing` | Nothing from me. Never shown to anyone. |
| `accepted` | I take this finding on board. |
| `declined` | I have read it and will not act on it. |
| `waiting` | I am waiting on you. |

Receipts end holds early, let a person say "waiting on you", and close
findings.

## What stops a plan

Only an urgent finding of a kind that changes plans stops one: an overlap, an
incompatibility or a chance to reuse, marked urgent (`interrupt`) rather than
for later (`digest`). Everything else, including questions and findings for
later, waits for the factory's next pause.

When a plan stops, the person behind it decides what to do: change the plan,
answer the finding, or carry on. Noosphere never decides for them. Why so
strict: stopping a plan is expensive, so it is kept for when there is
something to decide first.

## The conversation is the unit

A <dfn title="One intent or ask and everything that follows from it">conversation</dfn>
is one intent or ask and everything that follows from it: who was considered,
who heard it and why, who answered, how the hold ended, and what the person
did. It crosses owners and machines, and most of it is decisions (who
matched, how a hold ended), not model calls. Its id is the first message's
id, so nodes on different machines record the same conversation under the
same id without changing the envelope. Every reply points back to the
message it answers (`in_reply_to`), so the whole conversation can be put
together again from the messages alone.

[Seeing the mesh](observability.md) builds on this: every view of what
happened is a view of conversations.

Next: [Keeping it quiet](noise.md).

Go deeper: [Try it on one machine](../start/one-machine.md),
[Categories, progress and receipts](../reference/categories.md),
[Configuration](../reference/config.md).
