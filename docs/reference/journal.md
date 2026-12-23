# Journal and audit entries

A node keeps two records of what happened. The journal holds one line per
thing that happened around a message, for a few days, and is what
`noosphere trace` and the console read. The audit journal holds who
enrolled, renewed, was revoked or opened the org console, and is never
pruned. For how to read them, see [Trace a conversation](../guides/watch/trace.md)
and [Read the audit journal](../guides/watch/audit.md).

Neither holds a message's text. A journal entry holds ids, scores, reasons,
timings and kinds; the text stays in the message store.

## Journal

### Where it is kept

| Item | Value |
|---|---|
| File | `node-key.journal.jsonl`, next to the node key (by default `~/.config/noosphere/`) or in `--state-dir` when given, one JSON object per line |
| Switch | `noosphere node --journal on\|off`, default `on` |
| Retention | `--journal-days`, default `7` (at least 1) |
| Size cap | 200,000 entries; the oldest go first |
| Restart | entries still inside the retention are read back, with their sequence numbers |

A journal that cannot be written never stops the node: it goes on in memory.
The file is rewritten without the dropped entries once it holds as many
dropped lines as kept ones (and at least 1,000).

### Every entry

| Field | Type | Meaning |
|---|---|---|
| `seq` | number | Sequence number, from 1, rising by one per entry on this node. |
| `at_ms` | number | When, in milliseconds since the Unix epoch. |
| `kind` | string | What happened (the sections below). |
| `conversation` | message id | The conversation it belongs to: the id of the message that started it. Absent for entries about the node itself, such as a link coming up. |

The kind's own fields follow at the same level. A data field named `seq`,
`at_ms`, `kind` or `conversation` is dropped, so it cannot clash.

### Kinds the node writes

Only the node writes these kinds; a client's `note` may not use them:
`reported`, `published`, `checked`, `passed-on`, `plan-fetched`,
`collected`, `link`, `caught-up`, `waiting`, `gave-up`, `trust`. The node also writes `enroll`
and `revoke`, which go to the audit journal as well.

#### `published`

A participant on this node published a message. In the message's
conversation.

| Field | Meaning |
|---|---|
| `id` | The message. |
| `from` | Its sender. |
| `category` | Its category. |
| `to` | `mesh`, or the participant it was addressed to. |
| `delivered` | Participants on this node it was delivered to. |
| `plan` | Intents bound for other machines only: `none` (no plan), `sent` (sent with the plan), `on-match` (the plan withheld until a machine matches), `kept` (the plan stays on this machine). |
| `in_reply_to` | The message it follows on from, if any. |

#### `checked`

How each participant on this node scored against a message sent to the
whole mesh, for categories that are relevance-checked.

| Field | Meaning |
|---|---|
| `id`, `from`, `category` | The message. |
| `checks` | One object per participant considered, below. |

| Check field | Meaning |
|---|---|
| `to` | The participant. |
| `score` | Its score, 0 to 1, to two places. Absent if it was not scored. |
| `threshold` | The `relevance-threshold` it needed. |
| `reasons` | Why it scored as it did. Absent if none. |
| `outcome` | `delivered`, `below` (under the threshold), `excluded` (a rule of theirs left it out) or `over-budget` (it scored, but the hourly budget was spent). |

#### `passed-on`

A message crossed a link.

| Field | Meaning |
|---|---|
| `id` | The message. |
| `direction` | `out` (sent to other nodes) or `in` (arrived from one). |
| `to`, `reached` | Outgoing: the nodes it was sent to, and the participants it reached there. |
| `from`, `category`, `origin`, `via`, `delivered` | Incoming: the sender, category, the node it was published on, the node it came through, and the participants here it was delivered to. |
| `to` | Incoming and addressed to one participant: that participant. |
| `in_reply_to` | Incoming: the message it follows on from, if any. |
| `refused` | An incoming message refused because its origin did not check out: why. Written in the conversation it belongs to, as far as this node knows it, with `from`. |

#### `plan-fetched`

A plan held back by `share-plans` was fetched.

