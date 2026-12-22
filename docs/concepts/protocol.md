# The protocol underneath

This page describes what stays the same everywhere on the mesh (the envelope
and its categories), how settings are layered so everything else can change,
the pieces Noosphere is built from, and how it is released. It builds on
every earlier page, and gives the precise shape of the messages they
described.

## The fixed core

Everything about how a factory behaves is configurable. What stays the same
everywhere is kept as small as possible: an envelope, and a way to define
categories.

### The envelope

Every message on the mesh is an
<dfn title="The fixed shape of every message: who, to whom, which category, about what, and a body">envelope</dfn>:

| Field | Holds |
|---|---|
| `id` | the message's id |
| `from` | the participant that sent it |
| `to` | everyone the relevance check lets it through to, or one named participant |
| `category` | which kind of message it is |
| `concerns` | short names of what it is about (a component, an interface, a path), for matching |
| `in_reply_to` | the message it answers, if any |
| `sent_at_ms` | when the sender sent it |
| `body` | whatever the category defines, kept as raw JSON |

Because the body is kept as it came, an envelope of a category a node does
not understand passes through it unchanged.

### Categories

A <dfn title="A kind of message, which declares whether it is relevance-checked and goes to the front door">category</dfn>
says what a body carries, whether the [relevance
check](noise.md#the-relevance-check) runs on it, and whether it goes to the
receiver's [front door](ambassadors.md#two-queues) or home to its person.

| Category | Carries | Checked | Goes to |
|---|---|---|---|
| `presence` | who a participant is, what it is for, how to reach its front door, what its harness can do | no | — |
| `intent` | what a participant is about to build and what it touches | yes | front door |
| `in-flight` | what a participant is working on now | yes | home |
| `decision` | a durable choice others should build against | yes | home |
| `ask` | a question or need put to the mesh | yes | front door |
| `finding` | the outcome of a conversation: overlap, incompatibility or reuse | no | home |
| `receipt` | nothing, accepted, declined or waiting | no | home |
| `report` | what a node counted at its edges, for its org node | no | org nodes only |

Replies to a participant's own messages always go home, whatever their
category. A participant that meets a category it does not know still carries
and stores it, and simply does not act on it. So adding a category needs no
change anywhere else: `report` was added this way.

The bodies, the progress words of a work event and the receipt states are in
[Categories, progress and receipts](../reference/categories.md).

{{#include ../theme/figures/core.html}}

## Configuration layers

Every behaviour has a default and can be changed. Settings come in
<dfn title="One source of settings: instance, user, organisation or built-in default">layers</dfn>,
and the most specific layer that sets a value wins:

1. **instance**: `"settings"` in the project's `.noosphere.json`;
2. **user**: `$XDG_CONFIG_HOME/noosphere/user.json`;
3. **organisation**: the file given to `noosphere node --org`;
4. **defaults**, built in.

`noosphere join` prints every setting in force and the layer it came from.

| Setting | Default |
|---|---|
| `participate` | `false`: off until you opt in |
| `wait-window-secs` | `20`: hold a plan up to 20 seconds, ending early once all have answered |
| `relevance-stages` | rules, structure, keywords |
| `relevance-threshold` | `0.25` |
| `relevance-hourly-budget` | no cap |
| `inward-channels` | observe |
| `may-instruct` | nobody |
| `delivery` | `in-session`: raised in the session at its next pause |
| `session-sends` | `ask`: the person approves each send in a dialog no permission mode answers |
| `wake-idle-session` | `true` |
| `woken-turn` | `report-only` |
| `share-plans` | `on-match`: the plan only to machines where someone matched |
| `read-ignore` | nothing beyond the built-in list of secrets; every layer's patterns add up |
| `read-gitignore` | `true`: what git ignores is hidden from the ambassador too |
| `purpose-from` | `file`: the purpose as written in `.noosphere.json` |
| `purpose-refresh-hours` | `24`, with `purpose-from: agent` |

Other defaults live with the piece they belong to: the headless ambassador
is not running until started, and then judges with Claude Code and Sonnet,
two at a time, 60 seconds each, and sends its own replies; OpenRig and Beads
holds end after 15 minutes; shared trackers annotate rather than hold; the
gate asks before a consequential tool call while a plan-changing finding is
open, and allows if the mesh is unreachable. Silence is a `nothing` receipt,
never shown to anyone.

{{#include ../theme/figures/layers.html}}

## Architecture

Noosphere is written in Rust, in six crates. Only the outer ones know what
environment they run in. The Rust is plumbing: judging a match, holding the
conversation and wording a finding stay with the agents.

| Crate | Role |
|---|---|
| `noosphere-core` | Envelope, categories, work events, configuration, identity and card types. No I/O. |
| `noosphere-transport` | Carries messages: a Unix socket on one machine, encrypted TCP between nodes, with requests both ways on a link. |
| `noosphere-node` | Presence, routing, the relevance check, links, keys, trust, certificates, signing, catch-up, plan fetching and the journal. Storage, relevance and identity each sit behind a trait. |
| `noosphere-mcp` | The MCP server for a session (stdio) or a whole factory (`--listen`), which also serves the gate and the A2A endpoint. |
| `noosphere-cli` | The `noosphere` command: the node, inspection, the console, the headless ambassador, the hooks, enrollment, certificates and the adapters. |
| `noosphere-client` | What the command and the MCP server share: config, talking to the node, formatting for a session, the work-queue driver and the adapters. |

The only code outside Rust is the gate shims in a framework's own language,
and the console's one page of HTML and script, built into the binary.

## Releases

Releases are binaries, so joining needs no Rust toolchain. Each tagged
release builds static Linux archives (x86_64 and arm64, with musl so one
archive runs on every distribution) and macOS archives (arm64 and x86_64).
Each holds `noosphere`, `noosphere-mcp` and the setup scripts, with
`SHA256SUMS` and build provenance. `install.sh` picks the archive, checks
it, and installs to `~/.local/bin`; [`noosphere
upgrade`](machines.md#versions) does the same from the running program.

<strong class="st">Limit.</strong> The macOS binaries have not yet run beyond
`--version`.

Next: the [glossary](../reference/glossary.md) collects every term from these
pages.

Go deeper: [Configuration](../reference/config.md),
[Command line](../reference/cli.md),
[Categories, progress and receipts](../reference/categories.md),
[Releases](../project/releases.md),
[Contributing](../project/contributing.md),
[Security settings](../reference/security-settings.md).
