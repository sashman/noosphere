# To do

Deferred work, with what it needs. DESIGN.md says why; this says what is left.

## GitHub App (`noosphere github`)

Built and tested against recorded deliveries and a stand-in API (DESIGN.md,
Pattern 4; setup in `docs/hosted-factories.md`). Left:

- [ ] Register a GitHub App (Issues, Pull requests and Checks: write; events
      Issues, Pull request, Check run) and install it on a test repository.
- [ ] Put a tunnel or a proxy with TLS in front of the receiver.
- [ ] Assign an issue to Copilot (and Claude and Codex, if enabled) and note
      the logins they appear as; set the `agents` default from them.
- [ ] Check that the comment, the check run, its "Go ahead" button and the
      backstop work against the real API, with the App's own token.

## Linear agent (`noosphere linear`)

Built and tested against recorded deliveries and a stand-in API (DESIGN.md,
Pattern 2; setup in `docs/hosted-factories.md`). Left:

- [ ] Create the OAuth app (`actor=app`, `app:assignable`, `app:mentionable`,
      webhooks for Issues and Agent session events) in a test workspace.
- [ ] Confirm that the workspace's Issue webhooks report delegation to other
      agents (`delegateId`, `updatedFrom`), not only to Noosphere.
- [ ] Check that the acknowledgement arrives within Linear's ten seconds, and
      that the response shows in the agent session.
- [ ] Try `hold-state` with a "Needs coordination" state.
- [ ] Answer a person who writes to Noosphere in its agent session (only
      observed now).

## Gate shims (`integrations/gate/`)

Built and tested with each framework's run loop and a scripted model
(DESIGN.md, Pattern 5; `docs/gate.md`). Left:

- [ ] Run each with a real model in a small agent, including a Claude Agent
      SDK `defer` resumed with `-p --resume`.
- [ ] Restore a saved OpenAI run state from a string in a new process, not
      only serialize it.

## A2A endpoint (`/a2a` on `noosphere-mcp --listen`)

Built and tested with the A2A Python SDK against a scratch node, and
across two machines in field test 13 (DESIGN.md, Pattern 6; `docs/a2a.md`).
Left:

- [ ] A peer built on a framework's own A2A support (Google ADK, Microsoft
      Agent Framework) announcing work from a real model.
- [ ] Streaming (`SendStreamingMessage`); push notifications are built.
- [ ] Paths from a plain-text plan: only a data part's `paths` count now, so
      a peer that writes `src/refunds` in prose matches on words only.
- [ ] Settings changed in `.noosphere.json` take effect only when
      `noosphere-mcp` restarts (field test 13); read them per call, or say so.

## Bridges (`integrations/bridge/`, `docs/bridges.md`)

Example tested against a scratch node: announce, a repeated event published
once, a finding back, the inbox, a withdrawal. Left:

- [ ] A bridge in a real private factory's app system, owned by that factory.
- [ ] Push notifications into the example instead of polling `GetTask`.
- [ ] `share-plans: never` across two real machines (tested between two
      in-memory nodes).

## Observer (`noosphere observe`)

Built and tested with real headless Claude Code runs (protobuf and JSON),
recorded spans and a CloudEvent (DESIGN.md, Pattern 7; `docs/observe.md`). Left:

- [ ] Compressed OTLP exports (gzip); refused with a 415 now.
- [ ] A framework's own exporter (OpenAI Agents SDK, LangGraph through
      OpenInference or OpenLLMetry) and Codex, to see what paths they carry.
- [ ] The org observer: a participant that records findings across the org
      and catches the third factory planning the same thing.

## Devin (`noosphere devin`)

Built and tested against a stand-in API (DESIGN.md, Pattern 3;
`docs/devin.md`). Left:

- [ ] A live organization: needs a Devin service user, the owner's decision.
      Confirms `created_at`'s unit and what a finished session answers.
- [ ] Announce a pull request opened later in a session (now only the
      GitHub App sees it).

## Vendor session APIs still in preview (checked 20 December 2026)

Build each when its API is generally available, as Devin's was:

- [ ] Cursor Cloud Agents (v1, public beta): runs, follow-ups, SSE stream;
      webhooks "coming soon".
- [ ] Jules (v1alpha): sessions, activities with the plan, `sendMessage`,
      and `approvePlan`, the one vendor hold.
- [ ] GitHub agent tasks (public preview): read-only plus start; no
      follow-up yet.
- [ ] Factory sessions (v0, selected organizations).
- [ ] Claude Managed Agents and OpenAI's Agents API (both beta) reach only
      sessions their caller created; Codex cloud tasks, Claude Code on the
      web and Amp have no public session API.

## Judge for hosted factories (`judge` section)

Built and tested with a real Claude judge against the Devin stand-in (field
test 14; `docs/hosted-factories.md`). Left:

- [ ] Two hosted adapters on one repository (GitHub App and Devin) judging
      each other's work.
