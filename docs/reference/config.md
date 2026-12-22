# Configuration

Every behaviour has a default and can be changed. This page lists every
key Noosphere reads from a file, with its type, its default and one line on
what it does. It covers, in order:

- the settings, which come in layers;
- `.noosphere.json`, a participant's own file, and each of its adapter
  sections;
- the org node's enrollment settings (`noosphere node --enroll FILE`);
- the org console's sign-in settings (`noosphere console --sign-in FILE`).

Every file here is JSON with kebab-case keys. Unknown keys are rejected,
except in `harness`, so a typo fails loudly instead of being ignored.

## Settings and their layers

Settings come in layers. For each setting, the most specific layer that
sets it wins:

| Layer | Where | Who sets it |
|---|---|---|
| Instance | `"settings"` in the project's `.noosphere.json` | the factory's owner |
| User | `$XDG_CONFIG_HOME/noosphere/user.json` (else `~/.config/noosphere/user.json`) | the person |
| Org | the JSON file given to `noosphere node --org FILE` | whoever runs the node |
| Default | built in | — |

Each layer is a JSON object holding any of the settings below; a layer
that leaves a setting out has no opinion on it. The org layer applies to
every participant on the node that was started with it.

`noosphere join`, run in the project folder, prints every setting in force
and the layer it came from. A user file that does not parse is reported and
ignored, so it cannot stop a session. An org file that does not parse stops
the node from starting. A value out of range in any layer is an error that
names the layer.

<strong class="st">Limit.</strong> An organisation cannot lock a setting: a
person's user layer or a project's instance layer can always set it
otherwise, since the more specific layer wins. Org settings are defaults
for the node's participants, not rules over them.

## Settings

Any layer may set any of these.

