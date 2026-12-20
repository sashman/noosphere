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

Built and tested with the A2A Python SDK against a scratch node (DESIGN.md,
Pattern 6; `docs/a2a.md`). Left:

- [ ] A peer built on a framework's own A2A support (Google ADK, Microsoft
      Agent Framework) announcing work from a real model.
- [ ] Two nodes: a card served on one, checked with `noosphere card` on the
      other, findings crossing the link.
- [ ] Push notifications or streaming, so a peer hears findings without
      polling `GetTask`.

## Observer (`noosphere observe`)

Built and tested with a real headless Claude Code run, recorded spans and a
CloudEvent (DESIGN.md, Pattern 7; `docs/observe.md`). Left:

- [ ] OTLP's protobuf encoding, the default for most exporters (JSON only
      now).
- [ ] A framework's own exporter (OpenAI Agents SDK, LangGraph through
      OpenInference or OpenLLMetry) and Codex, to see what paths they carry.
- [ ] The org observer: a participant that records findings across the org
      and catches the third factory planning the same thing.

## GitHub and Linear together

- [ ] A judge for hosted factories: something that reads other factories'
      intents about their work and decides whether they overlap, instead of
      dropping them (DESIGN.md, Open).
