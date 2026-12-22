# Local surfaces

This page covers what Noosphere exposes on your own machine: the node's
socket, the console, the HTTP endpoints of `noosphere-mcp`, the files it
writes and where secrets go. What crosses the network is on the next page,
[Between machines](network.md).

## The node's socket

Everything on your machine (hooks, `noosphere-mcp`, the ambassador, the
console, the command line) talks to the node over one Unix socket. The node
has no HTTP of its own.

- **Where.** `--socket`, else the project's setting, else
  `$NOOSPHERE_SOCKET`, else `$XDG_RUNTIME_DIR/noosphere/node.sock`, else
  `<temp dir>/noosphere-$USER/node.sock`.
- **Who can use it.** The node creates the socket's folder readable only by
  you (mode `0700`) and the socket itself as `0600`. Anything that can open
  the socket can act as any participant on the node: there is no further
  check of who is calling.

<strong class="st">Limit.</strong> The folder's mode is set only when the
node creates it. Without `$XDG_RUNTIME_DIR` (some containers, some SSH
logins), the socket goes in the shared temp folder, where another user
could create `noosphere-<you>` first. On a shared machine, set
`$XDG_RUNTIME_DIR` or `$NOOSPHERE_SOCKET` to a folder only you can write.
Hooks keep their state in `$XDG_RUNTIME_DIR/noosphere/sessions`, falling
back to `<temp dir>/noosphere/sessions`, which is shared by every user of
the machine; one file there holds the text of replies kept for a
session's next pause.

## The console

`noosphere console` serves a read-only page that reads the node over its
socket:

- It listens on 127.0.0.1 only, on `--port` (default: a free one).
- Its address carries a random 24-byte token, new each run, printed once.
  A request without it is refused.
- A request whose `Host` is not `127.0.0.1:<port>` or `localhost:<port>` is
  refused, which stops DNS rebinding; so is one whose `Origin` is not the
  console's own.
- It answers `GET` only. Every response carries a strict
  Content-Security-Policy, `no-referrer`, `no-store` and `nosniff`.
- The live page loads no web fonts or anything else from other sites, so
  opening it tells no other site anything.

A person's console shows message text. It cannot be served to other
machines: `--sign-in` is refused unless the node is an org node, whose
console strips every message down to its scope. See
[Identity and access](identity.md#the-org-console).

## `noosphere-mcp` over HTTP

Over stdio, `noosphere-mcp` is a child of one session and opens no port.
With `--listen`, it serves a whole factory on one address: MCP at `/mcp`,
the gate at `/gate`, A2A at `/a2a`, and the signed Agent Card and its key
at `/.well-known/agent-card.json` and `/.well-known/jwks.json`.

- **Off loopback, a bearer token is required.** It refuses to start on a
  non-loopback `--listen` without `--token-file`, and the token must be at
  least 16 characters. `/mcp`, `/gate` and `/a2a` then refuse a request
  without `Authorization: Bearer <token>`, compared in constant time. The
  card and key stay public, as A2A expects.
- **Host check on `/mcp`.** A `Host` that is not `localhost`, `127.0.0.1`,
  `::1`, the listen address or an `--allow-host` name is refused.
- **Plain HTTP.** It does not serve TLS. Off loopback, run it on a network
  that encrypts (a tailnet), or behind a TLS proxy, or the token travels in
  clear.
- Every client that connects speaks as the project's one participant, and
  sends still need approval (see
  [Agents and untrusted text](agents.md#approval-of-every-send)).

Every route, `/mcp`, `/gate` and `/a2a` alike, refuses a request whose
`Host` is not loopback, the listen address or an `--allow-host` name, so a
web page cannot reach them by rebinding its own name to this address.

<strong class="st">Limit.</strong> On loopback without `--token-file`, any
process on the machine can call them, and through `/a2a` it could publish
as the participant, since the A2A caller answers its own approval
question. Give `--token-file` on a machine you share.

## Files and their modes

Everything Noosphere writes is readable only by you, whatever your umask:
`noosphere` and `noosphere-mcp` set their umask to `077` when they start,
so every file they create is `0600` and every folder `0700`. That covers the
keys and tokens, and also the message store (`node-key.messages.jsonl`,
which holds the text of messages that passed through the node), the
journal, certificates, remembered participants and hook state. The message
store and the journal are made `0600` when the node opens them, in case an
older release wrote them with your default permissions.

<strong class="st">Limit.</strong> Other files an older release wrote, and
the folder `~/.config/noosphere` if an older release made it, keep the
permissions they had until rewritten. Run `chmod -R go= ~/.config/noosphere`
once after upgrading on a machine you share. Every file, its mode and whether it is safe to
delete is in [Files a node writes](../reference/files.md).

## Secrets stay out of committed files

`.noosphere.json` is meant to be committed with a project, so no secret has
a key in it. Tokens and webhook secrets are read from the environment or
from a file you name:

| Secret | Where Noosphere reads it |
|---|---|
| GitHub adapter token and webhook secret | `$NOOSPHERE_GITHUB_TOKEN`, `$NOOSPHERE_GITHUB_WEBHOOK_SECRET` |
| Linear adapter token and webhook secret | `$NOOSPHERE_LINEAR_TOKEN`, `$NOOSPHERE_LINEAR_WEBHOOK_SECRET` |
| Devin service user's key | `$NOOSPHERE_DEVIN_TOKEN` |
| MCP HTTP bearer token | the file given to `--token-file` |
| SCIM bearer token | `token-file` in the enrollment settings |
| Console client secret | `client-secret-file`, or `$NOOSPHERE_CONSOLE_CLIENT_SECRET` |

Each adapter section names the variable it reads, so you can point it at
another. Webhooks from GitHub and Linear are checked against their HMAC
signature before anything is read from them. A token file you keep inside
a project (`.noosphere/mcp-token`, say) must be left out of version
control. All of them are listed in [Keys and key custody](keys.md).

## Setup scripts write only to the project

The setup scripts for Claude Code, Codex, opencode and an OpenRig seat
write only inside the folder you give them: `.mcp.json`,
`.claude/settings.json` and the ambassador skill; `.codex/`; `opencode.json`
and `.opencode/plugins/`; and the Noosphere section appended to
`AGENTS.md` or written to a seat's `CLAUDE.md`. They refuse to overwrite a
file that exists, and never touch `~/.claude`, `~/.codex` or
`~/.config/opencode`. Codex loads them only for a project you trust, and
asks you to trust each new hook.

`install.sh` writes only to its two install folders
(`~/.local/bin` and `~/.local/share/noosphere` by default); see
[Audit and compliance](audit.md#release-integrity).

<strong class="st">Check.</strong> A project's `.noosphere.json` chooses
which program the headless ambassador runs (`ambassador.command`) and
which socket clients use. Read it before you run `noosphere ambassador` in
a repository you did not write.

Next: [Between machines](network.md).
