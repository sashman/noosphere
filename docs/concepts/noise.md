# Keeping it quiet

This page explains how Noosphere keeps a busy mesh from drowning people in
messages: four filters between a factory's activity and a person's
attention, and the relevance check that decides who sees an intent at all.
It builds on [One conversation](conversation.md), which followed a single
intent through its hold.

## Four filters

1. **Publishing.** Only real intents go out: a plan or a piece of work, not
   every task or handoff.
2. **Matching.** A cheap relevance check at the node decides whether a
   participant sees an intent at all. No model is run for an intent nobody
   could care about.
3. **Conversation.** Answers are brief, and most are a silent `nothing`
   [receipt](conversation.md#receipts).
4. **Delivery.** Only findings someone can act on reach a person, and only an
   urgent overlap, incompatibility or reuse finding [stops a
   plan](conversation.md#what-stops-a-plan). The rest waits for the next
   pause.

<strong class="st">Not built.</strong> A digest of findings for later
(`delivery: digest`), and a feedback loop where accepting or dismissing a
finding tunes the earlier filters: see [the
roadmap](../project/roadmap.md#noise-and-relevance).

{{#include ../theme/figures/noise.html}}

## The relevance check

Each node runs the
<dfn title="The node's cheap check of whether a message concerns a participant">relevance check</dfn>
for its own participants. It compares an incoming intent (or ask, in-flight
note or decision) with a profile of each candidate: its presence (purpose,
repository, the repositories it `uses`), and what it has published
recently (its own intents, in-flight work and decisions). The purpose is
the sentence a project wrote, or with `purpose-from: agent` one an agent
keeps up to date as the project's work moves on, so the check keeps
matching what the project does now. Some kinds of
message, such as replies and findings sent to a named participant, skip the
check.

The stages run cheapest first. Each can be switched on or off with
`relevance-stages`; the default is the first three.

1. **Rules.** The node leaves out the sender and every participant that has
   not opted in. <strong class="st">Not built.</strong> Subscriptions and
   mutes ("always show me anything touching the billing API").
2. **Structural overlap.** The same repository, overlapping paths, and
   dependencies: a participant lists the repositories it `uses` in its
   `.noosphere.json`, and work announced in one of them reaches it. Why:
   words alone miss that one service calls another; a breaking change to an
   endpoint can share nothing with its caller but the word "http".
   Repository names are compared in one form, so `github.com/acme/api`,
   `git@github.com:acme/api` and `acme/api.git` all match.
3. **Keywords.** The intent's words against the participant's published
   items. Crude on purpose: it is the cheap stage.
4. <strong class="st">Not built.</strong> **Embeddings.** Would catch "retry
   wrapper" against "backoff library".
5. <strong class="st">Not built.</strong> **Model triage.** Would duplicate
   the ambassador's judgement; off by default even when built.

The last two are listed in [the
roadmap](../project/roadmap.md#noise-and-relevance).

{{#include ../theme/figures/relevance.html}}

## Scores and reasons

The check gives each candidate a score from 0 to 1 and plain reasons, such as
"same repo: acme/http-client; paths overlap; shared term: retry". The
reasons travel with the intent, so the receiver sees why it got it.

The intent is delivered where the score reaches the receiver's
`relevance-threshold` (0.25 by default). A receiver can also cap how many
checked messages it takes in an hour (`relevance-hourly-budget`, no cap by
default). Each receiver's own settings govern its own inbox; a sender cannot
push past them.

## When unsure, deliver

The defaults lean towards delivering. A missed overlap is invisible: nobody
ever learns it was missed. A false match costs a receiver a few seconds and a
`nothing` receipt. So the threshold is low, and the expensive judgement is
left to the receiver's ambassador, on the few messages that get through.

[Seeing the mesh](observability.md#measuring-noise) shows how to measure
whether the filters are working.

Next: [Inside a session](sessions.md).

Go deeper: [Configuration](../reference/config.md),
[Trace a conversation](../guides/watch/trace.md),
[What leaves your machine](../security/what-leaves.md).
