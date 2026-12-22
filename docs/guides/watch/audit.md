# Read the audit journal

An org node with [sign-in](../org/sign-in.md) keeps an audit journal: who
enrolled a node, renewed or was refused, which revocations it took, and who
opened the org console. It is a file of its own, apart from the node's
[journal](trace.md#the-journal): that one is pruned after days and holds the
mesh's traffic, while the audit journal is kept as long as your rules say and
shipped to your own log store.

A node without `--enroll`, and every person's node, keeps none.

## Where it is

`audit.jsonl`, next to the enrollment settings (with
`--enroll /etc/noosphere/enroll.json`, that is `/etc/noosphere/audit.jsonl`).
The org node logs `audit journal` with the path when it starts. The file is
readable only by its owner.

`"audit"` in the enrollment settings names another file (relative to the
settings file's folder), or `off` for none. The console's sign-in settings
have their own `"audit"`, also `audit.jsonl` next to that file by default, so
both write to one journal when both settings files sit in the same folder.

It is never pruned or rewritten.

## What is in it

One JSON object per line. Every entry has `at_ms` (milliseconds since the
Unix epoch), `by` (the org node's name, or `console`) and `kind`:

- **`enroll`**: `"state": "enrolled"`, `"renewed"` (the same key enrolling
  again, by renewal or a new sign-in) or `"refused"` with the `reason`; with
  the `node`, `person`, `subject`, `node_kind` (person or service), `groups`
  and `until` (seconds since the epoch).
- **`revoke`**: a revocation the node took, with what it covers (`revoked`:
  `subject`, `node`, `key`, `before`), the `reason`, the `issuer` key, and
  where it came from (`from`: `file`, `scim`, or the node that passed it on).
- **`console`**: a sign-in to the org console (`signed-in`), a refusal
  (`refused`, with the `reason`), a page opened (`opened`) or a sign-out
  (`signed-out`), with `who`.

```json
{"at_ms":1797927644117,"by":"org","kind":"enroll","node":"laptop","person":"alice","state":"enrolled","until":1798532444, ...}
```

Field by field, with every value, in
[Journal and audit entries](../../reference/journal.md).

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
