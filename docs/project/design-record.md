# Design record

[DESIGN.md](https://github.com/sashman/noosphere/blob/main/DESIGN.md), at
the root of the repository, is the design record. It keeps what was decided
and why, with the evidence for each decision. When the code and the record
disagree, the code wins and the record is fixed.

It sits next to two other files:

- [FIELD-TESTS.md](https://github.com/sashman/noosphere/blob/main/FIELD-TESTS.md)
  holds the evidence: what each field test ran, what it showed and what was
  fixed. See [What the field tests taught](field-tests.md).
- [TODO.md](https://github.com/sashman/noosphere/blob/main/TODO.md) lists
  deferred work and what it needs. See
  [Not built yet and open questions](roadmap.md).

## How it relates to Concepts

The [Concepts](../concepts/README.md) pages explain how Noosphere works now,
for someone using it. DESIGN.md records why it works that way, for someone
changing it: the problem, the principles, the choices that were weighed and
the ones that were turned down.

Read Concepts to learn the system. Read DESIGN.md before you change it, as
[Contributing](contributing.md) asks.

## What it covers

DESIGN.md follows the same areas as Concepts, in the same order: the problem
and the principles; the fixed core; noise and the relevance check; sessions
and the headless ambassador; integration patterns; links, keys and sign-in
across machines; observability and the console; configuration, the crates
and releases. Each area opens with a link to its Concepts page, then lists
its decisions: the decision, why (including the alternatives turned down),
and the evidence (a field test, an evaluation, a survey and its date).

It no longer explains how things work; that is Concepts' job, and a page there
changes in the same commit as the code. What is not built yet and the open
questions are in [Not built yet and open questions](roadmap.md).
