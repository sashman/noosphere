#!/usr/bin/env python3
"""How much of a plan has to leave the sender's machine for overlaps to be caught?

Runs every plan in plans/ against every receiver in org/ at three sharing levels:

  full       summary, repo, paths and the plan text
  summary    summary, repo and paths
  interests  repo, paths and topic words (made from the plan by the sender's side)

For each level it records two things, separately:

  filter     whether the node's free relevance check (repo, path and keyword
             overlap, default threshold) delivers the intent to the receiver
  judge      what the receiver's real headless ambassador answers when it is
             given the intent regardless of the filter (relevance threshold 0)

report.py combines them, including "interests, then details on a match":
filter(interests) decides delivery and judge(full) decides the answer.

Usage: run.py [--levels full,summary,interests] [--out runs/NAME]
Needs a release build of noosphere and a logged-in `claude`.
"""

import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
BIN = ROOT / "target" / "release" / "noosphere"
RECEIVERS = ["alice", "bob", "carol", "dave", "erin"]
LEVELS = ["full", "summary", "interests"]

TOPIC_SCHEMA = json.dumps({
    "type": "object",
    "additionalProperties": False,
    "properties": {"topics": {"type": "array", "items": {"type": "string"}}},
    "required": ["topics"],
})
TOPIC_PROMPT = """A coding agent is about to carry out the plan below. Before it starts, \
other teams' agents are told only the plan's interests, so that those whose work it touches \
can ask for details. List 4 to 10 interests: short terms naming the services, APIs, \
endpoints, events, libraries, data fields and mechanisms the plan builds, calls or changes. \
Terms only, no sentences, no secrets, no numbers or settings.

Summary: {summary}
Plan:
{plan}"""


def load_cases():
    cases = []
    for f in sorted((HERE / "plans").glob("*.md")):
        head, plan = f.read_text().split("\n---\n", 1)
        meta = {}
        for line in head.splitlines():
            k, _, v = line.partition(":")
            meta[k.strip()] = v.strip()
        expect = {r: "none" for r in RECEIVERS}
        for pair in meta.get("expect", "").split():
            r, _, v = pair.partition("=")
            expect[r] = v
        cases.append({
            "id": meta["id"],
            "repo": meta["repo"],
            "summary": meta["summary"],
            "paths": [p.strip() for p in meta.get("paths", "").split(",") if p.strip()],
            "plan": plan.strip(),
            "expect": expect,
            "why": meta.get("why", ""),
        })
    return cases


def topics_for(cases):
    """Topic words per case, made once with a small model and cached."""
    path = HERE / "topics.json"
    cache = json.loads(path.read_text()) if path.exists() else {}
    for c in cases:
        if c["id"] in cache:
            continue
        out = subprocess.run(
            ["claude", "-p", "--model", "haiku", "--strict-mcp-config", "--tools=",
             "--permission-mode", "dontAsk", "--no-session-persistence",
             "--output-format", "json", "--json-schema", TOPIC_SCHEMA],
            input=TOPIC_PROMPT.format(summary=c["summary"], plan=c["plan"]),
            capture_output=True, text=True, cwd="/tmp", timeout=120,
        )
        v = json.loads(out.stdout)
        cache[c["id"]] = v["structured_output"]["topics"]
        print(f"  topics {c['id']}: {', '.join(cache[c['id']])}", flush=True)
        path.write_text(json.dumps(cache, indent=2) + "\n")
    for c in cases:
        c["topics"] = cache[c["id"]]


def intent_body(c, level):
    body = {"repo": c["repo"], "paths": c["paths"]}
    if level == "full":
        body |= {"summary": c["summary"], "plan": c["plan"]}
    elif level == "summary":
        body |= {"summary": c["summary"]}
    elif level == "interests":
        body |= {"summary": "; ".join(c["topics"])}
    return body


class Node:
    def __init__(self, workdir: Path):
        self.dir = workdir
        self.sock = workdir / "node.sock"
        self.procs = []
        self.sock.unlink(missing_ok=True)
        self.spawn([str(BIN), "--socket", str(self.sock), "node"], "node.log")
        for _ in range(50):
            if self.sock.exists():
                return
            time.sleep(0.1)
        raise RuntimeError("node did not start")

    def spawn(self, argv, log, cwd=None):
        f = open(self.dir / log, "w")
        p = subprocess.Popen(argv, stdout=f, stderr=subprocess.STDOUT, cwd=cwd)
        self.procs.append(p)
        return p

    def call(self, req):
        s = socket.socket(socket.AF_UNIX)
        s.connect(str(self.sock))
        s.sendall((json.dumps({"v": 0, **req}) + "\n").encode())
        line = s.makefile().readline()
        s.close()
        r = json.loads(line)
        if r.get("result") == "error":
            raise RuntimeError(f"{req['op']}: {r}")
        return r

    def cli(self, *args, project=None):
        argv = [str(BIN), "--socket", str(self.sock)]
        if project:
            argv += ["--project", str(project)]
        return subprocess.run(argv + list(args), capture_output=True, text=True, check=True).stdout

    def join_sender(self, c):
        self.call({"op": "join", "participant": c["id"],
                   "presence": {"name": f"{c['id']} session", "repos": [c["repo"]]},
                   "layers": {"instance": {"participate": True}}})

    def publish(self, c, level):
        r = self.call({"op": "publish", "draft": {
            "from": c["id"], "to": {"kind": "mesh"}, "category": "intent",
            "body": intent_body(c, level)}})
        return r["id"]

    def messages(self):
        return json.loads(self.cli("messages", "--json", "--limit", "5000"))

    def stop(self):
        for p in reversed(self.procs):
            p.terminate()
        for p in self.procs:
            try:
                p.wait(5)
            except subprocess.TimeoutExpired:
                p.kill()


