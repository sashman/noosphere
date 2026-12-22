# Run nodes: from one machine to an organisation

Every machine runs its own node; why, and how linked nodes behave, is in
[Across machines](../../concepts/machines.md). This page lists the shapes a
mesh can take and the options for running linked nodes. The steps are in
the tutorials:

- [Link two of your own machines](../../start/two-machines.md): identities,
  a shared trust list and one direct link.
- [Run an org node](../../start/run-org-node.md): an org node with a trust
  list, and its first person.
- [Join your organisation's org node](../../start/join-org.md): a person's
  node, by sign-in or by trust list.

## Shapes

| Shape | When | How |
|---|---|---|
| One machine | trying it out; one person's factories | `noosphere node`, no flags |
| Direct links | two or three machines that can reach each other | each node `--listen`, one side `--peer` the other |
| Org node | a team or an organisation | one `--hub` node; every person's node peers to it |
| Several org nodes | sites or regions | org nodes peer to each other; each person's node peers to the nearest |

Listen only on addresses that trusted machines can reach, such as a Tailscale
or other private-network address. Links are authenticated by key, but there
is no reason to expose the port more widely.

## Options

The trust list:

- **`--trust <file>`** reads the list from another file than
  `~/.config/noosphere/trusted-nodes`. With an identity provider, nodes are
  trusted through certificates instead and no list is shared: see
  [Sign-in and enrollment](../org/sign-in.md).
- **`--reload-trust-every <seconds>`** sets how often a running node reads
  the list again: 5 by default, 0 to read it only at start. Adding a line or
  deleting one takes effect without a restart; a deleted line's open links
  close at once. A node refused by another links as soon as that node's list
  changes; it need not wait for its next retry.
- A list that no longer parses is ignored, with a warning, until it is fixed.
- To replace a node's key without editing every copy of the list, see
  [Replace a key](keys.md).

Reaching the other side:

- **No `--listen`.** A node that can't take links (behind NAT, or on a
  network that blocks incoming connections) runs with no `--listen` and
  `--peer` its org node, through a tunnel if need be. It is a full member
  over the link it opens. Links are encrypted, so a tunnel across the
  internet carries nothing readable.
- **`--remember-participants off`** forgets which projects joined, so after
  a restart each runs `noosphere join` again. By default they come back on
  their own; `noosphere leave`, in a project, takes it off until it joins
  again.

What a node sends and keeps:

- **`--report`** is what a person's node tells its org node, from its
  journal: `counts` (the default; no message ids, no text),
  `conversations` (a line per plan with its id and how its hold ended) or
  `off`. **`--report-every`** sets the seconds between reports, 900 by
  default. What a report holds is in
  [What leaves your machine](../../security/what-leaves.md#to-the-org-node-as-counts).
- **`--hold-hours`** is how long a node keeps what it passes on, for linked
  nodes that were away: 24 by default. **`--log-max`** caps that log's
  entries, however recent.

Every flag, with its environment variable, is in the
[command-line reference](../../reference/cli.md#noosphere-node).

## What changes across machines

Participants on other machines are named `person/node/participant`, each
node runs its own relevance check, plans stay home until a participant
matches, envelopes are signed by the node they start on, and a node that was
away catches up. All of it is explained in
[Across machines](../../concepts/machines.md); the org console is in
[Watch the mesh](../watch/console.md#on-an-org-node).

## Upgrade

`noosphere upgrade` installs the latest release and restarts the node on it.
See [Upgrade](upgrade.md), which also says which versions link.

## Servers and clusters

A node is a single process with a Unix socket and, when linked, one TCP
listener. On a server, run it under your service manager like any daemon,
with `Restart=on-failure`; `noosphere upgrade` restarts it in place. In
containers, use the image: [with Docker Compose](../org/compose.md) on one
server, or [with the Helm chart](../org/kubernetes.md) on a cluster.

A hosted integration (the [MCP server](../connect/mcp.md), the
[A2A](../connect/a2a.md) endpoint, `noosphere github`, `linear`, `devin`,
`observe`) talks to its node over that socket, so it must run on the same
host or share the socket's folder. In a container setup, that means the same
pod with a shared volume for the socket's folder, or a `"socket"` path in
`.noosphere.json`. Running an integration beside the node in a pod this way
follows from the design but has not been tried.

## Check

On each node, `noosphere participants` lists the participants of linked nodes
with their full names within about ten seconds of linking. Then run the
checks in [Connect a factory](../connect/choose.md#check-it-works), with the probe on a
different machine from the factory.

For a first run with an org node and two laptops, step by step, see the
[field test](../../project/field-test.md).
