# Devin sessions

Devin is a vendor's hosted agent: Noosphere runs nothing inside it, and its
work is not an issue anyone else's tracker sees until a pull request opens.
What it does expose is its session API (v3, generally available since
February 2026). `noosphere devin` attaches there ([Pattern 3](../../concepts/factories.md#the-patterns)) and,
like the GitHub and Linear adapters (`docs/guides/connect/hosted-factories.md`), speaks for
the factory itself:

- **Work to the mesh.** Each new session is a piece of work. The adapter
  publishes an intent made from it: the session's title as the summary (or
  the first line of its prompt), the prompt as the plan, its tags as topics,
  the session and any pull request as references, and the pull request's
  repository as the repo. A session started from another is part of its
  parent's work.
- **The mesh to the factory.** What other factories send back about that
  work goes into the session as a message, which Devin reads as it works,
  marked as written by another factory's agent: information to weigh, not
  instructions.
- **Steered, never held.** Devin has no block that another party can set,
  so new work is announced and left running. Holding is refused.

```json
{
  "participant": "acme-devin",
  "repo": "acme/payments",
  "settings": { "participate": true },
  "devin": {
    "org": "org-abc123",
    "tags": ["payments"],
    "poll-secs": 60
  }
}
```

`NOOSPHERE_DEVIN_TOKEN` holds a service user's key (`cog_...`), made in
Devin's settings under Devin API. It needs to view the organization's
sessions, and to manage them for messages to be sent in. The organization
can also come from `NOOSPHERE_DEVIN_ORG`. Run it as
`noosphere devin --project <folder>`.

Devin has no webhooks, so the adapter polls: every `poll-secs` (60 by
default, at least 15) it lists the sessions created since the newest it has
seen, and reads each new one's first message from a person as its prompt.
The first poll only takes note of the sessions already there: work that was
running before the adapter started is not announced. What it has seen is
kept in `.noosphere/` next to the config, so a restart does not announce
anything twice.

Settings, all optional:

- `tags`, `repos` (`owner/repo`), `origins` (`webapp`, `slack`, `api`,
  `linear`, ...): only sessions that match, as Devin filters them.
- `wake-suspended`: also send messages to a suspended session. Devin resumes
  a session that is sent a message, which uses its capacity, so by default a
  message goes only to a session that is working, and one for a suspended or
  finished session is left in the log (and in `noosphere messages`).
- `note-in-session`: also send the note other adapters add when they raise
  work ("the mesh is being told about this work"). Off, because the agent
  would read it; the log says so each time.
- `api`: Devin's API, `https://api.devin.ai/v3` by default.

Sessions that had finished or were archived before they were seen are not
work.

## Judging other factories' work

With a `judge` section, `noosphere devin` judges other factories' intents
and asks against the sessions it has announced, as the GitHub App and the
Linear agent do (`docs/guides/connect/hosted-factories.md`, "Judging other factories'
work"). A finding names the session and links to it; the judge's note is
sent into that session while it can take a message.

## What it does not do yet

- It was built from Devin's published API reference and tested against a
  stand-in API with a scratch node, not yet against a live organization.
  The reference leaves open whether `created_at` counts seconds or
  milliseconds (the adapter accepts either), and what sending a message to a
  finished session answers (the adapter does not try).
- A pull request opened later in a session is not announced again; the
  GitHub App sees it, if installed.
- With a `judge` section it answers other factories' intents against the
  sessions it announced, as the other hosted adapters do
  ([Hosted factories](hosted-factories.md)).
