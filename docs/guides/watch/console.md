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

`--open` opens the page in your browser (`open` on macOS, `xdg-open`
elsewhere, with a hint if that cannot start); without it, open the printed
address yourself. It runs until you stop it.

- **On this machine only, behind a token.** It listens on 127.0.0.1, and
  the address carries a random token that changes each run; a request
  without it, or from another site, is refused. The checks are in
  [Local surfaces](../../security/local.md#the-console).
- **`--port`** picks the port; by default (`0`) it takes a free one.
  Neither `--port` nor `--open` goes with `--sign-in`, whose settings file
  says where the org console listens.
- **Another node.** `--socket` points it at a node on another socket, such as
  an org node on the same machine.

If the node stops, the page says `The node did not answer`; start the node
and reload.

## The views

The rail on the left lists the views: Needs you, Conversations, Mesh,
Noise, What left this machine and Health. What each answers, and for whom,
is in [Seeing the mesh](../../concepts/observability.md#the-console). In
Mesh, each line between two front doors bends through the org node that
passed the message on. Your own node shows all six views; an org node shows
four.

A [conversation](../../concepts/conversation.md) is one intent or ask and
everything that follows from it. An ask sent to one participant (`to` set)
is a conversation too: its row says `to` and who, instead of how many it
reached, and its answer shows under it. Its detail shows the hop through the
org node and says no relevance check ran, since it was sent by name; on the
receiving node it shows when the ask arrived there. An intent goes to the whole mesh.

Health lists messages a linked node offered that this node cannot take yet,
such as a reply from a node missing from your trust list, with the minutes
left before it is dropped. Add the sender's node line to your trust list
before then and the next catch-up takes it. Needs you lists such a message
too, with its minutes left, and counts it, since only you can add the line;
and a conversation whose reply is held back says "Reply held back" (or
"Reply dropped" after ten minutes) instead of "No answer yet", with the
reason under Held back in its detail. Health also says when the trust
list's file was edited into one the node refuses, such as a node name listed
twice: the node keeps the list it had until the file is fixed. Needs you
lists that as well.

What left this machine counts plans and direct asks apart. A plan leaves as
its interests, and its text only where someone matched; a question asked of
a participant on another machine goes to it whole, through the org node.
Said on your behalf lists what a session sent once you approved it, and what
your ambassador answered by itself.

Hover over a mark, a time, a column header
or a status word for its full id, the exact time or what it measures;
nothing on the page depends on hovering.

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
what crossed the org node and the counts people's nodes report, never a
finding's text, score or reasons (see
[Seeing the mesh](../../concepts/observability.md#the-console)). Needs you
and What left this machine are a person's views and are not shown; Health
also lists nodes linked where nobody has opted in. To let people open it
from their own machines, through your identity provider, see
[The org console](../org/console.md).

## The prototype

The same page, opened on its own, shows every view with sample data: the
[console prototype](https://sashman.github.io/noosphere/console.html), from
[`design/console.html`](https://github.com/sashman/noosphere/blob/main/design/console.html).
Its sample includes two direct asks, one answered and one whose reply Bob's
node holds back because Fay's node is not in his trust list, so Needs you,
Conversations, What left this machine and Health each show that case.

<strong class="st">Not built.</strong> Answering a finding from the console,
and telling a sender who did not match on other machines. See
[Not built yet and open questions](../../project/roadmap.md).
