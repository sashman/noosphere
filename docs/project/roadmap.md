# Not built yet and open questions

This page is the one list of what is designed but not built, what is
built but not yet tried against the real service, and the questions still
open. [DESIGN.md](https://github.com/sashman/noosphere/blob/main/DESIGN.md)
points here for both, and
[TODO.md](https://github.com/sashman/noosphere/blob/main/TODO.md) says what
each item needs. Where a gap is also how the shipped code behaves today, it
is explained on its own page and listed in
[Known limits](../security/limits.md); this page lists the fix.

Each item starts with a status word. <strong class="st">Not built.</strong>
means it does not exist yet. <strong class="st">Check.</strong> means it is
built and tested against recordings or stand-ins, and still needs a run
against the real thing. <strong class="st">Limit.</strong> means it works
with a known gap.

## Not built yet

### Noise and relevance

- <strong class="st">Not built.</strong> The org observer: a participant
  that records findings across the organisation and catches the third
  factory planning the same thing.
- <strong class="st">Not built.</strong> Embedding similarity and model
  triage as relevance stages. Asking for them in `relevance-stages` is
  accepted and ignored.
- <strong class="st">Not built.</strong> Feedback tuning of the filters:
  accepted and declined findings are not fed back into relevance.
- <strong class="st">Not built.</strong> Routing by topic at the org node.
- <strong class="st">Not built.</strong> Intents that expire for their
  receivers.

### Sessions and authority

- <strong class="st">Not built.</strong> Granting a peer authority to
  instruct. `may-instruct` is accepted and shown by `noosphere join`, but nothing acts on it yet.
- <strong class="st">Not built.</strong> Acting on the settings
  `inward-channels`, `delivery` (the `digest` choice) and
  `interrupt-only-for-work-in-flight`. They resolve, and nothing reads them
  yet.
- <strong class="st">Limit.</strong> A finding that arrives while Claude
  Code asks the person to approve a plan waits for the end of the turn: no
  hook runs then.

### Observability

- <strong class="st">Not built.</strong> Telling a sender who did not
  match.
- <strong class="st">Not built.</strong> The `door` reports from adapters.
- <strong class="st">Not built.</strong> The OpenTelemetry export.
- <strong class="st">Limit.</strong> The console's Conversations view draws
  only direct replies to an intent or ask and receipts on those. Deeper
  follow-ups appear only in `noosphere trace` and `noosphere messages`.
- <strong class="st">Not built.</strong> The console showing key conflicts
  and certificate expiry. Key conflicts are journalled as `key-conflict`.

### Links and keys

- <strong class="st">Not built.</strong> Encrypting a fetched plan end to
  end for the node that asked, so an org node in between cannot read it.
- <strong class="st">Not built.</strong> An org-signed trust list for
  organisations without an identity provider: an admin key, `noosphere
  trust add|replace|revoke`, versions passed on over the mesh.
- <strong class="st">Check.</strong> `noosphere identity --rotate` across
  two machines.

### Sign-in

- <strong class="st">Not built.</strong> Saying "sign in again" in sessions
  and on the console when renewal fails.
- <strong class="st">Not built.</strong> A group poll for providers that
  cannot push SCIM, such as Google Workspace and Keycloak.
- <strong class="st">Not built.</strong> Manual approval of enrollment, for
  an organisation whose signing key is on one admin's hardware key.
- <strong class="st">Not built.</strong> Roles from groups (member,
  observer, admin), with observer replacing the console's `allow`.
- <strong class="st">Not built.</strong> For service nodes: approvals
  routed to the owning team, replies drafted rather than sent by default,
  and the console naming the owning team.
- <strong class="st">Not built.</strong> Enrolling a service with no
  workload identity, with a one-time join token.
- <strong class="st">Not built.</strong> Trusting another organisation's
  signing key for named groups.
- <strong class="st">Check.</strong> Okta, Entra ID and a Google client,
  SCIM from a real Okta and Entra ID tenant, and a real GitHub Actions
  token. Field test 17 used Dex.
- <strong class="st">Check.</strong> The org console behind a real sign-in
  proxy (Cloudflare Access, Pomerium) and against a real provider's web
  client.
- <strong class="st">Not built.</strong> For the org console: AWS ALB's
  signed header and Tailscale Serve, sessions that survive a restart, and a
  sign-out link with the signed-in name on the page.

### Factories

- <strong class="st">Check.</strong> A live GitHub App, a live Linear
  workspace and a live Devin organisation. Each adapter is tested against
  recorded deliveries or a stand-in API.
- <strong class="st">Check.</strong> Each gate shim with a real model,
  including a Claude Agent SDK `defer` resumed later.
- <strong class="st">Not built.</strong> A2A streaming
  (`SendStreamingMessage`). Push notifications are built.
- <strong class="st">Limit.</strong> On the A2A endpoint, paths count only
  from a data part's `paths`, not from a plain-text plan; and settings
  changed in `.noosphere.json` take effect only when `noosphere-mcp`
  restarts.
- <strong class="st">Check.</strong> A peer built on a framework's own A2A
  support, and a framework's own OpenTelemetry exporter, announcing real
  work.
- <strong class="st">Not built.</strong> Compressed (gzip) OTLP exports to
  `noosphere observe`; they are refused with a 415.
- <strong class="st">Limit.</strong> The judge for hosted factories may
  miss an intent sent before it first takes its seat.
- <strong class="st">Not built.</strong> Adapters for vendor session APIs
  still in preview (Cursor Cloud Agents, Jules, GitHub agent tasks,
  Factory sessions). Each is built when its API is generally available.
- <strong class="st">Check.</strong> An integration (the MCP server, the
  A2A endpoint, an adapter) running beside a node in a Kubernetes pod,
  sharing its socket's folder. The Helm chart and Docker Compose setups
  themselves are smoke-tested in CI.

### Installing and upgrading

- <strong class="st">Not built.</strong> A service unit the node installs
  for itself (systemd, launchd).
- <strong class="st">Not built.</strong> A Homebrew tap.
- <strong class="st">Not built.</strong> Signed and notarised macOS
  binaries.
- <strong class="st">Limit.</strong> `noosphere upgrade` names processes
  still on the old version on Linux only, and restarts only the node.
- <strong class="st">Check.</strong> `noosphere upgrade` from one
  published release to the next, on Linux and macOS.

## Open questions

- Holding for a peer without an ambassador. Wait longer for peers whose
  replies need a person, or hold until they acknowledge.
- Reverse dependencies. Work in a client that calls a service reaches the
  service only through keywords.
- Revised plans. A revised plan is a new intent; an intent could name the
  one it revises.
- Passive observation in a plain session. What stands in for plans, queues
  and commits when ambassador and worker are the same agent.
- Rules for holding. How long, what happens when the mesh is unreachable,
  and consent before holding another team's work.
- Chat-launched factories. Whether they need an eighth pattern: a bot in the
  channel where work starts.
- Identity and trust. Other identity sources; how a participant, not its
  node, proves who it is; how trust lists layer for a factory with no
  domain.
- Vocabulary. What a new category declares and where that lives;
  Noosphere's own topics or an existing taxonomy; the fields that make a
  finding actionable.
- Learning from receipts. Accepted and declined findings are not yet fed
  back into relevance.
- What a report may say. Whether counts per repository are still counts,
  and whether an organisation may ask for more than a person's node offers.
- Acting from the console. Whether answering a finding there counts as the
  person's approval, as the dialog in a session does.
