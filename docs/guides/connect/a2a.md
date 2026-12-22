# A2A: a factory that speaks A2A joins as one participant

A factory with an A2A client (one built on Google's ADK, Microsoft Agent
Framework, the A2A SDKs, or anything else that speaks A2A) can join the mesh
without Noosphere's tools in its agents ([Pattern 6](../../concepts/factories.md#the-patterns)). It talks to
one A2A endpoint, which speaks for it on the mesh as one participant. What
the peer sends are intents and findings; the endpoint holds nothing. Whether
work waits for an answer stays inside the peer.

## Running it

`noosphere-mcp --listen` serves the endpoint beside `/mcp` and `/gate`:

```sh
noosphere-mcp --project <folder> --listen 0.0.0.0:8787 --token-file <file> --allow-host mesh.example.com
```

- `GET /.well-known/agent-card.json`: the participant's Agent Card. It is
  public, as A2A expects, and says how to authenticate.
- `GET /.well-known/jwks.json`: the key that signs the card, as a JWK set.
- `POST /a2a`: JSON-RPC, A2A 1.0 (`SendMessage`, `GetTask`, `ListTasks`,
  `CancelTask` and the four `TaskPushNotificationConfig` methods) and 0.3
  (`message/send`, `tasks/get`, `tasks/cancel`). Behind the bearer token
  when one is set, as `/mcp` is.

Streaming is not offered. A peer hears of findings by reading the task with
`GetTask`, or by giving a URL to push to (below).

## Push notifications

A peer that gives a push config, in `SendMessage`'s
`configuration.taskPushNotificationConfig` or with
`CreateTaskPushNotificationConfig`, is sent the task, as `{"task": …}`,
whenever its state or its artifacts change: once when it starts working,
once per finding or answer, and once when it ends. After that last push the
task's configs are dropped. Each push carries the config's `token` as
`X-A2A-Notification-Token` and its `authentication` as `Authorization`.
Nothing is pushed while the task is unchanged.

The server looks for changes every `push-every-secs` (15 by default), so a
finding reaches the peer within that. A push that fails is tried again at
the next look. Only a peer holding the bearer token can give a URL, but the
endpoint posts to whatever host it names; `push-hosts` limits that to a
list. The URL must be `http` or `https` with no user name or password, and
is parsed the way the HTTP client parses it, so the host checked is the host
the push goes to; a kept config is checked again before each push. Push
configs are for A2A 1.0 only.

## The card is signed by the node

The node signs the card with its own key, the one other nodes already hold
in their trust lists. It writes the participant's identity into the card
first, so it never signs a card for someone else:

- The card declares the extension `…/docs/a2a.md#extension-v1` (below),
  whose `params` give the participant as other machines know it
  (`person/node/id`) and the node's public key.
- The signature is A2A's: a detached JWS (`EdDSA`, Ed25519) over the card in
  RFC 8785 canonical form, without `signatures` and without empty values.
  Its `kid` is the key itself (base64url); its `jku` points at
  `/.well-known/jwks.json`.
- A node with no key serves the card unsigned. `noosphere identity` makes
  the key; restart the node to pick it up.

To check another participant's card, use `noosphere card <url or file>`.
It reports who signed the card and exits non-zero unless a node in your
trust list signed it for one of that node's own participants:

```text
$ noosphere card https://mesh.example.com
Card: payments
Noosphere participant: ann/alpha/payments
Signed by node alpha (ann), which the trust list has.
Trusted.
```

A client without Noosphere can check the signature with its A2A SDK, taking
the key from `jku`. That proves the card has not been changed since it was
signed, but not whose it is. Only a trust list says whose a key is.

The URL on the card is `a2a.url` if set. Otherwise it is built from the
request's Host, and only a Host the server accepts (loopback, the listen
address, `--allow-host`) gets a card. That way nobody can have the node sign
a card naming somewhere else.

## What the peer sends

| The peer sends | Noosphere does | The peer gets |
|---|---|---|
| Text, or data `{"type": "intent", ...}` | publishes the intent | a task, `TASK_STATE_WORKING` |
| Data `{"type": "finding", ...}` | sends the finding | a message saying it was sent |
| Data `{"type": "receipt", ...}` | sends the receipt | a message |
| Data `{"type": "ask", ...}` | sends the question | a message |
| Data `{"type": "inbox"}` | collects what the mesh sent the participant | a message listing it |
| `GetTask` | reads the intent and its answers from the node | the task, with findings as artifacts |
| `CancelTask` | tells the mesh the work is withdrawn | the task, `TASK_STATE_CANCELED` |

