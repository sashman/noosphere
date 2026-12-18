# What has to leave the sender's machine?

Once the mesh spans many people's machines, a plan published on it is read by
other people's agents. This evaluation measures how much of a plan the
receivers need to catch overlaps, and whether an org node could route by
interest without reading plans.

## Set-up

- `org/`: five receiving projects with small codebases and their
  `.noosphere.json`: retry-kit (alice), orders-api (bob), payments-service
  (carol), accounts (dave), notify (erin).
- `plans/`: 24 plans from other teams, each with the answers expected from
  every receiver, written before any run. 14 sender–receiver pairs should get
  a finding (an overlap, incompatibility or reuse, often visible only in the
  plan text); 102 should stay quiet, including plans written as bait (a CI
  retry setting, a search-box debounce, docs that describe accounts
  correctly); 4 are allowed either way.
- `topics.json`: each plan's interests, 4 to 12 short terms made from the plan
  by a small model (Haiku), standing in for the sender's side.

## Method

`run.py` sends each plan at three levels: **full** (summary, repo, paths,
plan), **summary** (summary, repo, paths) and **interests** (repo, paths,
topic terms). At each level it records separately:

- the **free check**: whether the node's relevance check (repo, path and
  keyword overlap at the default threshold) would deliver it, and
- the **judge**: what each receiver's real headless ambassador (Sonnet)
  answers when given it regardless of the free check.

`report.py` combines them. "Interests, then full plan on a match" means the
free check runs on the interests and the matched receivers' ambassadors judge
the full plan. It is what an org node routing by interest would do without
reading plans. One judgement per pair: 360 in all.

## Results (18 December 2026)

See `runs/2026-12-18/report.md`. In short:

| Strategy | Caught | Urgent | False alarms | Judgements | Plan text sent to |
|---|---|---|---|---|---|
| Full plan, free check (today) | 13/14 | 13/14 | 2 | 30 | 120 of 120 |
| Summary, free check | 7/14 | 3/14 | 0 | 16 | none |
| Interests, free check | 13/14 | 10/14 | 1 | 34 | none |
| **Interests, then full plan on a match** | **13/14** | **13/14** | 3 | 34 | **34 of 120** |
| Full plan to every ambassador | 14/14 | 14/14 | 5 | 120 | 120 of 120 |

- **A summary is not enough.** Most of what goes wrong is in the plan's
  steps (a renamed event field, a POST resent without an Idempotency-Key, a
  read from another service's private table), and a summary leaves it out.
- **Interests route as well as full text.** On interests the free check
  delivered 13 of the 14 pairs that needed a finding, the same as on the full
  plan, while sending plan text to 28% of receivers instead of all. It even
  delivered one the full text missed (Alice's backoff loop: "backoff" was only
  in the plan body, which the free check weighs lightly; as a topic term it
  counts in full).
- **The one miss** was the web app checking JWTs itself: its interests say
  "JWT", accounts' purpose says "access tokens", and the keyword check knows
  no synonyms. That is the case for the planned embedding stage.
- **Ambassadors judging interests alone found every overlap** (14/14
  unfiltered), but marked fewer urgent: without the steps they could see the
  overlap but not that it must stop the plan.
- **No ambassador asked for details**, at any level. Details on a match has
  to be done by the node, not left to the ambassador's judgement.
- Several false alarms are arguable (Bob's ambassador pointing out that
  notify already sends order confirmations; Alice's retry-kit for a returns
  service's retry loop). They are counted as false alarms because the
  expectations were fixed before the run.
- Cost: $3.80 for 360 judgements ($0.011 each). Routing on interests would
  have run 34 judgements instead of 120 for everyone-judges-everything.

Caveats: one run per pair, 14 positive pairs, one set of fixtures written by
the same author as the system; the numbers show direction, not precision.

## Running it

    cargo build --release
    eval/disclosure/run.py --out eval/disclosure/runs/NAME
    eval/disclosure/report.py eval/disclosure/runs/NAME
