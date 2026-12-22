# Replace a key

Each node has a key pair in `~/.config/noosphere/node-key`, or wherever
`--key-file` points. It is made the first time one of `noosphere identity`,
`noosphere enroll` or a linked `noosphere node` (one with `--listen` or
`--peer`) finds none there. Other nodes trust it through their trust list or
through a certificate ([Trust and identity](../../concepts/identity.md)).
This page is about replacing that key: on a schedule, after a laptop is
reimaged, or when you suspect it was copied.

## With a trust list: rotate

On the node whose key you replace, stop the node and run:

```sh
noosphere identity --rotate
```

Give it the same `--key-file`, `--name` and `--person` the node runs with
(and `--hub` for an org node). It needs an existing key: with none it stops
with `… holds no key to replace`. It prints:

```
Replaced the key in /home/alice/.config/noosphere/node-key; the change is recorded in /home/alice/.config/noosphere/node-key.key-changes.jsonl.
Restart the node. Nodes that trust the old key take the new one when it links;
the new line for trust lists is:
Kd2mV8x0Pq5Ws3Yb7Nc1Ft4Hj6Lz9Ra2Ue5Gi8Ko0Mn alice laptop
```

It makes a new key pair and a record saying the node's key is now the new
one, signed with both the old key and the new, and keeps that record next to
the key. Start the node
again. The nodes it links to that trust the old key take the new one, and
an org node passes the change on to every node linked to it, so nobody edits
a trust list. Each node keeps the changes it took in `<trust list>.changes`,
next to its list (in `--state-dir`, when given), and refuses the old key from then on. Update the copies
of the list when it suits you; the new line is what `noosphere identity`
prints.

Changes chain: a key replaced twice is followed through both changes, in any
order they arrive. A node that was away when the change went round gets it
the next time it links.

### What rotating cannot do

<strong class="st">Limit.</strong> A replaced key cannot take back a stolen
one: whoever holds the old key can sign a change too.

If two different changes of one key arrive, every node that sees both refuses
that node until a person fixes the list and the changes file. For a key you
believe was stolen, don't rotate: delete its line from every copy of the trust
list (links on it close at once), make a new key, and add the new line.

To take no changes at all, start nodes with `--take-key-changes off`, and
replace lines by hand.

<strong class="st">Not built.</strong> A trust list signed by an organisation
admin key, so that a lost or stolen key can be replaced without editing every
copy and a stolen key cannot replace itself. See
[Not built yet and open questions](../../project/roadmap.md).

## With sign-in: enroll again

Key changes apply only to nodes in a trust list. A node trusted through a
certificate gets a new key by enrolling again. Stop the node, move
`node-key` (the key pair) and `node-key.cert` aside, and run
`noosphere enroll --org <org node>`: it makes a new key pair, since there is
none, and gets a certificate for it. Then start the node. The
newer certificate for the same node name replaces the older one everywhere.
A node name belongs to one person or team at a time, so enrolling the same
name again as yourself is allowed.

For a stolen key under sign-in, revoke it: `noosphere cert revoke --key
<stolen key>`. See [Revoke access](../org/revoke.md).

## Check

- Every node linked to the rotated one logs `took a new key` with its name.
- `noosphere participants` lists its projects again within about ten seconds
  of the restart.
- A node that logs a key conflict refuses the rotated node until the list
  and its `.changes` file are fixed by hand.