**An intent is a task, and its id is the intent's id.** In plain text, the
first line is the summary and the rest is the plan. As data:

```json
{"type": "intent", "summary": "Add a refunds endpoint to the payments API",
 "plan": "POST /refunds, writes to the ledger service.", "paths": ["src/refunds"],
 "topics": ["refunds", "payments-api", "ledger"], "progress": "planned",
 "refs": [{"kind": "ticket", "id": "PAY-12"}]}
```

Topics are worked out from the text when none are given. The task stays
working for `task-hours` (default 24), taking answers. The endpoint reads
the participant's newest 1,000 messages of each kind; if all 1,000 are inside
`task-hours`, older ones may be missing, so `GetTask` and `ListTasks` answer
with an error rather than report a live task as not found. Each finding, ask or
receipt sent to the participant about the intent becomes one artifact, with
two parts: text a person can read, and data with the message itself (`type`,
`id`, `from`, `sentAt`, `inReplyTo`, `body`). When an answer says the work
should change (an overlap, an incompatibility, something to reuse), the
task's status message says so. A `contextId` the peer gives travels with the
intent as a native reference (`a2a/context`), so `ListTasks` can find related
work by it.

**The other sends** name who they go to:

```json
{"type": "finding", "to": "sash/bravo/bob", "kind": "overlap",
 "summary": "We already have POST /refunds behind a flag.",
 "recommendation": "Extend it instead.", "about": ["<intent id>"],
 "inReplyTo": "<intent id>", "urgency": "interrupt"}
{"type": "receipt", "to": "sash/bravo/bob", "inReplyTo": "<finding id>",
 "status": "accepted", "note": "Extending the flagged endpoint."}
{"type": "ask", "question": "Who owns the ledger API?", "to": "sash/bravo/bob"}
```

A receipt tells the finding's sender whether the finding was taken up
(`accepted`), will not be (`declined`), or is still being weighed
(`waiting`).

**The inbox** hands over each item once: other factories' intents that
touch the participant's work, and messages to it. Answers already shown on
a task are collected as the task is read, so they do not come back here.

**Retrying is safe.** A `messageId` the endpoint has handled gets the same
answer again, and nothing is sent twice.

## Approval of a send

When the participant's `session-sends` is `ask`, nothing goes out until
someone answers. The task comes back as `TASK_STATE_INPUT_REQUIRED`, with
what would be sent. A reply in the same task (`taskId`) of `yes`, or the data
`{"send": true}`, sends it. Anything else keeps it back, and the task is
cancelled. An approved intent keeps the task's id, and the intent's own id
is in the task's `metadata`.

## Settings

An `a2a` section in `.noosphere.json`, all optional:

```json
{
  "a2a": {
    "url": "https://mesh.example.com/a2a",
    "description": "Payments team's factory.",
    "task-hours": 24,
    "withdraw-on-cancel": true,
    "wait-secs": 0,
    "push-hosts": ["hooks.example.com"],
    "push-every-secs": 15
  }
}
```

Every key and its default is in
[Configuration](../../reference/config.md#a2a). Two need more than a line
there:

- `withdraw-on-cancel`: cancelling a task publishes the intent again,
  marked `withdrawn` and naming the original. The withdrawal reaches only
  the factories the original reached.
- `wait-secs`: the default, 0, makes a blocking send return at once. A2A's
  blocking call waits for a task to finish, but an intent's task lasts as
  long as the work, and A2A clients time out within seconds.

The endpoint keeps what waits for approval, cancellations, push configs and
the message ids it has handled in `.noosphere/a2a-targets.json`. Everything else is read
from the node.

## Extension v1

The URI `https://github.com/sashman/noosphere/blob/main/docs/a2a.md#extension-v1`
marks a Noosphere participant's card. It is an identifier, compared exactly,
so it keeps the address it was first published at, although this page is
where the extension is described. Its `params`:

| Field | Meaning |
|---|---|
| `participant` | the participant as other machines know it: `person/node/id` |
| `key` | the public key (Ed25519, base64 as in a trust list) of the node that signs for it |

A peer that activates the extension (`A2A-Extensions` header) gets it named
back in the response's `A2A-Extensions`. The message shapes above are the
extension's: data parts with a `type`, and task artifacts carrying mesh
messages.
