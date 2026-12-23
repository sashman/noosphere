# Command line

Every command and flag of `noosphere` and `noosphere-mcp`. This page is
written from the same definitions the binaries parse, and `cargo test` fails
if it falls behind, so it always matches the release it was built with.
`noosphere <command> --help` prints the same text.

For what the commands are for, start with [Get started](../start/install.md);
for the settings files they read, see [Configuration](config.md).

<!-- generated: noosphere --help; do not edit by hand -->

Options every command takes:

- `--socket <SOCKET>`: The node's socket. Defaults to the project's setting, then $NOOSPHERE_SOCKET, then $XDG_RUNTIME_DIR/noosphere/node.sock.
- `--project <PROJECT>`: Folder to look for .noosphere.json in (and above). Defaults to the current folder.

## `noosphere`

A mesh where software factories talk before they build.

```text
noosphere [OPTIONS] <COMMAND>
```

Commands:

- [`node`](#noosphere-node): Runs the node in the foreground
- [`identity`](#noosphere-identity): Prints this node's line for other nodes' trust lists, making its key pair if it has none yet
- [`enroll`](#noosphere-enroll): Gets this node a certificate from its org node, by its person signing in with the organisation's identity provider. Saved where --cert points; restart the node afterwards
- [`cert`](#noosphere-cert): Node certificates: the organisation's word that a key is a node of one of its people or teams (`--trust-source idp`)
- [`trust`](#noosphere-trust): Trust lists. `check` reads one as a node would, so a list can be checked before it is deployed
- [`card`](#noosphere-card): Checks an A2A Agent Card: whether it is signed, by which node, and whether that node is in the trust list. Takes the card's URL, a site (its /.well-known/agent-card.json is read), or a file
- [`ping`](#noosphere-ping): Checks the node is running
- [`upgrade`](#noosphere-upgrade): Installs the latest release (or --version) over this program, after checking it as install.sh does, then restarts the running node on it and names other Noosphere processes still on the old one
- [`leave`](#noosphere-leave): Takes this project's participant off the mesh until it joins again (any hook, tool or command in the project joins it). The node also forgets it, so a restart does not bring it back
- [`participants`](#noosphere-participants): Lists participants on the mesh
- [`trace`](#noosphere-trace): Shows what happened to one conversation, as this node's journal recorded it: who was checked and how they scored, where it was passed on, who fetched the plan, who collected it and who answered. Takes the id of any message in the conversation
- [`console`](#noosphere-console): Serves the console: a page on this machine showing what the node recorded, live. Read-only. Prints the page's address, with a token that changes each run; requests without it are refused
- [`messages`](#noosphere-messages): Lists recent messages, newest first
- [`join`](#noosphere-join): Joins the mesh as this project's participant and shows the settings in force, with the layer each came from
- [`intent`](#noosphere-intent): Publishes an intent as this project's participant
- [`inbox`](#noosphere-inbox): Collects messages held for this project's participant
- [`purpose`](#noosphere-purpose): Shows this project's purpose and where it comes from. With `purpose-from: agent`, `--refresh` works it out again now with a headless run (the ambassador's engine, reading what the read rules show), keeps it, and joins with it; the ambassador does this by itself as the project changes
- [`ambassador`](#noosphere-ambassador): Answers the mesh for this project in the background: judges each intent and ask with a headless Claude Code run, replies, and leaves notes for the human's session. Runs until stopped
- [`rig`](#noosphere-rig): Speaks for an OpenRig rig: raises new work and mesh messages with the rig's ambassador seat as work items, and holds new work while the seat asks the mesh. Needs an "openrig" section in .noosphere.json. Runs until stopped
- [`beads`](#noosphere-beads): Speaks for a project whose work is kept in Beads: polls `bd` for new issues, raises each new piece of work with the ambassador as an issue assigned to it, and holds the work on it. Needs a "beads" section in .noosphere.json. Runs until stopped
- [`github`](#noosphere-github): Speaks for repositories as a GitHub App: receives its webhooks, tells the mesh when an agent is given an issue or opens a pull request, and posts what comes back on the issue. Holds only if asked, with a check run. Needs a "github" section in .noosphere.json and the webhook secret in $NOOSPHERE_GITHUB_WEBHOOK_SECRET. Runs until stopped
- [`linear`](#noosphere-linear): Speaks for a Linear workspace as an agent: receives its webhooks, tells the mesh when an issue is delegated to an agent, and posts what comes back on the issue or in Noosphere's own agent session. Holds only if asked, by moving the issue to a state. Needs a "linear" section in .noosphere.json, the token in $NOOSPHERE_LINEAR_TOKEN and the webhook secret in $NOOSPHERE_LINEAR_WEBHOOK_SECRET. Runs until stopped
- [`devin`](#noosphere-devin): Speaks for an organization's Devin sessions: polls Devin's API, tells the mesh about each new session, and sends what comes back into the session as a message while it is working. Never holds. Needs a "devin" section in .noosphere.json, a service user's key in $NOOSPHERE_DEVIN_TOKEN and the organization in devin.org or $NOOSPHERE_DEVIN_ORG. Runs until stopped
- [`observe`](#noosphere-observe): Receives this factory's telemetry (OpenTelemetry over OTLP/HTTP as JSON, and CloudEvents) and tells the node every few minutes which repository and folders the factory was seen working in, so other factories' intents that touch them reach it. Settings in an "observe" section of .noosphere.json. Runs until stopped
- [`gate`](#noosphere-gate): Answers a framework's check before a tool call: reads one JSON request on stdin (`{"tool", "args"}`, or `{"op": "answer", "findings", "approved"}`) and prints the answer. What the shims in integrations/ call. See docs/guides/connect/gate.md
- [`hook`](#noosphere-hook): Runs as a Claude Code or Codex hook. Reads the hook input on stdin

## `noosphere node`

Runs the node in the foreground.

```text
noosphere node [OPTIONS]
```

- `--org <ORG>`: JSON file with the organisation layer of settings. Also `$NOOSPHERE_ORG`.
- `--health <HEALTH>`: Serve health checks over HTTP on this address, as host:port: `/livez` answers while the process runs, `/readyz` once the node listens. For Kubernetes probes. Off unless given. Also `$NOOSPHERE_HEALTH`.
- `--log-format <LOG_FORMAT>`: How the node logs, to stderr: `text`, or `json` (one object a line) for a log collector. One of `text`, `json`. Default `text`. Also `$NOOSPHERE_LOG_FORMAT`.
- `--wait-for-lock`: When another node already runs on this key's state, wait for it to stop instead of refusing to start. For a container platform that may start the new copy before the old one has stopped. Also `$NOOSPHERE_WAIT_FOR_LOCK`.
- `--name <NAME>`: This node's name among linked nodes. Defaults to the host name. Also `$NOOSPHERE_NAME`.
- `--listen <LISTEN>`: Where to listen for links from other nodes, as host:port. Use an address only trusted machines reach, such as a Tailscale address. Also `$NOOSPHERE_LISTEN`.
- `--advertise <ADVERTISE>`: Where other nodes can reach the link listener, if not --listen. Shown in their logs and journals; they do not dial it. Also `$NOOSPHERE_ADVERTISE`.
- `--peer <PEERS>`: A node to link to, as host:port. Repeat for more. Links are encrypted and carry requests both ways, so a node that cannot be reached (no --listen) is still a full member through its --peer. Also `$NOOSPHERE_PEERS`.
- `--person <PERSON>`: The person this node belongs to. Its participants are known on other machines as person/node/participant. Defaults to $USER. Also `$NOOSPHERE_PERSON`.
- `--key-file <KEY_FILE>`: This node's key pair, made on first use. Defaults to ~/.config/noosphere/node-key. Also `$NOOSPHERE_KEY_FILE`.
- `--state-dir <STATE_DIR>`: Where the node keeps what it writes: the message store, journal, relay log, cursors, certificates, key changes, remembered participants, and on an org node the audit journal and SCIM state. Defaults to next to the key, so the key can be read-only (a Kubernetes Secret) and this a volume. Also `$NOOSPHERE_STATE_DIR`.
- `--trust <TRUST>`: The trusted nodes: one `<public key> <person> <node name>` per line, as `noosphere identity` prints them. Required with --listen or --peer. Defaults to ~/.config/noosphere/trusted-nodes. Also `$NOOSPHERE_TRUST`.
- `--reload-trust-every <RELOAD_TRUST_EVERY>`: How often to read the trust list again, in seconds, so adding, replacing or removing a node's line takes effect without a restart: links whose key is no longer listed close at once. 0 reads it only at start. Default `5`. Also `$NOOSPHERE_RELOAD_TRUST_EVERY`.
- `--take-key-changes <TAKE_KEY_CHANGES>`: Take another node's new key when it is signed by the key trusted for it now (`noosphere identity --rotate` on that node). Kept next to the trust list, in `<trust list>.changes`. Off, a new key must be put in the trust list by hand. One of `on`, `off`. Default `on`. Also `$NOOSPHERE_TAKE_KEY_CHANGES`.
- `--trust-source <TRUST_SOURCE>`: Where trust comes from. `file`: the trust list names every trusted key. `idp`: a node is trusted while it holds a certificate signed by the organisation's key (`--org-ca`), issued at sign-in (`noosphere enroll`) or by `noosphere cert issue`; a trust list, if present, still counts and comes first. One of `file`, `idp`. Default `file`. Also `$NOOSPHERE_TRUST_SOURCE`.
- `--org-ca <ORG_CA>`: The organisation's signing keys, one public key per line, for `--trust-source idp`. Defaults to ~/.config/noosphere/org-ca. Also `$NOOSPHERE_ORG_CA`.
- `--cert <CERT>`: This node's certificate, for `--trust-source idp`. Defaults to next to the key, as node-key.cert. Also `$NOOSPHERE_CERT`.
- `--revocations <REVOCATIONS>`: Revocations to take and pass on, as `noosphere cert revoke` writes them, read again at each trust reload. For the org node. Also `$NOOSPHERE_REVOCATIONS`.
- `--enroll <ENROLL>`: Enroll nodes whose person signs in with the organisation's identity provider: a JSON file naming the provider, the client, the group that may enroll and the signing key (docs/guides/org/sign-in.md). Org nodes only. Also `$NOOSPHERE_ENROLL`.
- `--hub`: Run as an org node: pass on what linked nodes send to the other linked nodes, so each person's node need only link here. Also `$NOOSPHERE_HUB`.
- `--hold-hours <HOLD_HOURS>`: How long to keep what this node passes on, in hours, so linked nodes that were away get it when they link again. Default `24`. Also `$NOOSPHERE_HOLD_HOURS`.
- `--caught-up-every <CAUGHT_UP_EVERY>`: How often, in seconds, to write a `caught-up` journal entry for a linked node while what it offers stays the same. A change is written at once. Default `60`. Also `$NOOSPHERE_CAUGHT_UP_EVERY`.
- `--log-max <LOG_MAX>`: The most entries to keep of what this node passes on, however recent. Kept on disk next to the node key. Default `100000`. Also `$NOOSPHERE_LOG_MAX`.
- `--journal <JOURNAL>`: Keep a journal of what happens around each message: who was checked and how they scored, what was passed on, fetched and collected. No message text goes in it. Kept next to the node key. One of `on`, `off`. Default `on`. Also `$NOOSPHERE_JOURNAL`.
- `--journal-days <JOURNAL_DAYS>`: How many days the journal keeps. Default `7`. Also `$NOOSPHERE_JOURNAL_DAYS`.
- `--report <REPORT>`: What this node tells an org node it is linked to, from its journal: `counts` (no message ids, no text), `conversations` (and a line per plan with its id and how it ended) or `off`. One of `off`, `counts`, `conversations`. Default `counts`. Also `$NOOSPHERE_REPORT`.
- `--report-every <REPORT_EVERY>`: Seconds between reports. Default `900`. Also `$NOOSPHERE_REPORT_EVERY`.
- `--remember-participants <REMEMBER_PARTICIPANTS>`: Remember who has joined, next to the node key, so after a restart they are on the mesh again without each running `noosphere join`. `noosphere leave` takes a project off. One of `on`, `off`. Default `on`. Also `$NOOSPHERE_REMEMBER_PARTICIPANTS`.

## `noosphere identity`

Prints this node's line for other nodes' trust lists, making its key pair if it has none yet.

```text
noosphere identity [OPTIONS]
```

- `--name <NAME>`: This node's name among linked nodes. Defaults to the host name. Also `$NOOSPHERE_NAME`.
- `--listen <LISTEN>`: Where to listen for links from other nodes, as host:port. Use an address only trusted machines reach, such as a Tailscale address. Also `$NOOSPHERE_LISTEN`.
- `--advertise <ADVERTISE>`: Where other nodes can reach the link listener, if not --listen. Shown in their logs and journals; they do not dial it. Also `$NOOSPHERE_ADVERTISE`.
- `--peer <PEERS>`: A node to link to, as host:port. Repeat for more. Links are encrypted and carry requests both ways, so a node that cannot be reached (no --listen) is still a full member through its --peer. Also `$NOOSPHERE_PEERS`.
- `--person <PERSON>`: The person this node belongs to. Its participants are known on other machines as person/node/participant. Defaults to $USER. Also `$NOOSPHERE_PERSON`.
- `--key-file <KEY_FILE>`: This node's key pair, made on first use. Defaults to ~/.config/noosphere/node-key. Also `$NOOSPHERE_KEY_FILE`.
- `--state-dir <STATE_DIR>`: Where the node keeps what it writes: the message store, journal, relay log, cursors, certificates, key changes, remembered participants, and on an org node the audit journal and SCIM state. Defaults to next to the key, so the key can be read-only (a Kubernetes Secret) and this a volume. Also `$NOOSPHERE_STATE_DIR`.
- `--trust <TRUST>`: The trusted nodes: one `<public key> <person> <node name>` per line, as `noosphere identity` prints them. Required with --listen or --peer. Defaults to ~/.config/noosphere/trusted-nodes. Also `$NOOSPHERE_TRUST`.
- `--reload-trust-every <RELOAD_TRUST_EVERY>`: How often to read the trust list again, in seconds, so adding, replacing or removing a node's line takes effect without a restart: links whose key is no longer listed close at once. 0 reads it only at start. Default `5`. Also `$NOOSPHERE_RELOAD_TRUST_EVERY`.
- `--take-key-changes <TAKE_KEY_CHANGES>`: Take another node's new key when it is signed by the key trusted for it now (`noosphere identity --rotate` on that node). Kept next to the trust list, in `<trust list>.changes`. Off, a new key must be put in the trust list by hand. One of `on`, `off`. Default `on`. Also `$NOOSPHERE_TAKE_KEY_CHANGES`.
- `--trust-source <TRUST_SOURCE>`: Where trust comes from. `file`: the trust list names every trusted key. `idp`: a node is trusted while it holds a certificate signed by the organisation's key (`--org-ca`), issued at sign-in (`noosphere enroll`) or by `noosphere cert issue`; a trust list, if present, still counts and comes first. One of `file`, `idp`. Default `file`. Also `$NOOSPHERE_TRUST_SOURCE`.
- `--org-ca <ORG_CA>`: The organisation's signing keys, one public key per line, for `--trust-source idp`. Defaults to ~/.config/noosphere/org-ca. Also `$NOOSPHERE_ORG_CA`.
- `--cert <CERT>`: This node's certificate, for `--trust-source idp`. Defaults to next to the key, as node-key.cert. Also `$NOOSPHERE_CERT`.
- `--revocations <REVOCATIONS>`: Revocations to take and pass on, as `noosphere cert revoke` writes them, read again at each trust reload. For the org node. Also `$NOOSPHERE_REVOCATIONS`.
- `--enroll <ENROLL>`: Enroll nodes whose person signs in with the organisation's identity provider: a JSON file naming the provider, the client, the group that may enroll and the signing key (docs/guides/org/sign-in.md). Org nodes only. Also `$NOOSPHERE_ENROLL`.
- `--hub`: Run as an org node: pass on what linked nodes send to the other linked nodes, so each person's node need only link here. Also `$NOOSPHERE_HUB`.
- `--hold-hours <HOLD_HOURS>`: How long to keep what this node passes on, in hours, so linked nodes that were away get it when they link again. Default `24`. Also `$NOOSPHERE_HOLD_HOURS`.
- `--caught-up-every <CAUGHT_UP_EVERY>`: How often, in seconds, to write a `caught-up` journal entry for a linked node while what it offers stays the same. A change is written at once. Default `60`. Also `$NOOSPHERE_CAUGHT_UP_EVERY`.
- `--log-max <LOG_MAX>`: The most entries to keep of what this node passes on, however recent. Kept on disk next to the node key. Default `100000`. Also `$NOOSPHERE_LOG_MAX`.
- `--rotate`: Replace this node's key pair with a new one, and sign a record with the old key saying so. Nodes that trust the old key take the new one when this node next links to them, or to an org node that took it. Restart the node afterwards.

## `noosphere enroll`

Gets this node a certificate from its org node, by its person signing in with the organisation's identity provider. Saved where --cert points; restart the node afterwards.

```text
noosphere enroll [OPTIONS]
```

- `--name <NAME>`: This node's name among linked nodes. Defaults to the host name. Also `$NOOSPHERE_NAME`.
- `--listen <LISTEN>`: Where to listen for links from other nodes, as host:port. Use an address only trusted machines reach, such as a Tailscale address. Also `$NOOSPHERE_LISTEN`.
- `--advertise <ADVERTISE>`: Where other nodes can reach the link listener, if not --listen. Shown in their logs and journals; they do not dial it. Also `$NOOSPHERE_ADVERTISE`.
- `--peer <PEERS>`: A node to link to, as host:port. Repeat for more. Links are encrypted and carry requests both ways, so a node that cannot be reached (no --listen) is still a full member through its --peer. Also `$NOOSPHERE_PEERS`.
- `--person <PERSON>`: The person this node belongs to. Its participants are known on other machines as person/node/participant. Defaults to $USER. Also `$NOOSPHERE_PERSON`.
- `--key-file <KEY_FILE>`: This node's key pair, made on first use. Defaults to ~/.config/noosphere/node-key. Also `$NOOSPHERE_KEY_FILE`.
- `--state-dir <STATE_DIR>`: Where the node keeps what it writes: the message store, journal, relay log, cursors, certificates, key changes, remembered participants, and on an org node the audit journal and SCIM state. Defaults to next to the key, so the key can be read-only (a Kubernetes Secret) and this a volume. Also `$NOOSPHERE_STATE_DIR`.
- `--trust <TRUST>`: The trusted nodes: one `<public key> <person> <node name>` per line, as `noosphere identity` prints them. Required with --listen or --peer. Defaults to ~/.config/noosphere/trusted-nodes. Also `$NOOSPHERE_TRUST`.
- `--reload-trust-every <RELOAD_TRUST_EVERY>`: How often to read the trust list again, in seconds, so adding, replacing or removing a node's line takes effect without a restart: links whose key is no longer listed close at once. 0 reads it only at start. Default `5`. Also `$NOOSPHERE_RELOAD_TRUST_EVERY`.
- `--take-key-changes <TAKE_KEY_CHANGES>`: Take another node's new key when it is signed by the key trusted for it now (`noosphere identity --rotate` on that node). Kept next to the trust list, in `<trust list>.changes`. Off, a new key must be put in the trust list by hand. One of `on`, `off`. Default `on`. Also `$NOOSPHERE_TAKE_KEY_CHANGES`.
- `--trust-source <TRUST_SOURCE>`: Where trust comes from. `file`: the trust list names every trusted key. `idp`: a node is trusted while it holds a certificate signed by the organisation's key (`--org-ca`), issued at sign-in (`noosphere enroll`) or by `noosphere cert issue`; a trust list, if present, still counts and comes first. One of `file`, `idp`. Default `file`. Also `$NOOSPHERE_TRUST_SOURCE`.
- `--org-ca <ORG_CA>`: The organisation's signing keys, one public key per line, for `--trust-source idp`. Defaults to ~/.config/noosphere/org-ca. Also `$NOOSPHERE_ORG_CA`.
- `--cert <CERT>`: This node's certificate, for `--trust-source idp`. Defaults to next to the key, as node-key.cert. Also `$NOOSPHERE_CERT`.
- `--revocations <REVOCATIONS>`: Revocations to take and pass on, as `noosphere cert revoke` writes them, read again at each trust reload. For the org node. Also `$NOOSPHERE_REVOCATIONS`.
- `--enroll <ENROLL>`: Enroll nodes whose person signs in with the organisation's identity provider: a JSON file naming the provider, the client, the group that may enroll and the signing key (docs/guides/org/sign-in.md). Org nodes only. Also `$NOOSPHERE_ENROLL`.
- `--hub`: Run as an org node: pass on what linked nodes send to the other linked nodes, so each person's node need only link here. Also `$NOOSPHERE_HUB`.
- `--hold-hours <HOLD_HOURS>`: How long to keep what this node passes on, in hours, so linked nodes that were away get it when they link again. Default `24`. Also `$NOOSPHERE_HOLD_HOURS`.
- `--caught-up-every <CAUGHT_UP_EVERY>`: How often, in seconds, to write a `caught-up` journal entry for a linked node while what it offers stays the same. A change is written at once. Default `60`. Also `$NOOSPHERE_CAUGHT_UP_EVERY`.
- `--log-max <LOG_MAX>`: The most entries to keep of what this node passes on, however recent. Kept on disk next to the node key. Default `100000`. Also `$NOOSPHERE_LOG_MAX`.
- `--org <ORG>`: The org node's link address, host:port.
- `--renew`: Renew this node's certificate now, the way it enrolled (refresh token, token file or workload token), without signing in. A running node does this by itself two thirds of the way through.
- `--token-file <TOKEN_FILE>`: Use this ID token instead of signing in: a file, or `-` for stdin.
- `--no-browser`: Print the sign-in link only; do not try to open a browser.
- `--workload <WORKLOAD>`: Enroll as a service node with the token of the platform this runs on, instead of a person signing in. `github-actions` asks the job's OIDC token service (the workflow needs `permissions: id-token: write`). On Kubernetes, use --token-file with a projected service account token. One of `github-actions`.
- `--audience <AUDIENCE>`: The audience to ask the platform's token for; the org node's service rule names the same. Default `noosphere`.

## `noosphere cert`

Node certificates: the organisation's word that a key is a node of one of its people or teams (`--trust-source idp`)

```text
noosphere cert [OPTIONS] <COMMAND>
```

## `noosphere cert init`

Makes the organisation's signing key, if it has none at --signing-key, and prints the line every node's `--org-ca` file needs.

```text
noosphere cert init [OPTIONS] --signing-key <SIGNING_KEY>
```

- `--signing-key <SIGNING_KEY>`: Required.

## `noosphere cert issue`

Signs a certificate for a node's key and prints it (JSON). Save it where the node's --cert points (by default next to its key, as node-key.cert)

```text
noosphere cert issue [OPTIONS] --node <NODE> --key <KEY> --subject <SUBJECT>
```

- `--signing-key <SIGNING_KEY>`: The signing key file (`noosphere cert init`)
- `--signer-command <SIGNER_COMMAND>`: A command that reads the bytes to sign on stdin and prints the Ed25519 signature, as a JSON array: `["aws","kms","sign",…]`.
- `--public-key <PUBLIC_KEY>`: The signer's public key, as in org-ca or PEM; a file or the key.
- `--node <NODE>`: The node's name. Required.
- `--key <KEY>`: The node's public key, as `noosphere identity` prints it first. Required.
- `--subject <SUBJECT>`: The person the node belongs to; with --service, the team that owns it. Required.
- `--service`: A service node (a CI runner, a cloud agent) that a team owns, rather than a person's.
- `--org`: An org node, which passes on what is addressed to others.
- `--group <GROUPS>`: A group the subject is in. Repeat for more.
- `--hours <HOURS>`: How long it is valid, in hours. Default 7 days for a person's node and 24 hours for a service node.

## `noosphere cert revoke`

Revokes certificates: every one issued until now for the person or team, node or key named (all that are given must match). Appends the signed revocation to --to; an org node run with `--revocations` on that file passes it on, and links on what it covers close everywhere. Enrolling again afterwards gets a new certificate.

```text
noosphere cert revoke [OPTIONS] --to <TO>
```

- `--signing-key <SIGNING_KEY>`: The signing key file (`noosphere cert init`)
- `--signer-command <SIGNER_COMMAND>`: A command that reads the bytes to sign on stdin and prints the Ed25519 signature, as a JSON array: `["aws","kms","sign",…]`.
- `--public-key <PUBLIC_KEY>`: The signer's public key, as in org-ca or PEM; a file or the key.
- `--subject <SUBJECT>`: A person (`ann`) or, for service nodes, `team:<team>`.
- `--node <NODE>`
- `--key <KEY>`: A node's public key, as for a stolen key.
- `--reason <REASON>`: Default ``.
- `--to <TO>`: The revocations file the org node reads. Required.

## `noosphere cert sign`

Signs stdin with the key file and prints the signature in base64: a signer command for another machine that holds the key, as `["ssh","admin-box","noosphere","cert","sign","--signing-key",…]`.

```text
noosphere cert sign [OPTIONS] --signing-key <SIGNING_KEY>
```

- `--signing-key <SIGNING_KEY>`: Required.

## `noosphere cert show`

Says what a certificate is for, until when, and whether the organisation keys in --org-ca signed it.

```text
noosphere cert show [OPTIONS] <FILE>
```

- `<FILE>`: Required.
- `--org-ca <ORG_CA>`

## `noosphere trust`

Trust lists. `check` reads one as a node would, so a list can be checked before it is deployed.

```text
noosphere trust [OPTIONS] <COMMAND>
```

## `noosphere trust check`

Reads a trust list as a node does, and exits non-zero if a node would refuse it: a line that is not `<public key> <person> <node name> [org]`, a name the rules refuse, or a node name listed twice. Node names must be unique across the whole list, even for different people. A running node keeps its old list while the file is refused.

```text
noosphere trust check [OPTIONS] [FILE]
```

- `<FILE>`: The list. Defaults to ~/.config/noosphere/trusted-nodes.

## `noosphere card`

Checks an A2A Agent Card: whether it is signed, by which node, and whether that node is in the trust list. Takes the card's URL, a site (its /.well-known/agent-card.json is read), or a file.

```text
noosphere card [OPTIONS] <SOURCE>
```

- `<SOURCE>`: Required.
- `--trust <TRUST>`: The trusted nodes. Defaults to ~/.config/noosphere/trusted-nodes.

## `noosphere ping`

Checks the node is running.

```text
noosphere ping [OPTIONS]
```

## `noosphere upgrade`

Installs the latest release (or --version) over this program, after checking it as install.sh does, then restarts the running node on it and names other Noosphere processes still on the old one.

```text
noosphere upgrade [OPTIONS]
```

- `--version <VERSION>`: The release to install, such as 0.3.0. Defaults to the latest.
- `--attestation <ATTESTATION>`: Check the build's provenance with `gh attestation verify`: `auto` when gh is signed in, `require`, or `skip`. The checksum is always checked. One of `auto`, `require`, `skip`. Default `auto`.
- `--restart <RESTART>`: After installing, restart the node on this socket (`node`), or leave running processes alone (`none`) One of `node`, `none`. Default `node`.
- `--bin-dir <BIN_DIR>`: Where to put the binaries. Defaults to the folder this program is in.
- `--share-dir <SHARE_DIR>`: Where to put the setup scripts. Defaults to $XDG_DATA_HOME/noosphere (~/.local/share/noosphere)
- `--from <FROM>`: The releases page to download from: https, or http only on this machine (localhost) Default `https://github.com/sashman/noosphere/releases`.
- `--check`: Only say which release is installed, which is the latest, and which the node runs.
- `--in-container`: Upgrade even inside a container (Kubernetes, Docker, Podman), where the files are replaced when the container next starts from its image: there, change the image's tag instead.

## `noosphere leave`

Takes this project's participant off the mesh until it joins again (any hook, tool or command in the project joins it). The node also forgets it, so a restart does not bring it back.

```text
noosphere leave [OPTIONS]
```

## `noosphere participants`

Lists participants on the mesh.

```text
noosphere participants [OPTIONS]
```

- `--json`

## `noosphere trace`

Shows what happened to one conversation, as this node's journal recorded it: who was checked and how they scored, where it was passed on, who fetched the plan, who collected it and who answered. Takes the id of any message in the conversation.

```text
noosphere trace [OPTIONS] <ID>
```

- `<ID>`: Required.
- `--json`

## `noosphere console`

Serves the console: a page on this machine showing what the node recorded, live. Read-only. Prints the page's address, with a token that changes each run; requests without it are refused.

```text
noosphere console [OPTIONS]
```

- `--port <PORT>`: Port to listen on, on 127.0.0.1. 0 picks a free one. Not with --sign-in, whose settings file says where to listen. Default `0`.
- `--open`: Open the page in the browser. Not with --sign-in.
- `--sign-in <FILE>`: On an org node: serve the console to the people the organisation's sign-in admits, per this settings file (docs/guides/org/console.md), instead of on this machine with a token.

## `noosphere messages`

Lists recent messages, newest first.

```text
noosphere messages [OPTIONS]
```

- `--category <CATEGORY>`
- `--limit <LIMIT>`: Default `20`.
- `--json`

## `noosphere join`

Joins the mesh as this project's participant and shows the settings in force, with the layer each came from.

```text
noosphere join [OPTIONS]
```

## `noosphere intent`

Publishes an intent as this project's participant.

```text
noosphere intent [OPTIONS] <SUMMARY>
```

- `<SUMMARY>`: Required.
- `--path <PATHS>`
- `--plan-file <PLAN_FILE>`: File holding the plan text.
- `--topic <TOPICS>`: A term naming what the plan builds, calls or changes; repeat for more. Made from the plan when none are given.

## `noosphere inbox`

Collects messages held for this project's participant.

```text
noosphere inbox [OPTIONS]
```

- `--wait <WAIT>`: Seconds to wait for something to arrive. Default `0`.
- `--reply-to <REPLY_TO>`: Only replies to this message.
- `--json`

## `noosphere purpose`

Shows this project's purpose and where it comes from. With `purpose-from: agent`, `--refresh` works it out again now with a headless run (the ambassador's engine, reading what the read rules show), keeps it, and joins with it; the ambassador does this by itself as the project changes.

```text
noosphere purpose [OPTIONS]
```

- `--refresh`: Work it out again now, even if it is fresh.

## `noosphere ambassador`

Answers the mesh for this project in the background: judges each intent and ask with a headless Claude Code run, replies, and leaves notes for the human's session. Runs until stopped.

```text
noosphere ambassador [OPTIONS]
```

## `noosphere rig`

Speaks for an OpenRig rig: raises new work and mesh messages with the rig's ambassador seat as work items, and holds new work while the seat asks the mesh. Needs an "openrig" section in .noosphere.json. Runs until stopped.

```text
noosphere rig [OPTIONS]
```

## `noosphere beads`

Speaks for a project whose work is kept in Beads: polls `bd` for new issues, raises each new piece of work with the ambassador as an issue assigned to it, and holds the work on it. Needs a "beads" section in .noosphere.json. Runs until stopped.

```text
noosphere beads [OPTIONS]
```

## `noosphere github`

Speaks for repositories as a GitHub App: receives its webhooks, tells the mesh when an agent is given an issue or opens a pull request, and posts what comes back on the issue. Holds only if asked, with a check run. Needs a "github" section in .noosphere.json and the webhook secret in $NOOSPHERE_GITHUB_WEBHOOK_SECRET. Runs until stopped.

```text
noosphere github [OPTIONS]
```

## `noosphere linear`

Speaks for a Linear workspace as an agent: receives its webhooks, tells the mesh when an issue is delegated to an agent, and posts what comes back on the issue or in Noosphere's own agent session. Holds only if asked, by moving the issue to a state. Needs a "linear" section in .noosphere.json, the token in $NOOSPHERE_LINEAR_TOKEN and the webhook secret in $NOOSPHERE_LINEAR_WEBHOOK_SECRET. Runs until stopped.

```text
noosphere linear [OPTIONS]
```

## `noosphere devin`

Speaks for an organization's Devin sessions: polls Devin's API, tells the mesh about each new session, and sends what comes back into the session as a message while it is working. Never holds. Needs a "devin" section in .noosphere.json, a service user's key in $NOOSPHERE_DEVIN_TOKEN and the organization in devin.org or $NOOSPHERE_DEVIN_ORG. Runs until stopped.

```text
noosphere devin [OPTIONS]
```

## `noosphere observe`

Receives this factory's telemetry (OpenTelemetry over OTLP/HTTP as JSON, and CloudEvents) and tells the node every few minutes which repository and folders the factory was seen working in, so other factories' intents that touch them reach it. Settings in an "observe" section of .noosphere.json. Runs until stopped.

```text
noosphere observe [OPTIONS]
```

## `noosphere gate`

Answers a framework's check before a tool call: reads one JSON request on stdin (`{"tool", "args"}`, or `{"op": "answer", "findings", "approved"}`) and prints the answer. What the shims in integrations/ call. See docs/guides/connect/gate.md.

```text
noosphere gate [OPTIONS]
```

## `noosphere hook`

Runs as a Claude Code or Codex hook. Reads the hook input on stdin.

```text
noosphere hook [OPTIONS] <EVENT>
```

- `<EVENT>`: Required. One of `session-start`, `user-prompt-submit`, `stop`, `pre-plan`, `task-created`, `watch`, `guard`, `session-end`, `codex-watch`.
- `--agent <AGENT>`: The coding agent running the hook. One of `claude`, `codex`, `opencode`. Default `claude`.
<!-- end generated: noosphere -->

<!-- generated: noosphere-mcp --help; do not edit by hand -->

## `noosphere-mcp`

```text
noosphere-mcp [OPTIONS]
```

- `--project <PROJECT>`: Folder to look for .noosphere.json in (and above). Defaults to $CLAUDE_PROJECT_DIR, then the current folder.
- `--listen <LISTEN>`: Serve Streamable HTTP on this address (path /mcp) instead of stdio. Every client that connects speaks as this project's participant.
- `--token-file <TOKEN_FILE>`: File holding the bearer token clients must send. Required unless `--listen` is a loopback address.
- `--allow-host <ALLOW_HOST>`: Host name clients use to reach a non-loopback `--listen`, checked against the Host header. Repeat for several.
- `--read-only <ROOT>`: Serve only read-only file tools for this folder, answering from what its rules show: the file tools of a run Noosphere starts to read a project. Not a mesh server.
- `--read-ignore <READ_IGNORE>`: With --read-only: a path to hide, in .gitignore syntax, besides the built-in list and the project's .noosphereignore. Repeat for several.
- `--no-read-gitignore`: With --read-only: show what git ignores too.
- `--hidden-log <HIDDEN_LOG>`: With --read-only: append each ask for a hidden path to this file.
<!-- end generated: noosphere-mcp -->

`noosphere-mcp` is the MCP server a session or a whole factory uses. See
[MCP server](../guides/connect/mcp.md) and [MCP tools](mcp-tools.md).