- [ ] With `root`, a checkout the judge reads, to see whether code helps it
      beyond the announced work.
- [ ] The startup gap: until the judge first takes its seat, the adapter's
      own loop may collect an intent meant for it.

## Sign-in (DESIGN.md, Sign-in; `docs/sign-in.md`)

Built: certificates, `--trust-source idp`, `noosphere cert`, `noosphere
enroll` (people by the device flow, service nodes by workload token). Left,
in order:

- [x] Renewal with the refresh token, a token file, or a GitHub Actions
      token, two thirds of the way through a certificate's life.
- [x] Revocations: signed records spread like certificates; `noosphere cert
      revoke`, `--revocations`, and SCIM 2.0 pushes from the provider.
- [x] The signing key off the org node: a signer command (KMS tools,
      `pkcs11-tool`, `ssh … noosphere cert sign`).
- [ ] Say "sign in again" in sessions and on the console when renewal fails.
- [ ] A group poll for providers that cannot push SCIM (Google Workspace's
      Directory API, Keycloak's admin API), default every 5 minutes.
- [ ] SCIM against a real Okta and Entra ID tenant: their PATCH shapes are
      tested from their documentation only.
- [ ] `enroll-approval: manual`, for an organisation whose signing key is on
      one admin's hardware key: enrollment waits for that admin.
- [ ] Roles from groups (member, observer, admin), with group names in the
      enrollment settings. A service node can never be an admin.
- [ ] Service nodes: approvals (the send dialog, findings) go to the owning
      team's members; `send-replies: false` by default on service nodes; the
      console labels them "service, owned by <team>".
- [ ] The fallback for a service with no workload identity: `noosphere
      enroll --service --owner <team>` with a one-time join token.
- [ ] Trust another organisation's signing key for named groups.
- [ ] Field test: a scratch Keycloak or Dex, two machines, and one service
      node enrolled from a CI token. Check an Entra ID and a Google client
      too (Google wants a client secret for the device flow).
- [ ] The console shows key conflicts and certificate expiry.

## Org console sign-in (`noosphere console` on an org node)

The console serves loopback only, behind a random token (DESIGN.md,
Observability). An org console reachable from other machines goes behind
the organisation's own sign-in; Noosphere keeps no accounts of its own.
Proposed, not built:

- [ ] A config point, off by default, for the org layer: trust a sign-in
      proxy in front of the console (oauth2-proxy, Pomerium, Cloudflare
      Access, Tailscale Serve).
- [ ] Trust the proxy, not the network: check the signed token the proxy
      attaches to each request against the provider's published keys, or
      take requests only on a unix socket that only the proxy reaches.
      Never trust an identity header on its own.
- [ ] Who may look: a list of emails, a domain or a group in the org-layer
      config. Default: nobody but the machine itself.
- [ ] Behind the proxy, the signed-in identity replaces the link token, and
      the `Host` and `Origin` checks accept the public hostname. Still
      read-only.
- [ ] Journal who opened the console and which views, on the org node.
- [ ] Only the org console gets this: a person's console shows their message
      text and stays on their machine.
- [ ] A guide in `docs/` for the organisation's sign-in proxy, with a test
      behind a real proxy.

## Links

Links are encrypted and carry requests both ways since 0.2 (DESIGN.md,
"Two-way, encrypted links"). Left:

- [x] Run the field test again with an outbound-only laptop on 0.2: listed on
      the other laptop, counted, plan held and fetched with `on-match`, and
      what it published while the org node was down arriving once.
- [ ] Encrypt a fetched plan end to end for the node that asked, so an org
      node in between cannot read it.
- [x] A key that vouches for its successor: `noosphere identity --rotate`, the
      record shown when linking and passed on by org nodes (DESIGN.md,
      "Replacing keys").
- [ ] Field-test `--rotate` across two machines, and show a key conflict on
      the console (it is journalled as `key-conflict` now).
- [ ] An org-signed trust list: an admin key, `noosphere trust
      add|replace|revoke`, versions passed on over the mesh. Decide who holds
      the admin key.
- [x] When only the org node's list changes, a laptop that was refused
      learns at its next retry (up to 30 s): the org node could tell it.

## Sessions

- [ ] Show a finding that arrives while Claude Code asks the human to approve
      a plan: no hook runs then, so it waits for the end of the turn.

## Console conversations (`noosphere console`, Conversations view)

- [ ] Show follow-ups deeper than one reply. A conversation starts only at an
      intent or ask sent to the mesh and draws only direct replies to it and
      receipts on those, so an ask that answers a finding, and its answer,
      appear only in `noosphere trace` and `noosphere messages` (#3).

## Upgrade (`noosphere upgrade`)

Installs a release with install.sh's checks and restarts the node in place.
Left:

- [ ] Name the processes still on the old version on macOS too (only Linux
      shows a replaced program file as deleted).
- [ ] Restart a console or an adapter the same way, not only the node.
- [ ] Run it for real from one published release to the next, on Linux and
      macOS.
