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

## Nodes that don't listen (`noosphere node` with only `--peer`)

From field test 15 (issues #1, #2, #3): a laptop that can reach the org node
but not be reached by it. Publishing works and messages reach it, through
catch-up. The org node never dials it, so it learns only what the node sends.

- [ ] List its participants on the org node and other nodes, from the link it
      opened.
- [ ] Count it in `delivered to`, in traces and on the org console, so its
      sender doesn't see "reached nobody".
- [ ] Hold a plan when its only listener is such a node (the hook decided
      "nobody heard the plan" and went on; the plan was fetched 0.5 s later).
- [ ] Let others fetch its plans over the link it opened, so `on-match` works
      without `share-plans: full`.
- [ ] Send what it published while the org node was down once the link is
      back (the org node catches up only from nodes it dials).
- [ ] An automated test for all of the above (#2, test 6).

## Links

- [ ] Encrypt links, with the node keys already on the trust list, so a link
      through a public tunnel doesn't carry messages in clear.
- [ ] A way to stop a node in tests, its links included, so an org node
      restart can be tested in-process (#2, test 4 was checked with real
      processes: both laptops relinked and an intent published while the org
      node was down arrived once).

## Sessions

- [ ] Show a finding that arrives while Claude Code asks the human to approve
      a plan: no hook runs then, so it waits for the end of the turn.

## Console conversations (`noosphere console`, Conversations view)

- [ ] Show follow-ups deeper than one reply. A conversation starts only at an
      intent or ask sent to the mesh and draws only direct replies to it and
      receipts on those, so an ask that answers a finding, and its answer,
      appear only in `noosphere trace` and `noosphere messages` (#3).
