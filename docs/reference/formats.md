# Certificates, revocations and key changes

The records nodes sign, exchange and keep, field by field. How they are
used is explained in [Trust and identity](../concepts/identity.md); where
each file lives is in [Files a node writes](files.md).

## Keys, names and signatures

Every key is Ed25519. Each record below writes them the same way.

| Item | Form |
|---|---|
| Public key | 32 bytes, standard base64 without padding (43 characters). The same text `noosphere identity` prints and a trust list holds. |
| Signature | 64 bytes, standard base64 without padding (86 characters). |
| Node, person or team name | 1 to 48 characters: ASCII letters, digits, `-`, `_`, `.`. |
| Time | Whole seconds since 1970 (UTC). |

### Canonical JSON

Certificates, revocations and envelopes are signed over canonical JSON,
so any node that reads a record back gets the same bytes:

- every object's keys sorted, by byte value;
- no whitespace between tokens;
- strings and numbers written as `serde_json` writes them;
- fields that are left out when empty (below) are left out before signing.

The signed bytes are a fixed first line naming the record, a newline, then
the canonical JSON of every field except `sig`:

```text
noosphere-node-cert-v1
{"issued":1766361600,"issuer":"…","key":"…","kind":"person","node":"laptop","not_after":1766966400,"subject":"alice"}
```

| Record | First line |
|---|---|
| Certificate | `noosphere-node-cert-v1` |
| Revocation | `noosphere-revocation-v1` |
| Envelope | `noosphere-envelope-v1` |