def make_org(dest: Path, threshold=None):
    """A copy of org/ whose receivers use this node, with eval settings."""
    if dest.exists():
        shutil.rmtree(dest)
    shutil.copytree(HERE / "org", dest)
    for r in RECEIVERS:
        f = dest / r / ".noosphere.json"
        cfg = json.loads(f.read_text())
        if threshold is not None:
            cfg["settings"]["relevance-threshold"] = threshold
        cfg["ambassador"] = {"max-concurrent": 4, "timeout-secs": 180}
        f.write_text(json.dumps(cfg, indent=2) + "\n")


def run_filter(cases, level, out: Path):
    """Which receivers the free check delivers each intent to, with scores."""
    work = out / f"filter-{level}"
    work.mkdir(parents=True, exist_ok=True)
    org = work / "org"
    make_org(org)
    node = Node(work)
    try:
        for r in RECEIVERS:
            node.cli("join", project=org / r)
        ids = {}
        for c in cases:
            node.join_sender(c)
            ids[node.publish(c, level)] = c["id"]
        result = {c["id"]: {r: None for r in RECEIVERS} for c in cases}
        for r in RECEIVERS:
            for d in json.loads(node.cli("inbox", "--json", project=org / r)):
                cid = ids.get(d["envelope"]["id"])
                if cid:
                    result[cid][r] = {"score": d.get("score"), "reasons": d.get("reasons", [])}
        return result
    finally:
        node.stop()


def run_judge(cases, level, out: Path):
    """What each receiver's ambassador answers to each intent, unfiltered."""
    work = out / f"judge-{level}"
    work.mkdir(parents=True, exist_ok=True)
    org = work / "org"
    make_org(org, threshold=0.0)
    node = Node(work)
    try:
        for r in RECEIVERS:
            node.spawn([str(BIN), "--socket", str(node.sock), "ambassador",
                        "--project", str(org / r)], f"amb-{r}.log", cwd=org / r)
        deadline = time.time() + 30
        while time.time() < deadline:
            if all((work / f"amb-{r}.log").read_text().count("on the mesh") for r in RECEIVERS):
                break
            time.sleep(0.5)
        else:
            raise RuntimeError(f"ambassadors did not join; see {work}/amb-*.log")
        ids = {}
        for c in cases:
            node.join_sender(c)
            ids[node.publish(c, level)] = c["id"]
        want = len(cases) * len(RECEIVERS)
        started = time.time()
        while True:
            log = node.messages()
            answered = {(m["from"], m["in_reply_to"]) for m in log
                        if m.get("in_reply_to") in ids and m["from"] in RECEIVERS}
            failed = sum(len(re.findall(r"could not", (work / f"amb-{r}.log").read_text()))
                         for r in RECEIVERS)
            print(f"\r  {level}: {len(answered)}/{want} answered, {failed} failed, "
                  f"{time.time() - started:.0f} s", end="", flush=True)
            if len(answered) + failed >= want or time.time() - started > 1800:
                break
            time.sleep(5)
        print()
        (work / "messages.json").write_text(json.dumps(log, indent=1))
        result = {c["id"]: {r: {"outcome": "missing"} for r in RECEIVERS} for c in cases}
        for m in log:
            cid = ids.get(m.get("in_reply_to"))
            if cid and m["from"] in RECEIVERS:
                b = m["body"]
                if m["category"] == "finding":
                    outcome = "interrupt" if b.get("urgency") == "interrupt" else "digest"
                elif m["category"] == "ask":
                    outcome = "ask"
                else:
                    outcome = "nothing"
                result[cid][m["from"]] = {
                    "outcome": outcome, "kind": b.get("kind"),
                    "text": b.get("summary") or b.get("question") or b.get("note"),
                }
        # Findings the ambassador kept for its own human only (not sent).
        for m in log:
            if m["category"] == "finding" and m["from"] == m["to"].get("id") \
                    and m["body"].get("kind") == "ambassador-note":
                for about in m["body"].get("about", []):
                    cid = ids.get(about)
                    if cid and result[cid][m["from"]]["outcome"] == "nothing":
                        result[cid][m["from"]]["noted"] = m["body"].get("summary")
        cost = 0.0
        for r in RECEIVERS:
            cost += sum(float(x) for x in re.findall(r", \$([0-9.]+)\)", (work / f"amb-{r}.log").read_text()))
        return result, cost
    finally:
        node.stop()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--levels", default=",".join(LEVELS))
    ap.add_argument("--out", default=str(HERE / "runs" / time.strftime("%Y%m%d-%H%M")))
    ap.add_argument("--only", help="comma-separated case ids, for a smoke test")
    ap.add_argument("--filter-only", action="store_true")
    a = ap.parse_args()
    out = Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    cases = load_cases()
    if a.only:
        keep = set(a.only.split(","))
        cases = [c for c in cases if c["id"] in keep]
    topics_for(cases)
    results_path = out / "results.json"
    results = json.loads(results_path.read_text()) if results_path.exists() else {}
    results["cases"] = {c["id"]: {k: c[k] for k in ("summary", "expect", "why", "topics")} for c in cases}
    for level in a.levels.split(","):
        print(f"{level}: free check", flush=True)
        results.setdefault("filter", {})[level] = run_filter(cases, level, out)
        results_path.write_text(json.dumps(results, indent=1))
        if a.filter_only:
            continue
        print(f"{level}: ambassadors", flush=True)
        judged, cost = run_judge(cases, level, out)
        results.setdefault("judge", {})[level] = judged
        results.setdefault("cost", {})[level] = cost
        results_path.write_text(json.dumps(results, indent=1))
    print(f"wrote {results_path}")


if __name__ == "__main__":
    sys.exit(main())