| Setting | Type | Default | Meaning |
|---|---|---|---|
| `participate` | boolean | `false` | Whether this participant is on the mesh at all. Off until opted in. |
| `wait-window-secs` | integer | `20` | How long a published plan waits for replies before it runs. At most `300`. |
| `session-sends` | `ask`, `allow` | `ask` | `ask`: the person approves each send in a dialog that no permission mode answers. `allow`: no approval. |
| `wake-idle-session` | boolean | `true` | Start a turn in an idle session when something arrives, instead of waiting for the person's next prompt. |
| `woken-turn` | `report-only`, `full` | `report-only` | What a turn started by the mesh may do. `report-only` refuses edits and commands until the person's next prompt. |
| `share-plans` | `on-match`, `full`, `never` | `on-match` | What leaves the machine. `on-match`: summary, repo, paths and topics, and the plan only to a machine where a participant matched. `full`: the plan to every machine. `never`: the plan stays here, even on a match. |
| `inward-channels` | list of `observe`, `report-up`, `query` | `["observe"]` | How the ambassador learns about its own factory. |
| `may-instruct` | list of participant ids | `[]` | Peers whose messages count as instructions. Empty: every message is information or a request. |
| `delivery` | `in-session`, `digest` | `in-session` | `in-session`: raised in the person's session. `digest`: kept for them to read when they choose. |
| `interrupt-only-for-work-in-flight` | boolean | `true` | Interrupt only about work that is under way. |
| `relevance-stages` | list of `rules`, `structure`, `keywords`, `embeddings`, `model-triage` | `["rules", "structure", "keywords"]` | Which relevance checks run before delivery, cheapest first. |
| `relevance-threshold` | number, `0` to `1` | `0.25` | Score a message needs to be delivered here. |
| `relevance-hourly-budget` | integer | none | Most relevance-checked messages delivered per hour. Unset: no cap. |
| `read-ignore` | list of patterns | `[]` | Paths the headless ambassador and a hosted factory's judge may not read, in `.gitignore` syntax, besides the built-in list and the project's `.noosphereignore`. Every layer's patterns apply together: a layer can hide more, never show what another hides, so a pattern starting with `!` is an error here. See [What an ambassador may read](../guides/nodes/ambassador.md#what-an-ambassador-may-read). |
| `read-gitignore` | boolean | `true` | Whether those runs also skip what git ignores. |
| `purpose-from` | `file`, `agent` | `file` | Where the participant's purpose comes from. `file`: `purpose` in `.noosphere.json`. `agent`: a headless run reads the project (what the read rules show) and its latest commits and keeps a one-sentence purpose in `.noosphere/purpose.json`; every join presents it, and the file's `purpose` is its starting point. See [A purpose that keeps up](../guides/nodes/ambassador.md#a-purpose-that-keeps-up). |
| `purpose-refresh-hours` | integer, at least `1` | `24` | With `purpose-from: agent`, how old the purpose may get before it is worked out again, if the project has new commits since (outside git, by age alone). |

<strong class="st">Not built.</strong> The `embeddings` and `model-triage`
relevance stages are accepted and ignored; `may-instruct`,
`inward-channels`, `delivery` and `interrupt-only-for-work-in-flight`
resolve and show in `noosphere join`, but nothing acts on them yet. See
[the roadmap](../project/roadmap.md#not-built-yet).

### Example: an org layer

Given to the node with `noosphere node --org org.json`:

```json
{
  "wait-window-secs": 30,
  "relevance-hourly-budget": 40,
  "share-plans": "on-match",
  "read-ignore": ["customers/", "*.sql.gz"]
}
```

A person or a project can still override any of these, except that
`read-ignore` only adds: what the org hides stays hidden.

## `.noosphere.json`

The participant's file. Commands look for it in the current folder (or
`--project`) and in the folders above it, up to the repository root (the
first folder holding `.git`) or your home folder, whichever comes first. A
file owned by another user, or one others can write, is ignored with a
note, since it names a command to run and the socket to use.

```json
{
  "participant": "payments",
  "name": "Payments factory",
  "purpose": "Refunds, retries and payouts for the payments service",
  "repo": "acme/payments",
  "uses": ["acme/http-client", "acme/ledger"],
  "owner": "alice",
  "settings": { "participate": true }
}
```

| Key | Type | Default | Meaning |
|---|---|---|---|
| `participant` | participant id | required | The factory's id on the mesh. On other machines it shows as `person/node/participant`. |
| `name` | string | the participant id | How others see it. |
| `purpose` | string | none | What the factory builds. Also feeds the relevance check. |
| `repo` | string | none | The repository this project is, as others name it (`owner/name`). |
| `uses` | list of strings | `[]` | Repositories it depends on, so changes announced there reach it. |
| `owner` | string | none | The person responsible. |
| `settings` | object | `{}` | The instance layer of [settings](#settings). |
| `socket` | path | `$NOOSPHERE_SOCKET`, else `$XDG_RUNTIME_DIR/noosphere/node.sock` | The node's socket. |
| `topics` | `model`, `words` | `model` | How intents get their topics. `model`: a short headless run with a small model, falling back to words. `words`: words from the plan, no model call. |
| `harness` | object | the built-in description | What the harness can do. See [`harness`](#harness). |
| `ambassador` | object | see below | How `noosphere ambassador` judges. See [`ambassador`](#ambassador). |
| `judge` | object | none | Lets a hosted factory's adapter judge what others send. See [`judge`](#judge). |
| `openrig` | object | none | This participant is an OpenRig rig. See [`openrig`](#openrig). |
| `beads` | object | none | This participant's work is kept in Beads. See [`beads`](#beads). |
| `claude-tasks` | object | none | How Claude Code's task list is treated. See [`claude-tasks`](#claude-tasks). |
| `github` | object | none | Speaks for repositories through a GitHub App. See [`github`](#github). |
| `linear` | object | none | Speaks for a Linear workspace. See [`linear`](#linear). |
| `devin` | object | none | Speaks for an organisation's Devin sessions. See [`devin`](#devin). |
| `gate` | object | see below | How the gate answers. See [`gate`](#gate). |
| `a2a` | object | see below | How the A2A endpoint speaks. See [`a2a`](#a2a). |
| `observe` | object | see below | How `noosphere observe` reads telemetry. See [`observe`](#observe). |

### `harness`

What a session's harness does natively, for one without a built-in
description or to correct one. Set, it replaces the built-in description.
The built-in ones are `claude-code`, `codex`, `opencode` and `openrig`. See
[Inside a session](../concepts/sessions.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `name` | string | `""` | The harness's name, such as `claude-code`. |
| `plans` | `hook`, `tool`, `work` | `tool` | `hook`: a hook publishes and holds the plan. `tool`: the agent is told to announce work; nothing enforces it. `work`: pieces of work from the factory's own queue are announced and held. |
| `wake` | boolean | `false` | Whether an idle session is woken when something arrives. |
| `guard` | boolean | `false` | Whether a turn the mesh started is refused edits and commands until the person's next prompt. |
| `approval` | `dialog`, `permission`, `human-seat`, `none` | `none` | How the person approves sends: a dialog no permission mode answers, the harness's own permission prompt, a human seat of the factory, or not at all. |

### `ambassador`

How the headless ambassador judges. It only runs when started with
`noosphere ambassador`. See [Headless ambassador](../guides/nodes/ambassador.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `engine` | `claude`, `codex` | `claude` | Which coding agent judges: Claude Code or Codex CLI. |
| `command` | string | `claude` or `codex` | The engine's executable. |
| `model` | string | `sonnet` for Claude Code; Codex's own default | The model it judges with. |
| `timeout-secs` | integer | `60` | Longest one judgement may take. A reply that misses the sender's hold still arrives, as a late finding. |
| `max-concurrent` | integer | `2` | How many messages it judges at once. |
| `send-replies` | boolean | `true` | Whether it sends replies itself. `false`: it drafts them in a note for the person, who decides. |
| `instructions` | string | none | Extra guidance from the person, added to its instructions. |

### `judge`

Set, a hosted factory's adapter (`noosphere github`, `linear`, `devin`)
judges other factories' intents and asks against the work it has announced,
with the engine the `ambassador` section names. Unset, they are posted only
where `inbox-issue` says, or dropped. See
[Hosted factories](../guides/connect/hosted-factories.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `root` | path | none | A checkout of the factory's repository the judge may read. Without one it judges from the announced work alone. |
| `work-items` | integer | `20` | How many of the factory's own pieces of work, newest first, it is shown. |
| `notes` | `replies`, `all` | `replies` | Which of the judge's notes reach the factory's people: only those with a reply, or every one. The others stay in the node's log. |

### `openrig`

Set when this participant is an OpenRig rig speaking through an ambassador
seat (`noosphere rig`). See [OpenRig](../guides/connect/openrig.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `rig` | string | required | The rig's name, as `rig ps` shows it. |
| `seat` | string | required | The ambassador seat, such as `amb-seat@my-rig`. Mesh traffic goes to it as work items. |
| `human` | string | none | OpenRig's address for the person who approves sends: `human@host` or `human-<name>@host`. Without it, sends are approved as for any Claude Code session. |
| `hold-minutes` | integer | `15` | Longest a piece of work is held while the mesh is asked about it. |
| `approval-minutes` | integer | `10` | Longest a send waits for the human seat. |
| `on-new-work` | `hold`, `annotate` | `hold` | What happens to new work while the ambassador asks the mesh. `hold`: parked. `annotate`: left running with a note. |

### `beads`

Set when this participant's work is kept in Beads (`noosphere beads`). See
[Work queues](../guides/connect/work-queues.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `ambassador` | string | required | The assignee whose issues the ambassador takes with `bd ready --assignee`. |
| `dir` | path | the project's folder | The directory `bd` runs in (`bd -C`). |
| `actor` | string | `noosphere` | The actor the adapter writes as, in Beads' audit trail. |
| `hold-minutes` | integer | `15` | Longest a piece of work is held while the mesh is asked about it. |
| `poll-secs` | integer | `30` | How often the adapter asks `bd` for new issues. At least `5`. |
| `on-new-work` | `hold`, `annotate` | `hold` | `annotate` suits a database other people share, where a block would change their workflow. |

### `claude-tasks`

How the `TaskCreated` hook treats new work in Claude Code's task list. See
[Work queues](../guides/connect/work-queues.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `on-new-work` | `hold`, `annotate` | `hold` | `hold`: refuse the first task until the work is announced. `annotate`: let it through and tell the person the mesh has not heard. |

### `github`

Set when this participant speaks for repositories through a GitHub App
(`noosphere github`). See [Hosted factories](../guides/connect/hosted-factories.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `app-id` | string | none | The App's client id (or app id). With `private-key`; leave both out to use a token from `token-env`. |
| `private-key` | path | none | The App's private key, a PEM file. |
| `token-env` | string | `NOOSPHERE_GITHUB_TOKEN` | Environment variable holding a token to use instead of the App's. Check runs need the App. |
| `secret-env` | string | `NOOSPHERE_GITHUB_WEBHOOK_SECRET` | Environment variable holding the webhook secret. |
| `listen` | host:port | `127.0.0.1:8788` | Where the webhook receiver listens. Put a tunnel or proxy in front; GitHub must reach it. |
| `api` | URL | `https://api.github.com` | The GitHub API. |
| `agents` | list of logins | `["Copilot"]` | Logins that count as agents. Any bot counts too, except `not-agents`. `"*"` counts everyone. |
| `not-agents` | list of logins | `["dependabot[bot]", "renovate[bot]", "github-actions[bot]"]` | Bots whose work is not an agent's. |
| `all-pull-requests` | boolean | `false` | Count every pull request, not only agents'. |
| `branches` | boolean | `false` | Count a new branch pushed by anyone as work, for teams without pull requests. |
| `inbox-issue` | string | none | An issue (`owner/repo#12`) for mesh messages about no announced work. Without one they are only logged. |
| `hold-minutes` | integer | `60` | Longest a piece of work is held. |
| `on-new-work` | `hold`, `annotate` | `annotate` | Annotate by default: holding changes the team's workflow. |
| `keep-days` | integer | `90` | Days a record of announced work is kept after the adapter last used it, then dropped from `.noosphere/<system>-targets.json`. `0` keeps every record. |

### `linear`

Set when this participant speaks for a Linear workspace as an agent
(`noosphere linear`). See [Hosted factories](../guides/connect/hosted-factories.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `token-env` | string | `NOOSPHERE_LINEAR_TOKEN` | Environment variable holding the agent's OAuth token, or a personal API key. |
| `secret-env` | string | `NOOSPHERE_LINEAR_WEBHOOK_SECRET` | Environment variable holding the webhook's signing secret. |
| `listen` | host:port | `127.0.0.1:8789` | Where the webhook receiver listens. |
| `api` | URL | `https://api.linear.app/graphql` | The Linear API. |
| `started` | boolean | `false` | Count an issue moving into a started state as work, not only one delegated to an agent. |
| `teams` | list of team keys | `[]` | Only these teams (`ENG`). Empty: every team the webhook sees. |
| `hold-state` | string | none | The id of a workflow state to park held work in. Holding needs it. |
| `hold-minutes` | integer | `60` | Longest a piece of work is held. |
| `on-new-work` | `hold`, `annotate` | `annotate` | Annotate by default: holding changes the workspace's workflow and needs its consent. |
| `keep-days` | integer | `90` | Days a record of announced work is kept after the adapter last used it, then dropped from `.noosphere/<system>-targets.json`. `0` keeps every record. |

### `devin`

Set when this participant speaks for an organisation's Devin sessions
(`noosphere devin`). See [Devin](../guides/connect/devin.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `token-env` | string | `NOOSPHERE_DEVIN_TOKEN` | Environment variable holding a service user's key (`cog_…`). |
| `org` | string | `$NOOSPHERE_DEVIN_ORG` | The organisation's id (`org-…`). |
| `api` | URL | `https://api.devin.ai/v3` | The Devin API. |
| `poll-secs` | integer | `60` | How often it looks for sessions. At least `15`. |
| `tags` | list of strings | `[]` | Only sessions with one of these tags. Empty: every session. |
| `repos` | list of `owner/repo` | `[]` | Only sessions on these repositories. Empty: all. |
| `origins` | list of strings | `[]` | Only sessions started from these places (`webapp`, `slack`, `api`, `linear`, …). Empty: all. |
| `keep-days` | integer | `90` | Days a record of announced work is kept after the adapter last used it, then dropped from `.noosphere/<system>-targets.json`. `0` keeps every record. |
| `wake-suspended` | boolean | `false` | Send a message to a suspended session too, which resumes it. |
| `note-in-session` | boolean | `false` | Send into the session the note other adapters add when they raise work. |
| `on-new-work` | `hold`, `annotate` | `annotate` | Devin has no block: new work is announced and left running. |

### `gate`

How the gate answers a framework's check before a tool call (`noosphere
gate`, and `/gate` on `noosphere-mcp --listen`). See
[Gate shims](../guides/connect/gate.md). An answer is one of `allow`, `ask`,
`deny` or `defer` (pause, and ask again later with a token).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `tools` | list of names with `*` wildcards | see below | The tool calls the gate has an opinion on, matched without regard to case. Others are allowed. |
| `on-finding` | answer | `ask` | The answer while a finding is open. |
| `unannounced` | answer | `allow` | The answer when this participant has told the mesh nothing in the last `announced-hours`. `ask` makes agents announce. |
| `announced-hours` | integer | `24` | The window for `unannounced`. |
| `on-unreachable` | answer | `allow` | The answer when the node cannot be reached. `allow` keeps the mesh advisory; `deny` fails closed. |
| `all-findings` | boolean | `false` | Count every open finding that changes plans, not only those sent as urgent. |
| `finding-hours` | integer | `24` | How long a finding stays open without an answer. |

The default `tools` are `Write`, `Edit`, `MultiEdit`, `NotebookEdit`,
`Bash`, `apply_patch`, `*shell*`, `*write*`, `*edit*`, `*commit*`,
`*push*`, `*pull_request*`, `*merge*`, `*deploy*` and `*delete*`.

### `a2a`

How the A2A endpoint on `noosphere-mcp --listen` speaks for this
participant. See [A2A](../guides/connect/a2a.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `url` | URL | `http://` and the Host the card was asked for | The endpoint's URL as peers reach it. |
| `description` | string | a sentence on the endpoint, and the project's purpose | What the card says the participant is. |
| `task-hours` | integer | `24` | How long an intent's task stays working, taking findings. |
| `withdraw-on-cancel` | boolean | `true` | Whether cancelling an intent's task tells the mesh the work is withdrawn. |
| `wait-secs` | integer | `0` | How long a send waits for replies before it answers. `0`: the task comes back working and findings arrive as artifacts. |
| `push-hosts` | list of hosts | any host a peer holding the token names | The only hosts pushes may go to. |
| `push-every-secs` | integer | `15` | How often to look for task changes to push. |

### `observe`

How `noosphere observe` reads this factory's telemetry. See
[Observer](../guides/connect/observe.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `listen` | host:port | `127.0.0.1:4318` | Where to receive OTLP/HTTP and CloudEvents. |
| `token-env` | string | `NOOSPHERE_OBSERVE_TOKEN` | Environment variable holding the bearer token senders must give. Required when `listen` is not a loopback address. |
| `every-minutes` | integer | `10` | How often to hand the node what was seen. |
| `roots` | list of paths | the project's folder | Folders stripped from absolute paths. Absolute paths under none of them are dropped. |
| `repo` | string | the project's `repo` | The repository to assume when telemetry does not name one. |
| `max-paths` | integer | `12` | The most folders one observation names, the busiest first. |
| `share` | boolean | `false` | Also publish each observation to the mesh as in-flight work. `false`: it only feeds the relevance check here. |

## Enrollment settings

The org node's file for sign-in enrollment, given with `noosphere node
--enroll FILE` (org nodes only). Relative paths in it are read from the
file's folder. See [Sign-in and enrollment](../guides/org/sign-in.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `issuer` | URL | required | The identity provider's issuer, exactly as its tokens have it. |
| `client-id` | string | required | The OAuth client registered for Noosphere, allowed the device flow. |
| `scopes` | list of strings | `["openid", "profile", "email", "offline_access"]` | Scopes asked for at sign-in. |
| `required-group` | string or `null` | `noosphere-members` | The group a person must be in to enroll a node. `null` lets anyone the provider signs in enroll. |
| `groups-claim` | string | `groups` | The claim that lists the person's groups. |
| `name-claims` | list of strings | `["preferred_username", "email"]` | Claims to name the person by, first found wins. An email gives its part before the `@`; one the provider marks unverified is refused. A name belongs to the account that first enrolled under it, recorded in `people.json` ([How a person is named](../guides/org/sign-in.md#how-a-person-is-named)). |
| `person-hours` | integer | `168` (7 days) | How long a person's node certificate lasts. |
| `signing-key` | path | none | The organisation's signing key (`noosphere cert init`). Give this or `signer`. |
| `signer` | object | none | A signer that keeps the key off this machine. See below. |
| `jwks-uri` | URL | from the provider's discovery document | Where the provider publishes its keys. |
| `services` | list of objects | `[]` | Rules for service nodes that enroll with a workload token. See below. |
| `scim` | object | none | A SCIM 2.0 endpoint the provider pushes users and groups to. See below. |
| `audit` | path or `off` | `audit.jsonl` | The audit journal, relative to the node's `--state-dir` if given, else to this file's folder. `off` keeps none. |
| `audit-split` | `none`, `daily` or `monthly` | `none` (`monthly` in the Helm chart) | A file a day or a month beside `audit`, such as `audit-2026-12.jsonl`. Nothing is deleted. |

### `signer`

See [Keep the signing key off the org node](../guides/org/signer.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `command` | list of strings | required | The command and its arguments. It reads the bytes to sign on stdin and prints the Ed25519 signature, raw or in base64. |
| `public-key` | string | required | Its public key, as in `org-ca` or PEM, or a file holding it. |

### `services`

Each entry is one rule. A service node is enrolled when its workload token
comes from `issuer` and has every claim in `claims`. See
[Service nodes](../guides/org/service-nodes.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `issuer` | URL | required | Such as `https://token.actions.githubusercontent.com`. |
| `audience` | string | `noosphere` | The audience the token must have. |
| `claims` | object of strings | required, at least one | Claims the token must have, by name or, starting with `/`, a JSON pointer. A value ending in `*` matches any value starting with the rest. |
| `team` | string | required | The team that owns the node: a group at the identity provider. |
| `node-prefix` | string | `""` | The node's name must start with this, so a service cannot take a person's node name. |
| `hours` | integer | `24` | How long its certificate lasts. |
| `jwks-uri` | URL | from the issuer's discovery document | Where the issuer publishes its keys. |

### `scim`

See [Revoke access](../guides/org/revoke.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `listen` | host:port | required | Where to listen. Put it behind the organisation's TLS proxy; the provider needs HTTPS. |
| `token-file` | path | required | A file holding the bearer token the provider sends. |
| `state-file` | path | `scim-state.json` in `--state-dir`, else next to the settings | Where users and groups are kept between restarts; a relative path is taken from the same folder. A file that does not read stops the node from starting. |

## Console sign-in settings

The file given to `noosphere console --sign-in FILE` on an org node, to
serve the console to the people the organisation's sign-in admits. Give
`oidc` or `proxy`. See [The org console](../guides/org/console.md).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `listen` | host:port | `127.0.0.1:7720` | Where the console listens. Put the organisation's TLS proxy in front. |
| `public-url` | URL | required | The address people open, such as `https://noosphere.example.com`. |
| `oidc` | object | none | The console signs people in itself. See below. |
| `proxy` | object | none | A sign-in proxy signs people in and attaches a signed token. See below. |
| `allow` | object | nobody | Who may look. See below. |
| `session-hours` | integer | `8` | How long a sign-in lasts. |
| `audit` | path or `off` | `audit.jsonl` | The audit journal, relative to this file's folder. By default the org node's own, when this file sits next to its enrollment settings. |
| `audit-split` | `none`, `daily` or `monthly` | `none` (`monthly` in the Helm chart) | As in the enrollment settings; give both the same value when they write the same journal. |

### `oidc`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `issuer` | URL | required | The identity provider's issuer. |
| `client-id` | string | required | A web client at the provider, its redirect URI `<public-url>/callback`. |
| `client-secret-file` | path | none | A file holding the client's secret, if it has one. `$NOOSPHERE_CONSOLE_CLIENT_SECRET` also works. |
| `scopes` | list of strings | `["openid", "profile", "email"]` | Scopes asked for at sign-in. |
| `groups-claim` | string | `groups` | The claim that lists the person's groups. |
| `jwks-uri` | URL | from the provider's discovery document | Where the provider publishes its keys. |

### `proxy`

| Key | Type | Default | Meaning |
|---|---|---|---|
| `header` | string | required | The header carrying the proxy's signed token, such as `Cf-Access-Jwt-Assertion`. `Authorization` takes a bearer token. |
| `issuer` | URL | required | The token's issuer. |
| `audience` | string | required | The token's audience: the application's id at the proxy. |
| `jwks-uri` | URL | from the issuer's discovery document | Where the issuer publishes its keys. |
| `groups-claim` | string | `groups` | The claim that lists the person's groups. |

### `allow`

Anyone matching one entry may open the console. Empty lets nobody in.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `emails` | list of strings | `[]` | Email addresses, matched without regard to case against the token's `email` claim, never a user name or subject. An email counts unless the provider marks it unverified (`email_verified: false`). |
| `domains` | list of strings | `[]` | Email domains, such as `example.com`. An email counts unless the provider marks it unverified (`email_verified: false`). |
| `groups` | list of strings | `[]` | Groups at the identity provider. |
