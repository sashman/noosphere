# Watch the mesh

`noosphere console` serves a page on your machine that shows what your node
recorded, live: what needs you, every conversation your projects took part
in, who heard what and why. It reads the node's journal over the node's
socket, so the node gains no web server and nothing on the page leaves your
machine. It is read-only.

For one conversation at the command line, see
[Trace a conversation](trace.md).

## Start it

With the node running:

```sh
noosphere console --open
# The console is at http://127.0.0.1:43117/?t=…
# Read-only, on this machine only. Stop it with Ctrl-C.
```

`--open` opens the page in your browser; without it, open the printed address
yourself. It runs until you stop it.

- **On this machine only.** It listens on 127.0.0.1. `--port` picks the port;
  by default (`0`) it takes a free one.
- **Behind a token.** The address carries a random token that changes each
  run. A request without it, or whose `Host` or `Origin` is not the console's
  own, is refused, since a page on loopback is otherwise open to any site your
  browser visits.
- **No web fonts.** Served live, the page loads nothing from other sites.
- **Another node.** `--socket` points it at a node on another socket, such as
  an org node on the same machine.

If the node stops, the page says `The node did not answer`; start the node
and reload.

## The views

The rail on the left lists the views. Your own node shows all six; an org
node shows four.

| View | What it answers |
|---|---|
| Needs you | Findings waiting for your answer, sends waiting for your approval, and what your ambassador handled alone |
| Conversations | One row per plan; open one for a sequence diagram of what happened, and who heard it, with scores and reasons |
| Mesh | A ring of front doors grouped by machine, with a line for each pair that heard each other, bending through the org node that passed it on |
| Noise | Plans announced, how many reached another factory, got more than silence, or stopped a plan; and what people did with the findings |
| What left this machine | Which plan texts were read on which machines and why; what was said on your behalf |
| Health | The node, its links, each front door and how fast it answers |

A conversation is one intent or ask and everything that follows from it. Its
id is the first message's id. Hover over a mark, a time, a column header or a
status word for its full id, the exact time or what it measures; nothing on
the page depends on hovering.

## Open one conversation

Add `&c=<id>` to the address to open a conversation, by the id of any message
in it:

```
http://127.0.0.1:43117/?t=…&c=<id>
```

The id is what `noosphere intent` printed, or any id from `noosphere
messages` or `noosphere inbox`.

## On an org node

Run on the org node's machine, the console shows the organisation's scope:

- **Conversations and Mesh** from what crossed the org node, with a finding's
  kind and outcome but never its text, score or reasons.
- **Noise** from the counts people's nodes report every 15 minutes.
- **Health** from its links, the reports and the front doors listed to it,
  including nodes linked where nobody has opted in.

Needs you and What left this machine are a person's views and are not shown.
To let people open it from their own machines, through your identity
provider, see [The org console](../org/console.md).

## The prototype

The same page, opened on its own, shows every view with sample data: the
[console prototype](https://sashman.github.io/noosphere/console.html), from
[`design/console.html`](https://github.com/sashman/noosphere/blob/main/design/console.html).

<strong class="st">Not built.</strong> Answering a finding from the console,
and telling a sender who did not match on other machines. See
[Not built yet and open questions](../../project/roadmap.md).
