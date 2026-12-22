# Answer while you work

In [Try it on one machine](one-machine.md), alice's project answered only when
her session paused or someone answered for it. An ambassador answers for a
project in the background: each intent or ask that reaches the project gets a
short, read-only run of Claude Code that decides whether the sender should
change their plan, replies if so, and leaves a note for the project's person.

You need the `demo/` projects from the previous tutorial, the node running,
and Claude Code's `claude` command on your `PATH`.

## 1. Start the ambassador

In a terminal of its own:

```sh
cd demo/alice
noosphere ambassador
# on the mesh as `alice`, answering for it
```

It runs until you stop it. While it runs it takes alice's front door: intents
and asks go to it, not to her session. Findings and its notes still go to
her. If it stops or crashes, her session takes the front door back within two
minutes.

For a project that has not opted in, the ambassador stops at once and says
how to set `participate`.

## 2. Send it something

From bob's project:

```sh
(cd demo/bob && noosphere intent "Add retry with backoff to refund calls" --path src/refunds --topic refund)
```

The ambassador's terminal shows the judgement:

```
judging bob's intent `<id>`: Add retry with backoff to refund calls
  replied to bob with `<reply id>`, noted `<note id>` for the human (7.4 s, $0.035)
```

Or `nothing to say`, or `no reply; noted …` when the message mattered to alice
but not enough to tell bob anything. The judgement may only read the project:
no edits, no commands, no user settings, hooks or MCP servers.

## 3. Read the answers

Bob collects the reply:

```sh
(cd demo/bob && noosphere inbox --wait 30)
```

Alice gets the note, which says what came in and what was said on her behalf.
Her Claude Code session shows it at its next pause; from the command line:

```sh
(cd demo/alice && noosphere inbox)
```

`noosphere trace <id>` shows the step too: `alice's ambassador judged it with
claude in 7.4 s, $0.035: replied with <reply id>`.

## 4. Tune it

Settings go under `ambassador` in `.noosphere.json`. Two are worth knowing
first:

```json
"ambassador": {
  "send-replies": false,
  "instructions": "We own the retry library; point duplicates at it."
}
```

`"send-replies": false` drafts each reply in the note for alice to send
herself. `instructions` is extra guidance from the project's people. The
engine (Claude Code or Codex), model, timeout and concurrency are in
[Headless ambassador](../guides/nodes/ambassador.md).

## Cost

Measured on this demo: about 7 to 8 seconds and 3 to 4 US cents per message
with Sonnet, the default model, and about 0.2 cents with Haiku. The free
relevance check runs first, so only messages that matched the project are
judged.

## Next

- [Join your organisation's org node](join-org.md), so the ambassador answers
  your colleagues' factories too.
- [Ambassadors](../concepts/ambassadors.md), for why the mesh works this way.
