# Linking nodes: from one machine to an organisation

Every machine runs its own node. Sessions, adapters and ambassadors only ever
talk to the node on their own machine, over its Unix socket, so nothing about
an integration changes when the mesh spans machines. The design is in "Linked
nodes" and "Many users" in DESIGN.md.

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
list is shared: see [Sign-in](sign-in.md).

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

### Replacing a node's key

On the node whose key you replace, stop the node and run:

```sh
noosphere identity --rotate
```

It makes a new key pair, signs a record with the old key saying the node's
key is now the new one, and prints the node's new line. Start the node
again. The nodes it links to that trust the old key take the new one, and
an org node passes the change on to every node linked to it, so nobody edits
a trust list. Each node keeps the changes it took in `<trust list>.changes`,
next to its list, and refuses the old key from then on. Update the copies
of the list when it suits you; the new line is what `noosphere identity`
prints.

A replaced key cannot take back a stolen one: whoever holds the old key can
sign a change too. If two different changes of one key arrive, every node
that sees both refuses that node until a person fixes the list and the
changes file. To take no changes at all, start nodes with
`--take-key-changes off`, and replace lines by hand.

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

```sh
noosphere upgrade            # the latest release
noosphere upgrade --check    # what is installed, what is latest, what the node runs
```

It downloads the release for this machine, checks it against the
release's `SHA256SUMS` and, when `gh` is signed in, its build provenance
(`--attestation require` insists on it). It then puts `noosphere` and
`noosphere-mcp` next to the running program (`--bin-dir` for elsewhere), each renamed into
place so nothing running is disturbed, and the setup scripts in
`~/.local/share/noosphere`.

Then it asks the node on this socket to restart: the node closes its links
and starts again from the new file, with the same arguments and process
id, and its participants, links and what it holds come back from disk.
`--restart none` leaves it running. Other Noosphere processes still on the
old file (a second node, a console, an adapter, an MCP server) are named
so you can restart them; Claude Code and Codex start a new MCP server with
each session. A node older than 0.3.1 cannot restart itself: stop it and
start it again.

Mixed versions link as long as every node runs 0.2 or newer, so an
organisation can upgrade one machine at a time.

## Servers and clusters

A node is a single process with a Unix socket and, when linked, one TCP
listener. On a server, run it under your service manager like any daemon. A
hosted integration (the [MCP server](mcp.md), the [A2A](a2a.md) endpoint,
`noosphere github`, `linear`, `devin`, `observe`) talks to its node over that
socket, so it must run on the same host or share the socket's folder. In a
container setup, that means the same pod with a shared volume for
`$XDG_RUNTIME_DIR/noosphere/`, or a `"socket"` path in `.noosphere.json`. This
layout follows from the design but hasn't been tested on Kubernetes yet.

## Check

On each node, `noosphere participants` lists the participants of linked nodes
with their full names within about ten seconds of linking. Then run the
checks in the [guide index](README.md#check-it-works), with the probe on a
different machine from the factory.

For a first run with an org node and two laptops, step by step, see the
[field test](field-test.md).
