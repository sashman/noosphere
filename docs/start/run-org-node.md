# Run an org node

This page is for the person who links a team. An org node is a node run with
`--hub`: it passes on what each linked node sends to the others, so each
person's node needs only one link, to it. It also keeps the organisation's
view of the mesh: what crossed it, and the counts each node reports.

For a small team, a trust list is enough and this page is all you need. For an
organisation with an identity provider, finish this page, then turn on
sign-in (step 7).

## 1. Pick an address

The org node listens on one TCP port. Pick an address that only your team's
machines reach: a Tailscale or other private-network address, such as
`100.64.0.1`, or a host name on your VPN, such as `org.example.com`. Links are
encrypted and authenticated by key, but there is no reason to expose the port
more widely. People's nodes only dial out to it, so their machines need no
open port.

The examples use `100.64.0.1:7477`, reachable as `org.example.com:7477`.

## 2. Make the org node's identity

On the machine that will run it:

```sh
noosphere identity --hub --name org --person platform \
  --key-file ~/.config/noosphere/org/node-key
# 9mA0Fv2kQ+1nI1oQ7yJ0cX4kq0F0q0bV0e7mJbqk1jQ platform org org
```

`--hub` adds `org` to the end of the line, which tells other nodes this is the
node that may pass on what is addressed to others. A separate `--key-file`
keeps it apart from your own node's key if they share a machine. Everything
the org node keeps (its message store, journal, relay log) goes next to that
key.

## 3. Collect the trust list

Ask each person to install Noosphere and run `noosphere identity --name
<machine> --person <them>`, and to send you the line it prints. Put the org
node's line and every person's line in one file:

```
9mA0Fv2kQ+1nI1oQ7yJ0cX4kq0F0q0bV0e7mJbqk1jQ platform org org
ImSUwcPG/17c4TzRong9+ZOc8iZwBQVbs3lh2+Ng7v4 alice laptop
Q3c1H4x6sKpY2b5lZ8w0rT7uE9iN1oM4aD6fG8hJ2kL bob desk
```

Save it as `~/.config/noosphere/trusted-nodes` on the org node's machine (or
anywhere, with `--trust <file>`), and send the same file to everyone. Every
node needs every line: a message is signed by the node it started on, and a
node refuses one from a node it has no line for. The file holds only public
keys.

To add someone later, add their line to every copy. To remove someone, delete
their line; their links close at once. A running node reads its list again
every 5 seconds, so nobody restarts.

## 4. Start the org node

```sh
noosphere node --hub --name org --person platform \
  --key-file ~/.config/noosphere/org/node-key --listen 100.64.0.1:7477
```

It logs `node listening` and `listening for links`. If you also run your own
node on this machine, give the org node a socket of its own with
`--socket`, and pass the same `--socket` to commands meant for it.

On a server, run it under your service manager like any daemon, with
`Restart=on-failure`. `noosphere upgrade` restarts it in place. Where
containers run, use the image instead: with Docker Compose on one server
([Run the org node with Docker Compose](../guides/org/compose.md)), or with
the Helm chart on a cluster
([Run the org node on Kubernetes](../guides/org/kubernetes.md)).

## 5. Link the first person

On alice's machine, with the trust list in place:

```sh
noosphere node --name laptop --person alice --peer org.example.com:7477
```

The org node logs `link accepted` with `alice`; hers logs `linked`. Within
about ten seconds, `noosphere participants` on each machine lists the other
machines' projects as `person/node/participant`.

## 6. What to hand people

People follow [Join your organisation's org node](join-org.md). Give them:

| Trust | What to give |
|---|---|
| Trust list | the org node's address and the trust list file, with its line count so they can check nothing was lost in copying |
| Sign-in | the org node's address and the organisation's public key (the `org-ca` line) |

## 7. For an organisation: turn on sign-in

A trust list names every key, which does not scale to an organisation and
does not notice when someone leaves. With sign-in, your identity provider
says who someone is, the org node signs a certificate for their node's key,
and SCIM or `noosphere cert revoke` cuts off someone who leaves. Start with
[Run it for an organisation](../guides/org/rollout.md), which gives the order
of work, then [Sign-in and enrollment](../guides/org/sign-in.md).

## 8. Look at the mesh

On the org node's machine:

```sh
noosphere console --open
```

It shows the organisation's scope: every plan that crossed the org node with
its scope and what happened to it, the counts nodes reported, and every
linked node, including those where nobody has opted in. Never a finding's
text, a score or a reason. The console listens on 127.0.0.1 only; on a
server, leave out `--open`, pick a port with `--port`, and forward it over
SSH. See [Watch the mesh](../guides/watch/console.md).

## Before you go wider

Before you link more than a test group, read
[What leaves your machine](../security/what-leaves.md) and work through the
[Security review checklist](../security/checklist.md).
