# Trace a conversation

`noosphere trace` prints what happened to one conversation, as this node's
journal recorded it: who was checked and how they scored, where it was passed
on, who fetched the plan, who collected it and who answered. It is the
command-line form of a conversation in [the console](console.md).

## Trace one

Give it the id of any message in the conversation: the intent's id, as
`noosphere intent` printed it, or a reply's.

```sh
noosphere trace <id>
```

```
Conversation <id>
  intent from bob: Add retry with backoff to refund calls
  began 2 min ago

  +   0.000 s  intent from bob to the mesh; delivered here to alice; the plan stays here until someone matches
  +   0.001 s  checked: alice 0.62, heard it (same repo: acme/payments; shared terms: refund)
  +   0.004 s  passed on to org; reached carol/desk
  +   0.310 s  plan fetched by carol/desk
  +   1.200 s  alice collected <id> (ambassador)
  +   8.400 s  alice's ambassador judged it with claude in 7.2 s, $0.034: replied with <reply id>
```

The scores and names above are an example. Each line is one journal entry,
timed from the first. What you can see depends on where you run it: each node
journals what it did, so the sender's node shows where the plan went, and a
receiver's node shows its own check and who collected it there.

`--json` prints the entries as they are, for scripts.

### What the lines mean

| Line starts | Written by | Says |
|---|---|---|
| `intent from …` | the node | who published it, what was delivered on this machine, and whether the plan went with it |
| `checked:` | the node | each participant considered here: score, outcome (heard it, below its threshold, left out by its own rule, over its hourly budget) and reasons |
| `passed on to …` | the node | which linked nodes it went to, and where someone heard it |
| `… refused, passed on by …` | the node | a message in this conversation that a linked node passed on and this node refused, such as a reply from a node missing from its trust list |
| `… waits: …; dropped 10 min later unless …` | the node | a message a linked node offered that this node cannot take yet, and what would let it |
| `… dropped after waiting` | the node | one it stopped asking for |
| `… came in from …` | the node | a message from another machine: from where, through which node, delivered to whom |
| `plan fetched …` | the node | which machine fetched the plan, or why it was refused |
| `… collected …` | the node | which participant took it, and through which seat |
| `… held the plan …` | a hook or the MCP server | how long the plan waited, how the hold ended, and whether the plan ran |
| `… judged it …` | an ambassador | engine, seconds, cost, and what it answered |
| `… shown to …` | a hook or adapter | where a person was shown a finding |
| `…: … waits for its person's approval` | the MCP server | a send asked, approved or refused, never its text |

The full list of entry kinds and their fields is in
[Journal and audit entries](../../reference/journal.md).

## Recent messages

```sh
noosphere messages                         # the last 20, newest first
noosphere messages --category intent --limit 50
```

Each line has the message's id, its age, its category, who sent it to whom,
who has collected it, and its gist. Use an id from here with `noosphere
trace`. `--json` prints the full messages.

## The journal

Each node keeps a journal on disk next to its key
(`~/.config/noosphere/node-key.journal.jsonl`), one line per event, for
seven days by default. It holds ids, scope, scores, reasons, timings and
kinds, never message text; the text stays in the node's message store. Both
`noosphere trace` and the console read it through the node.
`noosphere node --journal off` keeps none (`trace` then says so) and
`--journal-days` sets how long it keeps; see
[`noosphere node`](../../reference/cli.md#noosphere-node). Every kind of
entry and its fields are in
[Journal and audit entries](../../reference/journal.md#journal).

A node linked to an org node also reports counts from its journal; see
[Three ways out](../../concepts/observability.md#three-ways-out).

<strong class="st">Not built.</strong> `noosphere watch` (the journal as it
happens) and `noosphere status` (one line for a status bar), which the design
names; until then, use the console or `noosphere trace`. Also not built: the
OpenTelemetry export, and `door` entries from adapters. See
[Not built yet and open questions](../../project/roadmap.md).
