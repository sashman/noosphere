#!/usr/bin/env python3
"""Summarises a run of run.py: report.py runs/NAME [--markdown]"""

import json
import sys
from pathlib import Path

RECEIVERS = ["alice", "bob", "carol", "dave", "erin"]
FOUND = {"interrupt", "digest"}


def main():
    out = Path(sys.argv[1])
    res = json.loads((out / "results.json").read_text())
    cases, filt, judge, cost = res["cases"], res["filter"], res["judge"], res.get("cost", {})
    pairs = [(c, r) for c in cases for r in RECEIVERS]
    should = [(c, r) for c, r in pairs if cases[c]["expect"][r] == "finding"]
    quiet = [(c, r) for c, r in pairs if cases[c]["expect"][r] == "none"]
    calls = sum(len(judge[lv]) * len(RECEIVERS) for lv in judge)
    per_call = sum(cost.values()) / calls if calls else 0

    # A strategy: which pairs are delivered, and whose judgement decides.
    strategies = [
        ("Full plan, free check", "full", "full"),
        ("Summary, free check", "summary", "summary"),
        ("Interests, free check", "interests", "interests"),
        ("Interests, then full plan on a match", "interests", "full"),
        ("Full plan to every ambassador (no free check)", None, "full"),
        ("Summary to every ambassador (no free check)", None, "summary"),
        ("Interests to every ambassador (no free check)", None, "interests"),
    ]
    lines = []
    w = lines.append
    w(f"{len(cases)} plans × {len(RECEIVERS)} receivers = {len(pairs)} pairs: "
      f"{len(should)} should get a finding, {len(quiet)} should stay quiet, "
      f"{len(pairs) - len(should) - len(quiet)} either way.")
    w(f"Judgements run: {calls}, ${sum(cost.values()):.2f} in all (${per_call:.3f} each).\n")
    w("| Strategy | Caught | Caught, urgent | False alarms | Asks | Judgements | Plan text sent to |")
    w("|---|---|---|---|---|---|---|")
    detail = {}
    for name, f_lv, j_lv in strategies:
        if j_lv not in judge or (f_lv and f_lv not in filt):
            continue
        delivered = lambda c, r: f_lv is None or filt[f_lv][c][r] is not None
        out_of = lambda c, r: judge[j_lv][c][r]["outcome"] if delivered(c, r) else "filtered"
        caught = [p for p in should if out_of(*p) in FOUND]
        urgent = [p for p in should if out_of(*p) == "interrupt"]
        false = [p for p in quiet if out_of(*p) in FOUND]
        asks = [p for p in pairs if out_of(*p) == "ask"]
        n = sum(1 for p in pairs if delivered(*p))
        # Plan text leaves the machine for every node it is sent to. With
        # mesh-wide sending (today) that is every node whatever the free check
        # on the receiving side decides; with details on a match, only matches.
        if j_lv == "full" and f_lv == "interests":
            plan_to = f"{n} of {len(pairs)}"
        elif j_lv == "full":
            plan_to = f"{len(pairs)} of {len(pairs)}"
        else:
            plan_to = "none"
        w(f"| {name} | {len(caught)}/{len(should)} | {len(urgent)}/{len(should)} | {len(false)} | "
          f"{len(asks)} | {n} | {plan_to} |")
        detail[name] = (out_of, [p for p in should if p not in caught], false)

    w("\nFree check alone (does it deliver what should be caught?):\n")
    w("| Level | Delivers | Delivers what should be caught | Misses |")
    w("|---|---|---|---|")
    for lv in filt:
        d = [p for p in pairs if filt[lv][p[0]][p[1]] is not None]
        hit = [p for p in should if filt[lv][p[0]][p[1]] is not None]
        miss = ", ".join(f"{c}→{r}" for c, r in should if filt[lv][c][r] is None)
        w(f"| {lv} | {len(d)}/{len(pairs)} | {len(hit)}/{len(should)} | {miss or '–'} |")

    w("\nEvery pair that should get a finding, by what each judge answered unfiltered "
      "(I interrupt, D digest, A ask, – nothing; lower case: the free check at that level would not deliver it):\n")
    lvls = [lv for lv in ("full", "summary", "interests") if lv in judge]
    w("| Pair | " + " | ".join(lvls) + " | Why |")
    w("|---|" + "---|" * len(lvls) + "---|")
    mark = {"interrupt": "I", "digest": "D", "ask": "A", "nothing": "–", "missing": "?"}
    for c, r in should:
        cells = []
        for lv in lvls:
            m = mark[judge[lv][c][r]["outcome"]]
            if lv in filt and filt[lv][c][r] is None:
                m = m.lower() if m.isalpha() else m + "̶"
            cells.append(m)
        w(f"| {c}→{r} | " + " | ".join(cells) + f" | {cases[c]['why']} |")

    w("\nFalse alarms (findings sent where none was expected), unfiltered:\n")
    for lv in lvls:
        for c, r in quiet:
            j = judge[lv][c][r]
            if j["outcome"] in FOUND:
                w(f"- {lv} {c}→{r} ({j['outcome']}, {j.get('kind')}): {(j.get('text') or '')[:220]}")
    w("\nAsks sent, unfiltered:\n")
    for lv in lvls:
        for c, r in pairs:
            j = judge[lv][c][r]
            if j["outcome"] == "ask":
                w(f"- {lv} {c}→{r} (expected {cases[c]['expect'][r]}): {(j.get('text') or '')[:220]}")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
