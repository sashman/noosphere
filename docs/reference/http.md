# HTTP endpoints

A node speaks no HTTP: it is reached on its socket and over its encrypted
links. These programs serve HTTP, each only when you start it:

| Program | Default address | For |
|---|---|---|
| `noosphere-mcp --listen` | none; you give one | A factory's agents sharing one MCP endpoint, gate shims, A2A peers |
| `noosphere console` | `127.0.0.1`, a free port | The console on this machine |
| `noosphere console --sign-in FILE` | `127.0.0.1:7720` | The org console, behind the organisation's sign-in |
| The org node's SCIM endpoint | the `scim.listen` you give | The identity provider pushing users and groups |
| `noosphere github`, `noosphere linear` | `127.0.0.1:8788`, `127.0.0.1:8789` | Webhook deliveries |
| `noosphere observe` | `127.0.0.1:4318` | OpenTelemetry and CloudEvents from a factory |

Put anything that must be reached from other machines behind your own TLS
proxy; none of these serve TLS themselves.

## `noosphere-mcp --listen`

Started with `noosphere-mcp --listen ADDR`. Every client speaks as the
project's one participant. See [MCP tools](mcp-tools.md) for the flags.

Auth: with `--token-file`, every endpoint but the two under
`/.well-known/` needs `Authorization: Bearer <token>`, compared in constant
time; a wrong or missing token gets 401. `--token-file` is required when
`ADDR` is not a loopback address.

`/mcp`, `/gate` and `/a2a` also refuse, with 403, a request whose `Host` is
not `localhost`, `127.0.0.1`, `::1`, the listen address or an `--allow-host`
name, so a web page cannot reach them by DNS rebinding.

| Method and path | Auth | What it does |
|---|---|---|
| `/mcp` | bearer | MCP over Streamable HTTP, protocol 2025-11-25 and 2026-07-28. Clients on 2026-07-28 are served without a session; older clients get a session, which carries the approval dialog. |
| `POST /gate` | bearer | The gate a factory's shim asks before an agent acts. See [Gate shims](../guides/connect/gate.md). |
| `POST /a2a` | bearer | A2A JSON-RPC, versions 1.0 and 0.3. See [A2A](../guides/connect/a2a.md). |
| `GET /.well-known/agent-card.json` | none | The A2A agent card, signed by the node. |
| `GET /.well-known/jwks.json` | none | The node's key as a JWK set, to check the card's signature. 404 if the node has no key. |

### `POST /gate`

Body: a JSON object.

| Field | Meaning |
|---|---|
| `op` | `decide` (default) or `answer`. |
| `tool` | The tool the agent is about to call. |
| `args` | Its arguments. |
| `call`, `session` | The framework's ids, for the log. |
| `token` | The token from an earlier `defer`, when asking again. |
| `findings` | `answer`: the findings the person saw. |
| `approved` | `answer`: whether they let the call go ahead. |
| `note` | `answer`: their note. |

`decide` answers `{"verdict": "allow"}`, `{"verdict": "ask", "reason"}`,
`{"verdict": "deny", "reason"}` or `{"verdict": "defer", "token"}`, with
`findings` (each `id`, `from`, `kind`, `summary`, `recommendation`) for any
answer but allow. `answer` answers `{"answered": n}`. A failure answers
`{"error": "..."}`.

### `POST /a2a`

JSON-RPC 2.0. A method name without `/` is A2A 1.0; the `A2A-Version`
header, if given, must then be 1 or 1.x. A name with `/` is A2A 0.3.

| Method (1.0) | Method (0.3) | What it does |
|---|---|---|
| `SendMessage` | `message/send` | Sends an intent, ask, finding or receipt to the mesh. |
| `GetTask` | `tasks/get` | Reads a task and what came back. |
| `ListTasks` | — | Lists tasks. |
| `CancelTask` | `tasks/cancel` | Cancels a task. |
| `CreateTaskPushNotificationConfig`, `GetTaskPushNotificationConfig`, `ListTaskPushNotificationConfigs`, `DeleteTaskPushNotificationConfig` | — | Push notifications, 1.0 only. |

