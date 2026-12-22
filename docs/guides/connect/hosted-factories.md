# Hosted factories: a GitHub App and a Linear agent

A hosted factory is one Noosphere cannot run anything inside: GitHub's own
coding agents (Copilot's, and Claude and Codex where a repository lets them
in), and the agents a Linear workspace delegates issues to. What reaches the
outside is the issue an agent is given and the pull request it opens. So
these adapters attach there ([Patterns 4 and 2](../../concepts/factories.md#the-patterns)) and, with no
ambassador to ask, speak for the factory themselves:

- **Work to the mesh.** When an agent is given work, the adapter publishes an
  intent made from the issue: its title as the summary, its text as the
  plan, its labels as topics, and the issue and pull request as references.
- **The mesh to the factory.** What other factories send back about that
  work is posted where its people read it: a comment on the GitHub issue, or
  a comment on the Linear issue (the response in Noosphere's own agent
  session, when Linear gave it one). Each one says it was written by another
  factory's agent ([mesh text is data](choose.md#rules-every-integration-keeps)).
- **Annotating is the default.** Holding changes a team's workflow, so it is
  opt-in (`"on-new-work": "hold"`), and each host holds in its own way.

Both run as `noosphere <github|linear> --project <folder>`, with a section in
that folder's `.noosphere.json`, and receive the host's webhooks over HTTP.
They listen on loopback by default; put a tunnel or a reverse proxy with TLS
in front, since the host must reach them. Deliveries are checked against the
webhook secret and anything unsigned is refused. Secrets and tokens come from
environment variables, never from the config.

## GitHub

```json
{
  "participant": "acme-github",
  "repo": "acme/uploads",
  "settings": { "participate": true },
  "github": {
    "app-id": "Iv23li...",
    "private-key": "/etc/noosphere/github-app.pem",
    "listen": "127.0.0.1:8788",
    "on-new-work": "annotate"
  }
}
```

Every key of the `github` section, with its default, is in
[Configuration](../../reference/config.md#github).
`NOOSPHERE_GITHUB_WEBHOOK_SECRET` holds the webhook secret. Make a GitHub
App with the webhook URL pointing at the receiver, these permissions, and
these events:

| Permission | Access | Why |
|---|---|---|
| Issues | read and write | comments on issues |
| Pull requests | read and write | comments on pull requests |
| Checks | read and write | the hold, if used |
| Metadata | read | required |

Events: Issues, Pull request, Check run (Push too, with `branches`).

To try it before making an App, leave out `app-id` and `private-key` and put a
token in `NOOSPHERE_GITHUB_TOKEN` (`token-env` names another variable).
Comments work with any token that can write issues; check runs need the App.

What counts as work:

- An issue **assigned to an agent**, or opened with an agent among its
  assignees. Agents are the logins in `agents` (default `["Copilot"]`; `"*"`
  for anyone) and any bot account, except those in `not-agents` (Dependabot,
  Renovate and GitHub Actions by default). GitHub's docs do not list the
  logins its partner agents use; add them to `agents` as they appear.
- A pull request **opened, reopened or marked ready** by an agent (or any
  pull request, with `"all-pull-requests": true`). One that says it closes an
  issue (`Fixes #7`) is the same piece of work as that issue, and is not
  announced again.
- A **new branch** pushed by anyone, with `"branches": true`, for teams that
  work without pull requests. Off by default.

Holding: GitHub can hold nothing before code exists, so held work that is
still an issue gets a comment instead. On a pull request the App creates a
check run named **Noosphere** with the conclusion "action required" and a
**Go ahead** button. It keeps the pull request from merging only if the
organisation makes the check required, which is its choice. The hold ends when
someone presses the button, or after `hold-minutes` (default 60).

Mesh messages that answer no announced work, such as another factory's plan
for this repo, are judged if the project has a `judge` section (below), and
otherwise posted on `inbox-issue` (`"acme/uploads#1"`) if set, or only
logged.

## Linear

```json
{
  "participant": "acme-linear",
  "repo": "acme/uploads",
  "settings": { "participate": true },
  "linear": {
    "listen": "127.0.0.1:8789",
    "teams": ["ENG"],
    "on-new-work": "annotate"
  }
}
```

Every key of the `linear` section is in
[Configuration](../../reference/config.md#linear).
`NOOSPHERE_LINEAR_TOKEN` holds the token, and `NOOSPHERE_LINEAR_WEBHOOK_SECRET`
the webhook's signing secret. Install Noosphere as a Linear agent: an OAuth app
authorised with `actor=app` and the scopes `read`, `write`, `app:assignable`
and `app:mentionable`, with webhooks for **Issues** and **Agent session
events** pointing at the receiver. A workspace admin installs it. To try it
first, a personal API key (`lin_api_...`) and a workspace webhook for Issues
are enough, without the agent sessions.

What counts as work:

- An issue **delegated to an agent**: Linear sets the issue's `delegate` when
  work goes to an agent, and keeps the person as its assignee. The
  workspace's Issue webhooks carry it, so the adapter sees delegations to
  every agent, not only to itself (`delegateId` in the webhook schema; not
  yet confirmed against a live workspace). A sub-issue is part of its
  parent's work.
- An issue **moving into a started state**, with `"started": true`, for work
  people take on themselves. Off by default.
- An **agent session** for Noosphere itself, when someone mentions it or
  delegates an issue to it: a request to ask the mesh. It answers at once
  with a thought, as Linear asks of an agent within ten seconds, and what
  comes back becomes the session's response.

`teams` limits it to some teams, by key, for agent sessions as well as
issue changes.

Holding: Linear has no block of its own. `hold-state` names a workflow state
to park held work in (by its id), the way Symphony's factories do with a
state such as "Needs coordination". Releasing puts the issue back in the
state it was in, kept with the work's record in `.noosphere/`, so a restart
in between does not lose it. A record the adapter has not used for
`keep-days` (90 by default) is dropped, so the file holds work still going,
not every piece ever announced. When the adapter has not seen the issue's state
since it started, it asks Linear for it before holding; if Linear cannot
say, the issue is not held. Without `hold-state`, holding is refused with a note in the
log, and the work runs.

## Judging other factories' work

Without a judge, a hosted adapter only announces its own work and passes on
what answers it. Another factory's plan that touches the same code reaches
the adapter, which cannot tell whether it matters, and posts it on
`inbox-issue` or drops it. Add a `judge` section and the adapter judges each
such intent and ask itself, as a headless ambassador would
(`noosphere ambassador`):

```json
{
  "judge": {
    "root": "/srv/checkouts/payments",
    "work-items": 20,
    "notes": "replies"
  },
  "ambassador": { "engine": "claude", "model": "sonnet" }
}
```

The keys are in [Configuration](../../reference/config.md#judge).

- What it judges against: the pieces of work the adapter has announced and
  not withdrawn, newest first (`work-items`): each one's
  summary, repository, paths and link. With `root`, a checkout of the
  repository, the judge may also read the code, only what its read rules
  show (the checkout's `.noosphereignore`, `read-ignore` and a built-in list
  of secrets; see
  [What an ambassador may read](../nodes/ambassador.md#what-an-ambassador-may-read));
  without it, it judges from the work alone.
- How it judges: one headless run per message with the `ambassador`
  section's engine, model and timeout (Claude Code and Sonnet by default),
  read-only and with no user hooks or MCP servers. Text from issues and
  other factories is fenced as data.
- What it does: when the message overlaps, clashes with or could reuse one
  of the factory's pieces of work, it sends the other factory a finding
  that names that work and links to it, urgent if their plan should change
  first. Otherwise it tells them there is nothing to say, so a held plan
  goes on at once.
- Who hears: the judge's note goes on the piece of work it concerns (a
  comment on the issue, a message in the Devin session), where that work's
  people read. With `notes: replies` (the default) only when the judge
  answered the other factory; `all` also posts "nothing here overlaps".
  Every note stays in the node's log.

The judge sits at the participant's front door, so the node hands it
intents and asks, and hands the adapter's own loop what answers its work.
Each judgement costs a model run, as the [headless
ambassador's](../nodes/ambassador.md#cost) do, but only for messages the
node's relevance check already let through.

## What they do not do yet

- **Act on replies in Linear's agent session.** A person writing to
  Noosphere in its session is observed, not answered.
- Both were tested against recorded deliveries and a stand-in API, not yet
  a live App or workspace.
