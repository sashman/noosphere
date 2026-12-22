# Files a node writes

Every file the node, the `noosphere` command, `noosphere-mcp`, the hooks and
the setup scripts write: where, with what mode, what is in it, and whether
you can delete it. Why the modes matter is in
[Local surfaces](../security/local.md#files-and-their-modes); what each
secret allows is in [Keys and key custody](../security/keys.md).

Every file `noosphere` and `noosphere-mcp` write is created readable only by
you (`0600`), and every folder they create is `0700`, whatever your umask:
each sets its umask to `077` when it starts (`noosphere upgrade`, which
installs programs, is the exception), and the node creates its own files
`0600` whatever the umask. The message store, journal, relay log, cursors,
certificates, key changes and remembered participants, which an older
release may have written with your default permissions, are made `0600`
when the node next opens them. Files you write yourself, such as the trust
list, keep the mode you give them.

## Next to the node key

The node key is `~/.config/noosphere/node-key` unless `--key-file` says
otherwise (`$XDG_CONFIG_HOME` replaces `~/.config`). The node keeps its other
files beside it, named after it, or in `--state-dir` when given (still named
after the key), so the key can sit read-only somewhere else, such as a
Kubernetes Secret. The trust list's `.changes` file then goes in
`--state-dir` too. Folders Noosphere creates are `0700`.

| File | Mode | Contents | Safe to delete? |
|---|---|---|---|
| `node-key` | `0600`, never overwritten | The node's Ed25519 private key, in base64 | No: the node becomes a new node, and every trust list and certificate naming the old key is useless |
| `node-key.cert` | `0600` | This node's certificate, under sign-in (`--cert` to move it) | Yes, but the node is refused under `--trust-source idp` until it enrolls again |
| `node-key.refresh-token` | `0600` when created | The identity provider's refresh token, for renewal | Yes; renewal then fails and you run `noosphere enroll` again |
| `node-key.enroll.json` | `0600` | How the node enrolled: the org node's address, the workload kind, a token file's path, the audience; no token | Yes; the certificate is then not renewed |
| `node-key.certs.jsonl` | `0600` | Certificates of other nodes it has taken | Yes, with the node stopped; linked nodes send them again |
| `node-key.certs.revoked.jsonl` | `0600` | Revocations it has taken | Yes, with the node stopped; linked nodes send them again, before certificates |
| `node-key.key-changes.jsonl` | `0600` | This node's own key changes (`noosphere identity --rotate`), signed with both keys | Not soon after a rotation: nodes that were away need the change to take the new key |
| `node-key.journal.jsonl` | `0600` | The journal: ids, scores, reasons, timings; no message text. Kept `--journal-days` (7) | Yes; the history is gone |
| `node-key.members.json` | `0600` | Who has joined: each participant's presence and settings layers (`--remember-participants`) | Yes; each project joins again when its session or adapter next starts |
| `node-key.messages.jsonl` | `0600` | The message store: every message that passed through, **with its text**, and who collected it. A linking node only | Yes, with the node stopped; messages it held are lost, and some may be delivered again |
| `node-key.relay-log.jsonl` | `0600` | What it passed on to other nodes, as signed messages, for catch-up (`--hold-hours`, 24). A linking node only | Yes, with the node stopped; nodes that were away miss what it held |
| `node-key.cursors.json` | `0600` | How far it got in each linked node's log. A linking node only | Yes; it catches up from the start of each log, without duplicates |
| `node-key.lock` | `0600`, empty | Locked while a node runs on this state, so a second node on the same key and state refuses to start (or, with `--wait-for-lock`, waits) | Yes; the lock is released when the node stops, however it stops |

Files ending in `.tmp` beside these are written and renamed into place;
one left behind by a crash can be deleted.

## In the configuration folder

| File | Mode | Written by | Contents | Safe to delete? |
|---|---|---|---|---|
| `~/.config/noosphere/trusted-nodes` | yours | you (`--trust`) | One `<public key> <person> <node name>` line per trusted node | Not while it is your trust source |
| `<trust list>.changes` | `0600` | the node | Key changes it took from other nodes, one JSON line each; the list itself is left as you wrote it | Yes, with the node stopped; changes are taken again from handshakes. Edit it by hand to settle a key conflict |
| `~/.config/noosphere/org-ca` | yours | you (`--org-ca`) | The organisation's public signing keys | Not under `--trust-source idp` |
| `~/.config/noosphere/user.json` | yours | you | The user settings layer | Yes |

## On an org node

`audit.jsonl` and `scim-state.json` go in the node's `--state-dir` when it
is given, else next to the enrollment settings file (`noosphere node
--enroll FILE`), unless the settings name another path (a relative one is
taken from the same folder). The container image and the chart set the
state dir to `/var/lib/noosphere`, so there they are on the volume. The
signing key and revocations files are wherever you put them:

| File | Mode | Contents | Safe to delete? |
|---|---|---|---|
| `audit.jsonl` | `0600` when created | The audit journal; see [Audit and compliance](../security/audit.md) | Keep it as long as your rules say; ship it first |
| `scim-state.json` | `0600` | SCIM users (id, name, active) and groups (members) | Yes, with the node stopped; revocations already made stand, and the provider's next push fills it again |
| the signing key file | `0600`, made by `noosphere cert init` | The organisation's signing key | No, unless you replace the organisation's key |
| the revocations file | `0600` | Revocations appended by `noosphere cert revoke --to`, read with `--revocations` | No: a revocation that has not spread yet would be lost |

## While running

| Path | Mode | Contents | Safe to delete? |
|---|---|---|---|
| `$XDG_RUNTIME_DIR/noosphere/node.sock` (else `<temp dir>/noosphere-$USER/node.sock`) | socket `0600`, folder `0700` when the node makes it; the fallback folder is refused unless it is yours and private | The node's socket | It is removed when the node stops; a stale one is replaced at start |
| `$XDG_RUNTIME_DIR/noosphere/sessions/<session>.*` (else `<temp dir>/noosphere-$USER/sessions/`) | `0600` | Hook state per session: plans published (`.json`), the human's last prompt and the last wake-up (`.turn`, `.wake`), idle and end times, the watcher and its log, and replies kept for the next pause (`.kept.json`, **with their text**) | Yes, between sessions |
| `$XDG_RUNTIME_DIR/noosphere/task-lists/<list>.json` (else under `<temp dir>/noosphere-$USER/`) | `0600` | Pieces of work a Claude Code task list has raised | Yes |

## In a project

| Path | Written by | Contents |
|---|---|---|
| `.noosphere.json` | you | The participant's settings and adapter sections; no secrets |
| `.noosphereignore` (and in subfolders) | you | What the headless ambassador and a hosted factory's judge may not read, in `.gitignore` syntax. See [What an ambassador may read](../guides/nodes/ambassador.md#what-an-ambassador-may-read) |
| `.mcp.json`, `.claude/settings.json`, `.claude/skills/noosphere-ambassador/` | the Claude Code setup script | The MCP server, hooks and the ambassador skill |
| `.codex/config.toml`, `.codex/hooks.json`, a section appended to `AGENTS.md` | the Codex setup script | The MCP server, hooks and rules |
| `opencode.json`, `.opencode/plugins/noosphere.js`, a section appended to `AGENTS.md` | the opencode setup script | The MCP server, the plugin, permission prompts for sends, and rules |
| `.mcp.json`, `.claude/settings.json`, `CLAUDE.md` | the OpenRig seat setup script | The seat's MCP server, settings and rules |
| `.noosphere/purpose.json` | the ambassador or `noosphere purpose --refresh`, with `purpose-from: agent` | The purpose an agent worked out, when, and the commit the project was at |
| `.noosphere/<system>-state.json` | adapters (`rig`, `beads` and others) | Where the adapter got to: the last event read, work raised, holds to end |
| `.noosphere/<system>-targets.json` | hosted adapters and the A2A endpoint | Where each announced piece of work lives, and message ids already handled. Written whole to a temporary file and renamed, mode 0600; a file that does not parse is kept as `.json.bak` and logged. The GitHub, Linear and Devin adapters drop a record unused for `keep-days` (90 by default); the A2A endpoint's records are kept |
| `.noosphere/work/`, `.noosphere/inbox/`, `.noosphere/approvals/` | the OpenRig adapter | Notes, mesh messages and approval questions for rig work items, **with message text** |

The setup scripts refuse to overwrite a file that exists, and write
nothing outside the project. Leave `.noosphere/` out of version control,
along with any token file you keep in the project.

## Installed

| Path | Written by | Contents |
|---|---|---|
| `~/.local/bin/noosphere`, `~/.local/bin/noosphere-mcp` | `install.sh`, `noosphere upgrade` | The binaries (`--bin-dir`) |
| `~/.local/share/noosphere/integrations/` | `install.sh`, `noosphere upgrade` | The setup scripts and templates (`--share-dir`) |
