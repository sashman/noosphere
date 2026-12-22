# Read the audit journal

An org node with [sign-in](../org/sign-in.md) keeps an audit journal: who
enrolled a node, renewed or was refused, which revocations it took, and who
opened the org console. It is a file of its own, apart from the node's
[journal](trace.md#the-journal): that one is pruned after days and holds the
mesh's traffic, while the audit journal is kept as long as your rules say and
shipped to your own log store.

A node without `--enroll`, and every person's node, keeps none.

## Where it is

`audit.jsonl`, in the org node's `--state-dir` when it is given, else next
to the enrollment settings (with `--enroll /etc/noosphere/enroll.json` and
no `--state-dir`, that is `/etc/noosphere/audit.jsonl`; in the container
image and the chart, `/var/lib/noosphere/audit.jsonl` on the volume). The
org node logs `audit journal` with the path when it starts. The file is
readable only by its owner.

`"audit"` in the enrollment settings names another file (relative to the
same folder), or `off` for none. The console's sign-in settings have their
own `"audit"`, `audit.jsonl` next to that file by default, so both write to
one journal when both resolve to the same path.

It is never pruned or rewritten. Each line is one JSON object with `at_ms`,
`by` and `kind` (`enroll`, `revoke` or `console`); every field and value is
in [Journal and audit entries](../../reference/journal.md#audit-entries).

## Read it with jq

```sh
A=/etc/noosphere/audit.jsonl

# Every enrollment refused, and why
jq -c 'select(.kind == "enroll" and .state == "refused") | {at_ms, node, reason}' $A

# Who enrolled which node, newest last, with a readable time
jq -r 'select(.kind == "enroll" and .state == "enrolled")
       | "\(.at_ms / 1000 | todate)  \(.person)  \(.node)"' $A

# Every revocation, and where it came from
jq -c 'select(.kind == "revoke") | {at_ms, revoked, reason, from}' $A

# Who opened the org console
jq -r 'select(.kind == "console" and .state == "opened") | .who' $A | sort | uniq -c

# Everything about one person
jq -c 'select(.person == "alice" or .who == "alice" or .revoked.subject == "alice")' $A
```

## Ship it

Ship it to your log store or SIEM with the agent you already run (Vector,
Fluent Bit, the OpenTelemetry Collector's `filelog` receiver), tailing the
file. Each entry is written in one write, so entries from the node and the
console never interleave.

What an auditor will look for, and how long to keep it, are in
[Audit and compliance](../../security/audit.md).