| Field | Meaning |
|---|---|
| `id` | The intent. |
| `direction` | `in` (this node fetched it), `out` (another node fetched it from here) or `via` (an org node passed the fetch on). |
| `from` | `in` and `via`: the node the plan came from. |
| `by` | `out` and `via`: the node that asked. |
| `ok` | Whether the plan was handed over. |
| `reason` | Refused: `kept on this machine` (the sender's `share-plans` is `never`). |

#### `collected`

A participant collected a message from its inbox.

| Field | Meaning |
|---|---|
| `id` | The message. |
| `by` | The participant. |
| `seat` | Who in it collected: `session` or `ambassador`. |

#### `link`

A link between nodes changed. No conversation.

| Field | Meaning |
|---|---|
| `node` | The other node. |
| `addr` | Its address, for a link this node dialled. |
| `state` | `linked`, `lost` or `refused`. |
| `dialled` | Whether this node dialled it. |
| `org` | `linked` only: whether the other node is an org node. |
| `person` | A link another node opened: whose node it is. |
| `reason` | `refused`: why, such as `untrusted key`, `key belongs to another node`, `no longer trusted` or `older version without encrypted links`. |

#### `caught-up`

After a link came back, this node read what it had missed from the other.
No conversation.

| Field | Meaning |
|---|---|
| `node` | The other node. |
| `offered` | Messages it offered. |
| `taken` | Messages taken here. |
| `waiting` | Messages it cannot take yet (from a node it does not trust yet, or for someone not joined): it asks for them again at the next poll. |

Written when these counts change, and otherwise at most once a minute per
node (`--caught-up-every`).

#### `waiting`

A message a linked node offered that this node cannot take yet, written
once, the first time, in the conversation it belongs to. The node asks for
it again at each poll until `drop_at_ms`; `noosphere inbox`,
`noosphere participants` and the console's Health view list it meanwhile.

| Field | Meaning |
|---|---|
| `id`, `from` | The message and its sender. |
| `origin`, `via` | The node it was published on, and the node that offered it. |
| `reason` | Why it was not taken. |
| `untrusted` | True when that is because this node's trust list does not name `origin`. |
| `drop_at_ms` | When the node stops asking for it. |

#### `gave-up`

A `waiting` message the node stopped asking for, ten minutes after it was
first offered. The same fields as `waiting`, with `waited_ms` instead of
`drop_at_ms`. It is not taken unless it is sent again.

#### `trust`

What this node trusts changed, or did not change when its file did. No
conversation. One of these shapes:

| Fields | Meaning |
|---|---|
| `trust`, `closed` | The trust list was reloaded: a description of it, and the links closed because their key is no longer trusted. |
| `not-reloaded` | The trust list's file changed but does not read (why, as the node logs it); the node keeps the list it had. Written once for each different reason; nothing is written when it reads again, but the next `trust` entry with `trust` shows the new list. |
| `key-change`, `new`, `from` | A node's new key was taken: the node, its new key, and the node that passed the change on. |
| `key-conflict`, `from` | Two different changes of one node's key arrived; the node is refused until a person decides. |
| `renewed`, `until` | This node's own certificate was renewed: its node name, and the new expiry in seconds since the epoch. |
| `certificate`, `subject`, `node_kind`, `until`, `from` | A node certificate was taken: the node, the person or team, the node kind, the expiry, and who passed it on. |

See [Certificates, revocations and key changes](formats.md) for these
records.

#### `reported`

A node's report to its org node. No conversation.

| Field | Meaning |
|---|---|
| `direction` | `out` (this node sent a report) or `in` (an org node took one). |
| `to`, `level`, `since_ms`, `until_ms`, `plans` | `out`: the org nodes it went to, the `--report` level (`counts` or `conversations`), the span it covers, and the plans announced in it. |
| `node`, `via` | `in`: the node that made the report and the node it came through. The report's own fields follow, and no others (see [the report body](formats.md#report-envelope-body)). |

#### `enroll` and `revoke`

Written to the journal and the [audit journal](#audit-journal) alike; the
fields are under [Audit entries](#audit-entries).

### Kinds a client writes

A client reports what it did with a `note` request. The kind is lower-case
letters, digits and `-`, at most 40 characters, and not one the node writes.
The data is an object of at most 4,096 bytes. The participant must have
joined. The node adds `by` (the participant) and, when the note is about a
message, `id` (that message), and files it in that message's conversation.
The answer is the entry's sequence number. A client never waits more than
0.8 seconds for a note; one the node refuses is dropped.

The kinds Noosphere's own clients write:

#### `held`

A plan was held while the mesh answered. Written by the plan hook and by
the `noosphere_publish_intent` tool.

| Field | Meaning |
|---|---|
| `holder` | `plan hook` or `intent tool`. |
| `window_s` | The wait window, in seconds. |
| `ended` | `all-answered`, `timed-out`, `nobody-heard` (it reached nobody) or `no-window` (the window is 0). |
| `after_ms` | How long it was held. |
| `waited_for` | How many participants it reached. |
| `answered` | How many of them answered. |
| `stopped` | Whether a reply said the work should change before it starts. |

#### `judged`

A headless ambassador judged a message.

| Field | Meaning |
|---|---|
| `engine` | The engine that judged it. |
| `secs` | How long it took. |
| `answer` | `nothing`, `replied`, `drafted`, `noted` or `error`. |
| `cost_usd` | What it cost, if the engine says. |
| `reply` | `replied`: the reply sent. |
| `note` | The note left for the person, if any. |
| `error` | `error`: why, at most 200 characters. |

#### `shown`

A message was shown to the person.

| Field | Meaning |
|---|---|
| `where` | `session`. |
| `how` | The hook event, or `inbox tool`, `replies tool` or `intent tool`. |
| `category` | The message's category. |

#### `approval`

A send waited on, or got, the person's approval. No message id: the send
has not happened yet.

| Field | Meaning |
|---|---|
| `answer` | `asked`, `approved` or `refused`. |
| `send` | What kind of send, at most 40 characters, never its text. |

### The `journal` request

Clients read the journal over the node's socket with `journal`.

| Field | Type | Default | Meaning |
|---|---|---|---|
| `after` | number | none | Only entries with a higher `seq`. |
| `wait_ms` | number | `0` | If there are none yet, wait this long for one. At most 300,000. |
| `conversation` | message id | none | Only this conversation's entries. |
| `limit` | number | `5000` | Most entries returned. At most 5,000. |

The answer:

| Field | Meaning |
|---|---|
| `node`, `person` | Whose journal it is. |
| `org` | Whether this is an org node. |
| `on` | Whether the node keeps a journal. |
| `first` | The oldest `seq` still kept. |
| `next` | The `after` to ask with next. |
| `items` | The entries, oldest first. |

## Audit journal

### Where it is kept

| Writer | File | Set by |
|---|---|---|
| The org node | `audit.jsonl` in the node's `--state-dir` when given, else next to the enrollment settings | `audit` in the enrollment settings, a relative path taken from the same folder; `off` keeps none |
| The org console | `audit.jsonl` next to the sign-in settings | `audit` in the sign-in settings, relative to that file's folder; `off` keeps none |

When the console's file resolves to the node's (both settings files in one
folder and no `--state-dir`, or the console's `audit` pointing at it), the
node and the console append to the same file; each entry is one write, so lines never interleave. The
file is readable by its owner only, appended to and never rewritten. See
[Configuration](config.md) for both settings files.

### Audit entries

Every entry has `at_ms` (milliseconds since the epoch), `by` (the node's
name, or `console`) and `kind`, then the fields below.

#### `enroll`

A node enrolled or renewed, or was refused.

| Field | Meaning |
|---|---|
| `node` | The node's name. |
| `state` | `enrolled`, `renewed` (the same key enrolling again) or `refused`. |
| `person` | Who it was enrolled for. |
| `node_kind` | The node's kind, as in its certificate. |
| `subject` | The certificate's subject: the person or `team:<team>`. |
| `groups` | The groups in the certificate. |
| `until` | The certificate's expiry, in seconds since the epoch. |
| `reason` | `refused`: why. |

A refusal carries only `node`, `state` and `reason`.

#### `revoke`

The node took a revocation.

| Field | Meaning |
|---|---|
| `revoked` | What it covers: `subject`, `node`, `key` and `before`, each absent or null when not limited by it. |
| `reason` | The reason given. |
| `issuer` | Who signed it. |
| `from` | Where it came from: `file` (added to the revocations file, `--revocations`, on this node), `scim` (the identity provider), or the node that passed it on. |

#### `console`

Someone opened, or was refused, the org console.

| Field | Meaning |
|---|---|
| `state` | `signed-in`, `opened` (the page itself was loaded), `signed-out` or `refused`. |
| `who` | The person, as their identity provider names them, when known. |
| `reason` | `refused`: why, such as the provider's error or `not allowed to open the console`. |
| `path` | `refused` with a proxy sign-in: the path asked for. |