Streaming methods answer error -32004 (poll `GetTask` instead); the extended
card answers -32007. A request that sends the `A2A-Extensions` header naming
Noosphere's A2A extension gets the header back.

### `GET /.well-known/agent-card.json`

The card names its JSON-RPC address: `a2a.url` from `.noosphere.json` if
set, otherwise `http://<Host>/a2a` (`https` if `X-Forwarded-Proto` is
`https`). A `Host` not among the allowed names gets 421, so nobody can have
the node sign a card naming another place.

## `noosphere console`

Read-only: anything but GET gets 405. Every request must carry the
console's own `Host` (else 403) and, if it sends an `Origin`, the console's
own (else 403). Why each check is there is in
[Local surfaces](../security/local.md#the-console). Every answer carries a strict
`Content-Security-Policy`, `Referrer-Policy: no-referrer`,
`Cache-Control: no-store` and `X-Content-Type-Options: nosniff`.

Auth on this machine: the random token printed at start, as `?t=<token>`
on every request; without it, 401. It changes each run.

| Path | What it serves |
|---|---|
| `GET /` | The console page. |
| `GET /api/snapshot` | Everything the page needs at once (below). 502 if the node does not answer. |
| `GET /api/events` | Server-sent events (below). |
| `GET /sign-in`, `/callback`, `/sign-out` | Org console with built-in sign-in only; 404 otherwise. |

### `GET /api/snapshot`

| Field | Meaning |
|---|---|
| `node`, `person`, `org`, `on`, `first`, `next` | As in the [`journal` answer](journal.md#the-journal-request). |
| `now_ms` | The console's clock. |
| `journal` | Every journal entry kept. |
| `messages` | Up to 1,000 each of intents, asks, findings and receipts, newest first. |
| `participants` | Who is on the mesh. |

On an org node each message's body is cut to its scope: a plan keeps
`summary`, `repo`, `paths`, `topics`, `refs` and `progress`; an ask the same
without `progress`; a finding `kind`, `urgency` and `about`; a receipt its
`status`. Never the text.

### `GET /api/events`

Server-sent events. `?after=<seq>` starts after that journal entry. One
`entry` event per journal entry, its data the entry as JSON, as the node
writes them; a `down` event while the node cannot be reached; a comment
about every 25 seconds while nothing happens.

### The org console

`noosphere console --sign-in FILE` serves the same paths to the people the
sign-in settings admit, at their `listen` address (default
`127.0.0.1:7720`), and only on an org node. The `Host` and `Origin` must be
those of `public-url`. See [The org console](../guides/org/console.md) and,
for the settings, [Configuration](config.md).

Auth: one of two ways, set in the sign-in settings.

| Way | How a request shows who it is |
|---|---|
| Built-in (`oidc`) | A session cookie, `__Host-noosphere` when `public-url` is https, else `noosphere`; `HttpOnly`, `SameSite=Lax`, lasting `session-hours`. `GET /` without one is sent to `/sign-in`; other paths get 401. |
| Proxy (`proxy`) | The proxy's signed token in the configured header (`Authorization` takes `Bearer <token>`), checked against its issuer and audience on every request. Missing or refused: 401. |

The person must match `allow` (emails, verified email domains, or groups).

| Path | What it does |
|---|---|
| `GET /sign-in` | Sends the browser to the provider (authorisation code with PKCE). 503 if 1,000 sign-ins are already under way. |
| `GET /callback` | Where the provider sends the browser back: checks the ID token, its nonce, and `allow`, then sets the cookie and sends the browser to `/`. 403 with the reason if refused. |
| `GET /sign-out` | Ends the session and clears the cookie. |

A sign-in started more than 10 minutes ago is refused. Sign-ins, refusals,
page loads and sign-outs go to the [audit journal](journal.md#console).

## SCIM

The org node serves SCIM 2.0 when its enrollment settings have a `scim`
section, at `scim.listen`. The identity provider pushes users and groups to
it; a user deactivated or deleted, a user removed from the group that may
enroll, or a service team's group emptied or deleted makes the node sign a
revocation and pass it on. See [Revoke access](../guides/org/revoke.md).

Auth: `Authorization: Bearer <token>`, the token read from `scim.token-file`
(at least 32 characters), compared in constant time. Missing or wrong: 401.

| Method and path | What it does |
|---|---|
| `GET /scim/v2/Users` | Lists users. Takes `filter=userName eq "..."`. |
| `POST /scim/v2/Users` | Creates a user. `userName` is required; 409 if it exists. |
| `GET /scim/v2/Users/{id}` | Reads a user. |
| `PUT /scim/v2/Users/{id}` | Replaces `userName` and `active`. Turning inactive revokes. |
| `PATCH /scim/v2/Users/{id}` | `replace` or `add` of `active`. Turning inactive revokes. |
| `DELETE /scim/v2/Users/{id}` | Deletes a user and revokes. 204. |
| `GET /scim/v2/Groups` | Lists groups. Takes `filter=displayName eq "..."`. |
| `POST /scim/v2/Groups` | Creates a group. `displayName` is required. |
| `GET /scim/v2/Groups/{id}` | Reads a group. |
| `PUT /scim/v2/Groups/{id}` | Replaces a group's name and members. Members taken out of the enrolling group are revoked; a service team's group left empty revokes the team. |
| `PATCH /scim/v2/Groups/{id}` | `add`, `replace` or `remove` of `members`, and the name. Members taken out may be revoked. |
| `DELETE /scim/v2/Groups/{id}` | Deletes a group, revoking if it was the enrolling group's or a service team's. 204. |

Noosphere keeps only each user's id, name and whether they are active, and
each group's name and members, in `scim.state-file` (default
`scim-state.json` in the node's `--state-dir`, else next to the settings). Errors use the SCIM error schema.

## Webhook receivers

`noosphere github` and `noosphere linear` receive their factory's webhooks.
Each answers at once and reads the delivery afterwards. See
[Hosted factories](../guides/connect/hosted-factories.md).

| Method and path | What it does |
|---|---|
| `POST /` | A delivery. 200 if its signature checks out; 401 if not; 400 if the body is not JSON. |
| `GET /` | Answers `noosphere`, for a health check. |

| | GitHub | Linear |
|---|---|---|
| Listen | `github.listen`, default `127.0.0.1:8788` | `linear.listen`, default `127.0.0.1:8789` |
| Secret | from `$NOOSPHERE_GITHUB_WEBHOOK_SECRET` (`github.secret-env`) | from `$NOOSPHERE_LINEAR_WEBHOOK_SECRET` (`linear.secret-env`) |
| Signature | `X-Hub-Signature-256: sha256=<hex>`, HMAC-SHA256 of the body | `Linear-Signature: <hex>`, HMAC-SHA256 of the body; `webhookTimestamp` within 60 seconds |
| Event | `X-GitHub-Event` | `Linear-Event`, else the payload's `type` |
| Delivery id | `X-GitHub-Delivery` | `Linear-Delivery` |

A delivery id seen among the last 1,000 is acknowledged and not read again.

## `noosphere observe`

Receives a factory's OpenTelemetry and CloudEvents at `observe.listen`
(default `127.0.0.1:4318`, where exporters send by default). See
[Observer](../guides/connect/observe.md).

Auth: if `$NOOSPHERE_OBSERVE_TOKEN` (`observe.token-env`) is set, every
request needs `Authorization: Bearer <token>`; else 401. It must be set when
`listen` is not a loopback address.

| Method and path | What it does |
|---|---|
| `POST /v1/traces` | OTLP/HTTP traces, JSON or protobuf, uncompressed (else 415). |
| `POST /v1/logs` | OTLP/HTTP logs, the same. |
| `POST /v1/metrics` | Accepted and ignored: metrics carry no paths. |
| `POST /events` | CloudEvents, structured or binary mode. 202. |

Every path refuses a request with an `Origin` header (403), one on a
loopback address whose `Host` is not that address or `localhost` on its port
(403), and one whose `Content-Type` is missing, `text/plain`, a form or
multipart, unless it carries CloudEvents' `ce-type` header (415).
