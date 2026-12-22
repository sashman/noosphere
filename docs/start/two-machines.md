# Link two of your own machines

Two or three machines that can reach each other can link directly, with no
org node. Here alice links her `laptop` and her `desk`, so a project on one
hears a project on the other. For more machines, or a team, an
[org node](run-org-node.md) is simpler: without one, every node needs a link
to every other.

You need Noosphere [installed](install.md) on both machines, and an address on
`desk` that `laptop` can reach, such as a Tailscale address. The examples use
`100.64.0.2` for `desk`.

## 1. Give each machine an identity

On `laptop`:

```sh
noosphere identity --name laptop --person alice
# ImSUwcPG/17c4TzRong9+ZOc8iZwBQVbs3lh2+Ng7v4 alice laptop
```

On `desk`:

```sh
noosphere identity --name desk --person alice
# Hx7pW2v9Lr3Kc0Qn5sYt8bZe1uJ4gA6dF9iM2oP7qRw alice desk
```

Each makes the node's key pair in `~/.config/noosphere/node-key` and prints
the node's line: its public key, the person and the node's name.

## 2. Trust each other

Put both lines in `~/.config/noosphere/trusted-nodes` on both machines:

```
ImSUwcPG/17c4TzRong9+ZOc8iZwBQVbs3lh2+Ng7v4 alice laptop
Hx7pW2v9Lr3Kc0Qn5sYt8bZe1uJ4gA6dF9iM2oP7qRw alice desk
```

A node refuses a link from any key that is not on its list under the name it
claims.

## 3. Run and link

On `desk`, listen on the private address:

```sh
noosphere node --name desk --person alice --listen 100.64.0.2:7477
```

On `laptop`, dial it:

```sh
noosphere node --name laptop --person alice --peer 100.64.0.2:7477
```

Only one side needs `--peer`: a link carries requests both ways, whichever
node opened it. `laptop` needs no `--listen`, so it can be behind NAT. Both
logs say `linked`; `desk` also logs `link accepted`.

## 4. Check

On either machine, within about ten seconds:

```sh
noosphere participants
```

lists the other machine's projects as `alice/desk/<participant>` or
`alice/laptop/<participant>`. Then repeat the intent from
[Try it on one machine](one-machine.md) with `alice` on `laptop` and `bob` on
`desk`. Alice sees the intent from `alice/desk/bob`. By default only its
summary, repo, paths and topics crossed to `laptop`; the plan followed
because someone there matched.

## A third machine

Add its line to every copy of the list (each node reads it again within 5
seconds) and give it a `--peer` to each of the others, or have it listen and
let them dial it. Past three machines, run an [org node](run-org-node.md).

## Next

[Run nodes](../guides/nodes/linking.md) covers every shape and the options
for reloading, catching up and reporting; [Across
machines](../concepts/machines.md) explains what changes when the mesh spans
machines.
