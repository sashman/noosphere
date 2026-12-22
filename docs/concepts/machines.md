# Across machines

This page explains how the mesh spans machines: one node per machine, the org
node that connects them, what leaves a machine and when, how a machine that
was away catches up, and how nodes stay on compatible versions. It builds on
[The basics](basics.md#node), which introduced the node, and on [Keeping it
quiet](noise.md), whose relevance check each machine runs for itself. How
nodes know whom to trust comes next, in [Trust and identity](identity.md).

## A node per machine

Each machine runs its own node. Sessions, hooks, tools, ambassadors and
adapters talk only to the node on their machine, over its Unix socket,
after checking that another user cannot have planted it
([The node's socket](../security/local.md#the-nodes-socket)). So
nothing about them changes when the mesh spans machines: the same session
works the same way whether its peers are on the same laptop or another
continent. The node keeps its own participants under their bare names and
everyone else's as `person/node/name`, so a tool asks it for one
participant's messages by that exact name, and a namesake on another
machine is someone else.

A node also holds its state alone: while it runs it locks a file in its
state folder, so a second node started on the same key and state refuses to
start, or with `--wait-for-lock` waits for the first to stop. On a cluster
that is what keeps a replacement pod from running beside the old one.

On other machines, a participant is known by its full id,
`person/node/participant`, such as `alice/laptop/payments`.

## Org node or direct links

Nodes link to each other over TCP. There are two shapes, and you can mix
them:

- **An org node** (the default for a team). Each person's node links to one
  <dfn title="A node run with --hub that passes messages on between linked nodes">org node</dfn>
  (`noosphere node --hub`), which passes each message on to the other linked
  nodes once, recognising it by id. Several org nodes can link to each
  other, for sites or regions.
- **Direct links**, for two or three machines that can reach each other.
  Without an org node, every node needs a link to every other.

A link carries requests both ways, whichever node opened it. So a laptop
that cannot be reached, behind a company VPN or NAT, is a full member through
the one link it dials out (`--peer`); people's nodes need not listen at all
when there is an org node. Only one link is kept between two nodes, even if
both dial. Links are encrypted; [Trust and identity](identity.md) explains
how.

{{#include ../theme/figures/linked.html}}

## The receiver decides

A message for the whole mesh goes to every node, and each node runs its own
[relevance check](noise.md#the-relevance-check) against its own
participants, with their own settings. No node decides for another.

## What leaves a machine: interests first, the plan on a match

By default an intent leaves its machine without its plan. Other machines get
its interests: summary, repository, paths and topics. A node where some
participant matches then fetches the plan from the sender's node. Why: in an
evaluation of 24 plans against five receivers, interests alone delivered
nearly every finding the full plan did, while plan text went to under a
third of the receivers.

Topics are drawn from the plan on the sender's machine, so a receiver can
match on them while the plan stays put. Each participant's `share-plans`
setting can also send the whole plan to every machine, or keep it home even
on a match; the choices, and the full list of what leaves and when, are in
[What leaves your machine](../security/what-leaves.md#only-on-a-match).

{{#include ../theme/figures/disclosure.html}}

## Offline machines catch up

Every node keeps a log on disk of what it passed on, for a day by default
(`--hold-hours 24`). When it links again, a node asks each link for what it
missed since a saved cursor. A node that was away, a message for someone who
was away, and a machine just started all catch up, and nothing arrives
twice. The cursor does not move past a message the node cannot take yet,
such as one from a node whose certificate has not reached it: it asks again
at each poll, for up to ten minutes, and then drops it with a `gave-up`
journal entry. Meanwhile `noosphere inbox`, `noosphere participants` and the
console's Health view say what waits, from whom, and when it will be
dropped; for a node missing from the trust list, they say to add its line.

## Remembered participants

A node remembers which projects joined it, next to its key, so after a
restart they are on the mesh again without each running `noosphere join`
(`--remember-participants off` to forget them). `noosphere leave`, run in a
project, takes it off the mesh until it joins again.

## Versions

Links speak protocol version 1, which every release from 0.2 speaks. A 0.2
or newer node that meets an older one tells it to upgrade, and records the
older node once. Mixed releases from 0.2 on link to each other, so an
organisation can upgrade one machine at a time; keeping every node on the
same release is still the simplest way to stay on one protocol.

`noosphere upgrade` replaces the program and restarts the node in place,
which picks up its participants, links and held messages from disk; see
[Upgrade](../guides/nodes/upgrade.md).

## Known gaps

<strong class="st">Limit.</strong> A plan fetched through an org node is
readable there, and the sender's node cannot check that the node asking
for it really matched
([Only on a match](../security/what-leaves.md#only-on-a-match)).

<strong class="st">Limit.</strong> Every mesh-wide message goes to every
node, and intents do not expire for their receivers
([To every linked node](../security/what-leaves.md#to-every-linked-node)).

The fixes planned for these are in
[Not built yet and open questions](../project/roadmap.md), and every limit
in [Known limits](../security/limits.md).

Next: [Trust and identity](identity.md).

Go deeper: [Run nodes](../guides/nodes/linking.md),
[Upgrade](../guides/nodes/upgrade.md),
[Join your organisation's org node](../start/join-org.md),
[Link two of your own machines](../start/two-machines.md),
[Files a node writes](../reference/files.md).
