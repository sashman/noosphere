# Run nodes: from one machine to an organisation

Every machine runs its own node. Sessions, adapters and ambassadors only ever
talk to the node on their own machine, over its Unix socket, so nothing about
an integration changes when the mesh spans machines. For guided first runs,
see [Link two of your own machines](../../start/two-machines.md),
[Run an org node](../../start/run-org-node.md) and
[Join your organisation's org node](../../start/join-org.md). How it works is in
[Across machines](../../concepts/machines.md).

## Shapes

| Shape | When | How |
|---|---|---|
| One machine | trying it out; one person's factories | `noosphere node`, no flags |
| Direct links | two or three machines that can reach each other | each node `--listen`, one side `--peer` the other |
| Org node | a team or an organisation | one `--hub` node; every person's node peers to it |
| Several org nodes | sites or regions | org nodes peer to each other; each person's node peers to the nearest |

Listen only on addresses that trusted machines can reach, such as a Tailscale
or other private-network address. Links are also authenticated by key (below),
but there is no reason to expose the port more widely.

## 1. Give every node an identity

On each machine:

```sh
noosphere identity --name laptop --person alice
```

This creates the node's key pair in `~/.config/noosphere/node-key` (if it isn't
there yet) and prints the node's line:

```
ImSUwcPG/17c4TzRong9+ZOc8iZwBQVbs3lh2+Ng7v4 alice laptop
```

For an org node, add `--hub`, which appends `org` to its line. Keep its key
separate if it shares a machine with a person's node:

```sh
noosphere identity --hub --name org --person platform --key-file ~/.config/noosphere/org/node-key
```

## 2. Share the trust list

With an identity provider, nodes can be trusted through it instead, and no
list is shared: see [Sign-in and enrollment](../org/sign-in.md).

Collect every node's line into `~/.config/noosphere/trusted-nodes` on every
machine (or point to another file with `--trust`). A node refuses a link from
any key that is not on its list under the name it claims. Distribute the list
any way you already distribute config; it holds only public keys.

A running node reads the list again every 5 seconds (`--reload-trust-every`,
0 to read it only at start). To add a node, add its line to every copy; to
remove one, delete its line, and its open links close at once. No node needs
a restart. A list that no longer parses is ignored, with a warning, until it
is fixed. A node refused by another links as soon as that node's list
changes; it need not wait for its next retry.

To replace a node's key without editing every copy of the list, see
[Replace a key](keys.md).

## 3. Run and link

```sh
# org node
noosphere node --hub --name org --person platform \
  --key-file ~/.config/noosphere/org/node-key --listen 100.64.0.1:7477

# each person's node
noosphere node --name laptop --person alice --peer 100.64.0.1:7477
```

Only one side of a link needs `--peer`: a link carries requests both ways,
whichever node opened it. If both sides name each other, they keep one link.
Without an org node, every node needs a link to every other node.

A node that can't take links (behind NAT, or on a network that blocks
incoming connections) can run with no `--listen` and `--peer` its org node,
through a tunnel if need be. It is a full member over the link it opens: other
nodes list its participants, fetch its plans, count what they send it, and
the org node catches up on what it published while the org node was down.

Links are encrypted (Noise, with the node keys on the trust list), so a tunnel
across the internet carries nothing readable. Every node must run 0.2 or
newer: an older node that tries to link is told to upgrade.

A node remembers which projects joined it, next to its key, so after a
restart they are on the mesh again without `noosphere join`
(`--remember-participants off` to forget them). `noosphere leave`, in a
project, takes it off until it joins again.

## What changes across machines

- **Each node reports counts to its org node.** Every 15 minutes in which its
  participants did something, a person's node sends its org node what it
  counted from its journal: plans announced, reached, answered and stopped;
  findings received, accepted, declined and late; how fast each door answered.
  The report holds no message ids and no text (`--report counts`, the
  default). `--report conversations` adds a line per plan with its id and how
  its hold ended; `--report off` sends nothing; `--report-every` sets the
  seconds between reports. Reports go only to org nodes.
- **The org node has a console too.** `noosphere console` on the org node's
  machine shows the org scope: every plan that crossed it with its scope and
  what happened to it, never a finding's text, a score or a reason; the counts
  nodes reported; every linked node, including those where nobody has opted in.
- **Names.** Participants on other machines are shown as
  `person/node/participant` (`alice/laptop/payments`).
- **Plans stay home until they match.** By default another machine receives an
  intent's summary, repo, paths and topics. Its plan is fetched only when a
  participant there matches (`share-plans: on-match`; `full` sends everything,
  and `never` keeps the plan on its own machine even on a match).
- **Every receiver decides.** Each node runs its own relevance check against
  its own participants' settings.
- **Signed.** The node an envelope starts on signs it, and every receiver
  checks the signature against the trust list, so a relay can pass a message
  on but not change it.
- **Catch-up.** A node that was away gets what it missed in the last day
  (`--hold-hours`, default 24). Each node keeps that log and its message
  store on disk next to its key, so a restart neither loses nor repeats
  messages. `--log-max` caps the log's size.

## Upgrade

`noosphere upgrade` installs the latest release and restarts the node on it.
See [Upgrade](upgrade.md), which also says which versions link.

## Servers and clusters

A node is a single process with a Unix socket and, when linked, one TCP
listener. On a server, run it under your service manager like any daemon. A
hosted integration (the [MCP server](../connect/mcp.md), the [A2A](../connect/a2a.md) endpoint,
`noosphere github`, `linear`, `devin`, `observe`) talks to its node over that
socket, so it must run on the same host or share the socket's folder. In a
container setup, that means the same pod with a shared volume for
`$XDG_RUNTIME_DIR/noosphere/`, or a `"socket"` path in `.noosphere.json`. This
layout follows from the design but hasn't been tested on Kubernetes yet.

## Check

On each node, `noosphere participants` lists the participants of linked nodes
with their full names within about ten seconds of linking. Then run the
checks in [Connect a factory](../connect/choose.md#check-it-works), with the probe on a
different machine from the factory.

For a first run with an org node and two laptops, step by step, see the
[field test](../../project/field-test.md).
