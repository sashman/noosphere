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
- **Planted folders are refused.** Without `$XDG_RUNTIME_DIR` (some
  containers, some SSH logins), the socket goes in the shared temp folder,
  where another user could create `noosphere-<you>` first and listen in it.
  So the node and every client (hooks, `noosphere-mcp`, the command line)
  refuse that fallback folder unless it is a real folder, not a link, that
  you own; the node takes group and other access off one you own, and a
  client refuses one that still has it. A folder you name yourself
  (`--socket`, `$NOOSPHERE_SOCKET`) or under `$XDG_RUNTIME_DIR` may be
  shared on purpose, as a container volume is: there only a link in the
  folder's place is refused. Either way a client refuses a socket that is
  a link or that belongs to another user (root aside).
- **Hook state** lives in the same folder (`sessions/`, `task-lists/`),
  made `0700` and checked the same way, strictly: it must be yours. Its
  files steer watchers and one holds replies a hook later puts into the
  session as mesh messages, so a planted file would be injected, not just
  read. If the folder is not yours, hooks keep and read no state.

<strong class="st">Limit.</strong> Another user can still create
`noosphere-<you>` in the shared temp folder first. Noosphere then refuses
it rather than use it, so the node does not start. On a shared machine, set
`$XDG_RUNTIME_DIR` or `$NOOSPHERE_SOCKET` to a folder only you can write.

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
- **Host check on every route.** `/mcp`, `/gate` and `/a2a` alike refuse
  a request whose `Host` is not `localhost`, `127.0.0.1`, `::1`, the listen
  address or an `--allow-host` name, even with the right token, so a web
  page cannot reach them by rebinding its own name to this address.
- **Plain HTTP.** It does not serve TLS. Off loopback, run it on a network
  that encrypts (a tailnet), or behind a TLS proxy, or the token travels in
  clear.
- Every client that connects speaks as the project's one participant, and
  sends still need approval (see
  [Agents and untrusted text](agents.md#approval-of-every-send)).

<strong class="st">Limit.</strong> On loopback without `--token-file`, any
process on the machine can call them, and through `/a2a` it could publish
as the participant, since the A2A caller answers its own approval
question. Give `--token-file` on a machine you share.

## Files and their modes

Everything Noosphere writes is readable only by you, whatever your umask
(the exact modes are in [Files a node writes](../reference/files.md)). That
matters beyond the keys and tokens: the message store
(`node-key.messages.jsonl`) holds the text of every message that passed
through the node, and the journal, certificates, remembered participants
and hook state say who worked on what. The node creates its own files
`0600` itself, so a program that embeds it without setting the umask gets
the same modes. The message store, journal, relay log, link cursors,
certificates, key changes and remembered participants are made `0600` when
the node opens them, in case an older release wrote them with your default
permissions.

<strong class="st">Limit.</strong> Other files an older release wrote, and
the folder `~/.config/noosphere` if an older release made it, keep the
permissions they had until rewritten. Run `chmod -R go= ~/.config/noosphere`
once after upgrading on a machine you share. Every file, its mode and
whether it is safe to delete is in
[Files a node writes](../reference/files.md).

## Secrets stay out of committed files

`.noosphere.json` is meant to be committed with a project, so no secret has
a key in it. Tokens and webhook secrets are read from the environment or
from a file you name; each adapter section names the variable it reads, so
you can point it at another. Every secret, where Noosphere reads it and
what it allows is in [Keys and key custody](keys.md#the-table). Webhooks
from GitHub and Linear are checked against their HMAC signature before
anything is read from them. A token file you keep inside a project
(`.noosphere/mcp-token`, say) must be left out of version control.

## Setup scripts write only to the project

The setup scripts for Claude Code, Codex, opencode and an OpenRig seat
write only inside the folder you give them: `.mcp.json`,
`.claude/settings.json` and the ambassador skill; `.codex/`; `opencode.json`
and `.opencode/plugins/`; and the Noosphere section appended to
`AGENTS.md` or written to a seat's `CLAUDE.md`. They refuse to overwrite a
file that exists, and never touch `~/.claude`, `~/.codex` or
`~/.config/opencode`. They refuse a path with whitespace or any of
`| & " ' \` rather than write it into config, and hook commands quote the
binary's path. Codex loads them only for a project you trust, and
asks you to trust each new hook.

`install.sh` writes only to its two install folders
(`~/.local/bin` and `~/.local/share/noosphere` by default); see
[Audit and compliance](audit.md#release-integrity).

<strong class="st">Check.</strong> A project's `.noosphere.json` chooses
which program the headless ambassador runs (`ambassador.command`) and
which socket clients use. Read it before you run `noosphere ambassador` in
a repository you did not write. Commands look for it from the working
folder up to the repository root (the first folder holding `.git`) or your
home folder, not in shared parents such as `/tmp`, and ignore one owned by
another user or writable by others.

Next: [Between machines](network.md).
