# Audit and compliance

An organisation that runs Noosphere needs two records: who was let in, and
proof that the binaries are the ones that were built. This page covers the
audit journal, how it differs from the node's journal, and how to check a
release. The events it records were introduced in
[Identity and access](identity.md).

## The audit journal

An org node that enrolls nodes (`noosphere node --enroll <settings>`)
appends one JSON line to its audit journal for each event below. The org
console run with `--sign-in` appends to the same file by default.

| `kind` | When | Fields besides `at_ms`, `by` and `kind` |
|---|---|---|
| `enroll` | a node enrolled, renewed (the same key enrolling again) or was refused | `node`, `state` (`enrolled`, `renewed`, `refused`); when let in, `person`, `node_kind`, `subject`, `groups` and `until`; when refused, `reason` |
| `revoke` | the org node took a revocation | `revoked` (the `subject`, `node`, `key` and `before` it covers), `reason`, `issuer`, and `from`: `file`, `scim`, or the node that passed it on |
| `console` | someone signed in to the org console, was refused, opened it or signed out | `state` (`signed-in`, `refused`, `opened`, `signed-out`), `who` when known, and `reason` and `path` for a refusal |

`by` is the node's name for entries the node writes, and `console` for
those the console writes. A line looks like this:

```json
{"at_ms":1797927644117,"by":"org","kind":"enroll","node":"laptop","person":"alice","state":"enrolled","until":1798532444}
```

- **Where.** `audit` in the enrollment settings and in the console's
  sign-in settings: a path relative to that settings file's folder,
  `audit.jsonl` by default, or `off` for none. See
  [Configuration](../reference/config.md#enrollment-settings).
- **On disk.** Created readable only by the org node's user (`0600`).
  Each entry is one write, so the node and the console never interleave
  lines. A write that fails is logged and does not stop enrollment.
- **Kept.** Appended, never pruned or rewritten by Noosphere. How long to
  keep it is your organisation's rule.
- **Shipping it.** Point the log agent you already run at it (Vector,
  Fluent Bit, the OpenTelemetry Collector's `filelog` receiver) and send it
  to your log store or SIEM as it is written. That is also what makes it
  trustworthy: see the limit below.

<strong class="st">Limit.</strong> The file is not tamper-evident. Whoever
controls the org node can rewrite it; a copy shipped off the machine as it
is written cannot be rewritten after the fact.

<strong class="st">Not built.</strong> Carrying the audit journal in the
OpenTelemetry export, which is itself not built yet.

The audit journal records sign-in and access. It does not record mesh
traffic, and nothing a person's node does: a person's node has no audit
journal. See [Read the audit journal](../guides/watch/audit.md).

## The node's journal is a different record

Every node, a person's or an org node, keeps a journal of what happened
around each message, next to its key (`node-key.journal.jsonl`).

| | Node journal | Audit journal |
|---|---|---|
| Who keeps it | every node | an org node that enrolls, and its console |
| What it records | traffic: who was checked and how they scored, what was passed on, fetched and collected, links, approvals asked and answered, and copies of `enroll` and `revoke` events | enrollment, revocation and console access |
| Content | ids, scope, scores, reasons, timings; no message text | names, groups, reasons; no message text |
| Kept | seven days (`--journal-days`), then pruned | until you delete it |
| Off | `--journal off` | `"audit": "off"` |
| Mode | `0600` | `0600` |
| Read with | `noosphere trace`, the console | your log store |

Use the node journal to answer "what happened to this plan"; use the audit
journal to answer "who was let in, and when". Each entry kind is listed in
[Journal and audit entries](../reference/journal.md).

Only the node writes `enroll` and `revoke` entries to its journal: a
participant's `note` of either kind is refused. The audit journal is still
the record to keep for those events, since the node journal is pruned.

## Release integrity

Every release is built by GitHub Actions from a `v*` tag, and the workflow
refuses a tag that does not match the version in the code. Each release
carries:

- archives for Linux (x86_64, arm64, static musl builds) and macOS (arm64,
  x86_64), each holding `noosphere`, `noosphere-mcp` and the setup scripts;
- `SHA256SUMS`, covering every archive and `install.sh`;
- a GitHub build-provenance attestation for each, saying which workflow
  run built it from which commit.

`install.sh` and `noosphere upgrade` check both:

- **The checksum, always.** A mismatch stops the install.
- **The attestation, with `gh attestation verify`,** under `--attestation`
  (or `$NOOSPHERE_ATTESTATION` for `install.sh`): `auto`, the default,
  checks when `gh` is installed and signed in and otherwise says it
  skipped; `require` refuses to install without the check; `skip` does
  not check.

```sh
curl -fsSL https://github.com/sashman/noosphere/releases/latest/download/install.sh -o install.sh
sh install.sh --attestation require
noosphere upgrade --attestation require
```

<strong class="st">Limit.</strong> The checksum file comes from the same
release as the archive, so on its own it catches a broken download, not a
forged release; the attestation is what ties the archive to this
repository's build. Piping `install.sh` straight into `sh` runs it
unchecked; download it first, as above, if that matters to you.

<strong class="st">Not built.</strong> Signed and notarised macOS binaries.

See [Install](../start/install.md) and [Upgrade](../guides/nodes/upgrade.md).

Next: [Security review checklist](checklist.md).