A key change is signed over one line instead; see
[Key-change record](#key-change-record).

## Certificate

An organisation's word that a key is a node, belonging to a person or, for
a service node, to a team. Printed by `noosphere cert issue`, saved by
`noosphere enroll` (by default as `node-key.cert`, next to the node's key),
and carried in the link handshake.

```json
{
  "node": "laptop",
  "key": "<laptop's public key>",
  "kind": "person",
  "subject": "alice",
  "groups": ["noosphere-members"],
  "issued": 1766361600,
  "not_after": 1766966400,
  "issuer": "<the organisation's public key>",
  "sig": "<signature>"
}
```

| Field | Type | Default | Meaning |
|---|---|---|---|
| `node` | name | required | The node's name. |
| `key` | public key | required | The node's key. |
| `kind` | `person` or `service` | required | A person's node, or a service node (a CI runner, a cloud agent) a team owns. |
| `subject` | name | required | The person; for a service node, the team. |
| `groups` | list of strings | `[]`, left out when empty | Groups the subject is in. At most 64, each at most 128 characters. |
| `org` | boolean | `false`, left out when false | An org node: it may hold and pass on what is addressed to other people's participants. |
| `issued` | time | required | When it was signed. |
| `not_after` | time | required | When it stops counting. |
| `issuer` | public key | required | The organisation's signing key that signed it. |
| `sig` | signature | required | The issuer's signature over the rest. |

A node takes a certificate only if all of these hold:

- the names and key are well formed, and `groups` is within its limits;
- `not_after` is after `issued`, and the certificate lasts at most 90 days;
- `issuer` is one of the keys in the node's `org-ca` file, and `sig` checks;
- `issued` is at most 300 seconds ahead of the node's clock;
- the node's clock is before `not_after`;
- no revocation it holds covers it.

A service node's owner reads `team:<team>` wherever a person's name would
go, so it can never pass for a person: its participants are named
`team:<team>/<node>/<participant>`.

How long a certificate lasts is set when it is issued, by
`noosphere cert issue --hours` or the enrollment settings; the defaults are
in [Security settings](security-settings.md#sign-in-and-enrollment).

Certificates issued at enrollment never set `org`, and a service node's
carries no groups. A node with an enroll record renews its certificate two
thirds of the way through its life. A node keeps the newest certificate it
has taken for each node in `node-key.certs.jsonl`, one per line.

## The `org-ca` file

The organisation's signing keys, given to every node that uses
`--trust-source idp` (by default `~/.config/noosphere/org-ca`).

```text
# One key per line; anything after the key is a comment.
<the organisation's public key> organisation
```

Blank lines and lines starting with `#` are skipped. A line whose first
word is not an Ed25519 public key is an error. `noosphere cert init`
prints the line. The file is read again at each trust reload.

## Revocation record

The organisation's word that certificates issued before a time no longer
count. `noosphere cert revoke` appends one, as a JSON line, to the file
named by `--to`; an org node run with `--revocations` on that file passes
it on.

```json
{"subject":"bob","before":1766400001,"reason":"left the company","issuer":"<the organisation's public key>","sig":"<signature>"}
```

| Field | Type | Default | Meaning |
|---|---|---|---|
| `subject` | string | none, left out | A person (`bob`) or a team (`team:payments`), as a node's owner reads. |
| `node` | name | none, left out | A node. |
| `key` | public key | none, left out | A node key, as for a stolen key. |
| `before` | time | required | Certificates issued before this no longer count. `noosphere cert revoke` sets it one second after now. |
| `reason` | string | `""`, left out when empty | Why. |
| `issuer` | public key | required | The organisation's signing key that signed it. |
| `sig` | signature | required | The issuer's signature over the rest. |

At least one of `subject`, `node` and `key` must be given. A revocation
covers a certificate when the certificate was issued before `before` and
every one of the three that is given matches. A certificate issued later is
not covered, so enrolling again undoes a revocation.

A node takes a revocation only if it names something and `issuer` is one
of its organisation keys and `sig` checks. It keeps revocations it has
taken in `node-key.certs.revoked.jsonl`, and lets one go once `before` is
more than 90 days and 300 seconds past, when every certificate it could
cover has expired.

## Key-change record

A node's change of key, signed with both the old key and the new one, so
it holds without either owner online. `noosphere identity --rotate` writes
one to `node-key.key-changes.jsonl` and replaces the key. A node that
takes a key change from a linked node keeps it in `<trust list>.changes`.

```json
{"node":"laptop","old":"<old key>","new":"<new key>","at":1766361600,"proof":"<signature by old>","new_proof":"<signature by new>"}
```

| Field | Type | Meaning |
|---|---|---|
| `node` | name | The node whose key changed. |
| `old` | public key | The key it had. |
| `new` | public key | The key it has now. Must differ from `old`. |
| `at` | time | When the change was made. |
| `proof` | signature | The old key's signature. |
| `new_proof` | signature | The new key's signature. |

Both signatures cover the same single line, with single spaces:

```text
noosphere-key-change-v1 <node> <old> <new> <at>
```

A node trusting by trust list takes a change when the old key is listed
for that node, or was reached by a change it took before. Two changes from
the same old key to different new keys leave the node out until a person
decides. See [Replace a key](../guides/nodes/keys.md).

## Trust-list line

The trust list (by default `~/.config/noosphere/trusted-nodes`) names
every trusted node, one per line:

```text
<public key> <person> <node name> [org]
```

| Part | Meaning |
|---|---|
| public key | The node's key, as `noosphere identity` prints it. |
| person | Whom the node belongs to. A name. |
| node name | The node's name. A name, listed at most once. |
| `org` | Optional, the literal word: an org node. |

Blank lines and lines starting with `#` are skipped. Any other line that
does not fit is an error that names its line number. `noosphere identity`
prints this node's line. The node reads the file again every five seconds
by default (`--reload-trust-every`); a file that no longer parses leaves
the list as it was.

## Enroll record

How a node enrolled, so it can renew the same way. `noosphere enroll`
writes it next to the node's key as `node-key.enroll.json`.

```json
{
  "org": "org.example.com:7717",
  "audience": "noosphere"
}
```

| Field | Type | Default | Meaning |
|---|---|---|---|
| `org` | `host:port` | required | The org node's link address. |
| `workload` | `github-actions` | none, left out | The platform whose token the node enrolled with, for a service node. |
| `token-file` | absolute path | none, left out | The token file it enrolled with. Kept only for a file, never for stdin; it renews only if the file is replaced as it expires. |
| `audience` | string | `noosphere` | The audience asked for in a workload token. |

A person's node that signed in keeps its refresh token beside it, in
`node-key.refresh-token`, readable only by its owner.

## Report envelope body

What a node sends each linked org node, as an envelope of category
`report` (see [Categories](categories.md#report)). It comes from
`<person>/<node>/node`, to the mesh, every fifteen minutes by default
(`noosphere node --report counts|conversations|off`, `--report-every`).
Nothing is sent when nothing but links, catch-ups, reports and trust
changes happened since the last one, when the journal is off, or when the
node has no key. What a report shows the org node, and what it never
carries, is explained in
[What leaves your machine](../security/what-leaves.md#to-the-org-node-as-counts).

Each event counts in the period it happened in: a plan when it was
announced, a finding when it arrived, a receipt when it was sent. Whether
an answer came inside the hold counts once the hold has ended. A plan is
an intent or ask a participant here sent to the mesh, not a reply.

| Field | Type | Meaning |
|---|---|---|
| `level` | `counts` or `conversations` | What the report holds. |
| `since_ms`, `until_ms` | milliseconds since 1970 | The period, both ends included. |
| `plans.announced` | integer | Plans announced. |
| `plans.reached` | integer | Plans that first reached someone. |
| `plans.answered` | integer | Plans whose first finding arrived. |
| `plans.stopped` | integer | Plans whose hold ended with the plan stopped. |
| `findings.received` | integer | Findings that arrived for plans here. |
| `findings.accepted`, `findings.declined` | integer | Receipts with that status sent for replies to plans here. |
| `findings.inside_hold`, `findings.late` | integer | Findings that came inside the hold, or after it. |
| `answers.inside_hold` | integer | Replies that came inside the hold. |
| `answers.with_hold` | integer | Replies to plans that had a hold. |
| `answers.first_s` | list of numbers | Seconds from each plan to its first reply. |
| `answers.all_s` | list of numbers | Seconds from plan to each reply. |
| `doors` | list | One entry per participant here that participates. |
| `doors[].participant` | string | `<person>/<node>/<participant>`. |
| `doors[].ambassador` | boolean | Whether it has an ambassador running. |
| `doors[].heard` | integer | Messages the relevance check delivered to it. |
| `doors[].answer_s` | list of numbers | Seconds from delivery to its reply. |
| `doors[].judged` | integer | Judgements its ambassador made. |
| `doors[].errors` | integer | Judgements that ended in an error. |
| `doors[].cost_usd` | number | What those judgements cost, as reported. |
| `conversations` | list | Only at `conversations`: a line per plan active in the period. |

Each conversations line:

| Field | Type | Meaning |
|---|---|---|
| `id` | message id | The plan. |
| `category` | `intent` or `ask` | |
| `at_ms` | milliseconds since 1970 | When it was announced. |
| `reached` | integer | How many participants it reached. |
| `findings` | integer | Findings received for it so far. |
| `late` | integer | Of those, how many came after the hold. |
| `stopped` | boolean | Whether its hold ended with the plan stopped. |
| `held` | object | When it was held: `window_s`, `ended` and `after_ms`, as in the `held` journal entry. |

At `counts`, no message ids and no text are sent. The org node keeps a
report's counts in its journal as a `reported` entry; see
[Journal and audit entries](journal.md).

An org node refuses a report whose fields have the wrong types, whose
`level` is neither of the two, that carries `conversations` at `counts`, or
that takes more than 512 KiB as JSON. A field missing (from an older node)
reads as zero or empty, and a field not listed here is not kept in the
journal.
