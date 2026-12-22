# Security settings

Every setting, flag and environment variable that changes what Noosphere
protects, with its default, where it is set, and the page that explains it.
Every other key is in [Configuration](config.md) and every flag in
[Command line](cli.md).

"Where" uses these names:

- **Setting**: any settings layer, most specific first: the project's
  `.noosphere.json` (`"settings"`), the user's `user.json`, or the org
  layer (`noosphere node --org FILE`). See
  [Configuration](config.md#settings-and-their-layers).
- **Project**: a section of the project's `.noosphere.json`.
- **Node flag**, **MCP flag**, **CLI flag**: a command-line flag.
- **Enrollment** and **Console sign-in**: the org node's settings files
  (`noosphere node --enroll FILE`, `noosphere console --sign-in FILE`).

## Agents and sessions

| Setting | Default | Where | Explained in |
|---|---|---|---|
| `participate` | `false` | Setting | [Security at a glance](../security/README.md) |
| `session-sends` | `ask` | Setting | [Agents and untrusted text](../security/agents.md#approval-of-every-send) |
| `wake-idle-session` | `true` | Setting | [Agents and untrusted text](../security/agents.md#a-woken-turn-is-report-only) |
| `woken-turn` | `report-only` | Setting | [Agents and untrusted text](../security/agents.md#a-woken-turn-is-report-only) |
| `may-instruct` | `[]` (not built: ignored) | Setting | [Agents and untrusted text](../security/agents.md#authority) |
| `relevance-hourly-budget` | none | Setting | [Threat model](../security/threat-model.md#a-peer-factory) |
| `ambassador.send-replies` | `true` | Project | [Agents and untrusted text](../security/agents.md#the-headless-ambassador) |
| `ambassador.command` | `claude` or `codex` | Project | [Local surfaces](../security/local.md#setup-scripts-write-only-to-the-project) |
| `gate.on-unreachable` | `allow` | Project | [Known limits](../security/limits.md#agents-and-approval) |
| `gate.on-finding` | `ask` | Project | [Gate shims](../guides/connect/gate.md#settings) |
| `$NOOSPHERE_APPROVAL` | unset; `permission` in opencode's setup | environment of `noosphere-mcp` | [Agents and untrusted text](../security/agents.md#approval-of-every-send) |

## What leaves the machine

| Setting | Default | Where | Explained in |
|---|---|---|---|
| `share-plans` | `on-match` | Setting | [What leaves your machine](../security/what-leaves.md#only-on-a-match) |
| `--report` | `counts` | Node flag | [What leaves your machine](../security/what-leaves.md#to-the-org-node-as-counts) |
| `--report-every` | `900` seconds | Node flag | [What leaves your machine](../security/what-leaves.md#to-the-org-node-as-counts) |
| `observe.share` | `false` | Project | [What leaves your machine](../security/what-leaves.md#never) |
| `--journal` | `on` | Node flag | [Audit and compliance](../security/audit.md#the-nodes-journal-is-a-different-record) |
| `--journal-days` | `7` | Node flag | [Audit and compliance](../security/audit.md#the-nodes-journal-is-a-different-record) |
| `--remember-participants` | `on` | Node flag | [Files a node writes](files.md) |

## Local surfaces

| Setting | Default | Where | Explained in |
|---|---|---|---|
| `--socket`, `$NOOSPHERE_SOCKET` | `$XDG_RUNTIME_DIR/noosphere/node.sock` | CLI flag, environment, or `socket` in Project | [Local surfaces](../security/local.md#the-nodes-socket) |
| `noosphere console --port` | `0` (a free port), on 127.0.0.1 | CLI flag | [Local surfaces](../security/local.md#the-console) |
| `noosphere-mcp --listen` | none (stdio) | MCP flag | [Local surfaces](../security/local.md#noosphere-mcp-over-http) |
| `noosphere-mcp --token-file` | none; required off loopback | MCP flag | [Local surfaces](../security/local.md#noosphere-mcp-over-http) |
| `noosphere-mcp --allow-host` | none | MCP flag | [Local surfaces](../security/local.md#noosphere-mcp-over-http) |

## Links and trust

| Setting | Default | Where | Explained in |
|---|---|---|---|
| `--listen` | none: no listener | Node flag | [Between machines](../security/network.md#who-may-connect) |
| `--key-file` | `~/.config/noosphere/node-key` | Node flag | [Keys and key custody](../security/keys.md) |
| `--trust` | `~/.config/noosphere/trusted-nodes` | Node flag | [Identity and access](../security/identity.md#trust-list-or-sign-in) |
| `--trust-source` | `file`: a trust list, so a small team sees no change | Node flag | [Identity and access](../security/identity.md#trust-list-or-sign-in) |
| `--org-ca` | `~/.config/noosphere/org-ca` | Node flag | [Identity and access](../security/identity.md#certificates) |
| `--cert` | `node-key.cert` next to the key | Node flag | [Identity and access](../security/identity.md#certificates) |
| `--reload-trust-every` | `5` seconds | Node flag | [Between machines](../security/network.md#refused-keys) |
| `--take-key-changes` | `on` | Node flag | [Between machines](../security/network.md#replacing-a-key) |
| `--revocations` | none | Node flag (org node) | [Identity and access](../security/identity.md#cutting-someone-off) |
| `--hold-hours` | `24` | Node flag | [Between machines](../security/network.md#what-a-link-may-do) |

## Sign-in and enrollment

| Setting | Default | Where | Explained in |
|---|---|---|---|
| `--enroll` | none | Node flag (org node) | [Identity and access](../security/identity.md#enrolling-a-persons-node) |
| `required-group` | `noosphere-members` | Enrollment | [Identity and access](../security/identity.md#enrolling-a-persons-node) |
| `person-hours` | `168` (7 days) | Enrollment | [Identity and access](../security/identity.md#certificates) |
| `signing-key` or `signer` | one is required | Enrollment | [Keys and key custody](../security/keys.md#keeping-the-organisations-signing-key-safe) |
| `services[].claims` | required, at least one | Enrollment | [Identity and access](../security/identity.md#service-nodes) |
| `services[].audience` | `noosphere` | Enrollment | [Identity and access](../security/identity.md#service-nodes) |
| `services[].node-prefix` | `""` | Enrollment | [Identity and access](../security/identity.md#service-nodes) |
| `services[].hours` | `24` | Enrollment | [Identity and access](../security/identity.md#certificates) |
| `noosphere cert issue --hours` | `168` for a person's node, `24` for a service node | CLI flag | [Certificate](formats.md#certificate) |
| Longest certificate | 90 days, fixed; revocations older than that are let go | none | [Certificate](formats.md#certificate) |
| Renewal | two thirds of the way through a certificate's life; `noosphere enroll --renew` at once | none | [Identity and access](../security/identity.md#certificates) |
| `scim.token-file` | required with `scim`; at least 32 characters | Enrollment | [Keys and key custody](../security/keys.md) |
| `audit` | `audit.jsonl` | Enrollment, Console sign-in | [Audit and compliance](../security/audit.md#the-audit-journal) |
| `public-url` | required | Console sign-in | [Identity and access](../security/identity.md#the-org-console) |
| `allow` | nobody | Console sign-in | [Identity and access](../security/identity.md#the-org-console) |
| `session-hours` | `8` | Console sign-in | [Identity and access](../security/identity.md#the-org-console) |
| `$NOOSPHERE_OIDC_CLIENT_SECRET` | none | environment of an enrolling node | [Keys and key custody](../security/keys.md) |
| `oidc.client-secret-file`, `$NOOSPHERE_CONSOLE_CLIENT_SECRET` | none | Console sign-in, environment | [Keys and key custody](../security/keys.md) |
| `proxy.header`, `proxy.issuer`, `proxy.audience` | required with `proxy` | Console sign-in | [Identity and access](../security/identity.md#the-org-console) |

## Installs and upgrades

| Setting | Default | Where | Explained in |
|---|---|---|---|
| `install.sh --attestation`, `$NOOSPHERE_ATTESTATION` | `auto` | install script flag, environment | [Audit and compliance](../security/audit.md#release-integrity) |
| `noosphere upgrade --attestation` | `auto` | CLI flag | [Audit and compliance](../security/audit.md#release-integrity) |
| `install.sh --from`, `$NOOSPHERE_RELEASES_URL`; `noosphere upgrade --from` | the GitHub releases page | install script flag, environment, CLI flag | [Audit and compliance](../security/audit.md#release-integrity) |

## Secrets read from the environment

Every secret Noosphere reads, from the environment or a file, with where it
lives and how to replace it, is in
[Keys and key custody](../security/keys.md#the-table).
