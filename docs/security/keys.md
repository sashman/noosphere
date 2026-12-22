# Keys and key custody

This page lists every key, token and secret Noosphere makes or reads: where
it lives, how it is protected on disk, what someone holding it could do,
and how to replace or revoke it. The previous pages explained what each is
for: node keys in [Between machines](network.md), certificates and sign-in
in [Identity and access](identity.md), local tokens in
[Local surfaces](local.md).

Paths below use the defaults: the node key at
`~/.config/noosphere/node-key` (`--key-file`), with the node's other files
next to it under the same name. Every file is in
[Files a node writes](../reference/files.md).

## The table

| Secret | Where it lives | On disk | Holding it allows | Replace or revoke |
|---|---|---|---|---|
| Node key | `~/.config/noosphere/node-key` | `0600`, made once, never overwritten | Being that node: linking as it, and signing messages as its person's participants. Under sign-in, renewing its certificate needs the refresh token as well. | Planned: `noosphere identity --rotate` ([Replace a key](../guides/nodes/keys.md)). Stolen: take it off every trust list, or `noosphere cert revoke --key <key>`. |
| Organisation signing key | the file given to `noosphere cert init --signing-key`, or a KMS or hardware key behind `signer` | `0600` when made by `cert init` | Certifying any key as any person's, team's or org node, and signing revocations. | Make a new key, add its public line to every node's `org-ca`, re-enroll every node, then take the old line out. Better: never keep it in a file on the org node. |
| Refresh token | `node-key.refresh-token` | `0600` when created | Getting new ID tokens from the provider as the person, until the provider ends the session; with them, enrolling a node in the person's name. | End the person's sessions at the provider, then `noosphere cert revoke --subject <person>`. |
| MCP HTTP bearer token | the file given to `noosphere-mcp --token-file` | as you write it; at least 16 characters | Speaking as the project's participant on `/mcp`, `/gate` and `/a2a`. Sends over `/mcp` still need a person's approval; over `/a2a` the caller approves its own. | Write a new token to the file, restart `noosphere-mcp`, and give clients the new one. |
| SCIM bearer token | `token-file` in the enrollment settings | as you write it; at least 32 characters | Pushing user and group changes, so revoking anyone; reading the users and groups the org node keeps. It cannot enroll or trust anyone. | Write a new token, restart the org node, and update the provider. |
| Console client secret | `client-secret-file` in the console's sign-in settings, or `$NOOSPHERE_CONSOLE_CLIENT_SECRET` | as you write it | Acting as the console's OIDC client at the provider. It does not admit anyone to the console: `allow` and the ID token do. | Rotate it at the provider, update the file, restart the console. |
| Enrollment client secret | `$NOOSPHERE_OIDC_CLIENT_SECRET`, only for a provider that wants one even for the device flow | environment only, never the settings file | Acting as Noosphere's enrollment client at the provider. It does not enroll anyone: a person still signs in, and the org node still checks the ID token and group. | Rotate it at the provider and in the environment of each node that enrolls or renews. |
| GitHub and Linear webhook secrets | `$NOOSPHERE_GITHUB_WEBHOOK_SECRET`, `$NOOSPHERE_LINEAR_WEBHOOK_SECRET` | environment only | Forging webhook deliveries, so the adapter publishes made-up work as that factory. | Rotate at GitHub or Linear and in the environment, restart the adapter. |
| GitHub, Linear and Devin API tokens | `$NOOSPHERE_GITHUB_TOKEN`, `$NOOSPHERE_LINEAR_TOKEN`, `$NOOSPHERE_DEVIN_TOKEN` | environment only | Whatever that service grants the token; nothing on the mesh beyond what the adapter does. | Rotate at the service. |
| GitHub App private key | the PEM file named by `github.private-key` in `.noosphere.json` | as you write it | Acting as the GitHub App wherever it is installed. | Make a new key in the App's settings, replace the file, delete the old key, restart the adapter. |
| `noosphere observe` bearer token | `$NOOSPHERE_OBSERVE_TOKEN` | environment only | Sending telemetry to `noosphere observe`, so feeding the relevance check made-up activity. Required when it listens off loopback; on loopback, requests a web page could send are refused instead. | Set a new value in the environment of `noosphere observe` and of each sender, restart it. |
| Local console token | in the address `noosphere console` prints | memory only; new each run | Reading this node's console while it runs. | Stop the console. |

`noosphere github` reads the GitHub token and webhook secret,
`noosphere linear` the Linear ones and `noosphere devin` the Devin token.
Each adapter's section in `.noosphere.json` can name another variable to
read instead (`token-env`, `secret-env`); see
[Configuration](../reference/config.md#noospherejson).

What is not a secret: a node's certificate (`node-key.cert`), `org-ca`, the
trust list and its `.changes` file, `node-key.key-changes.jsonl`, and
revocations. Each is signed or public, and useless without the matching
private key. Edits to the trust list still decide who is trusted, so keep
it writable only by you.

## Keeping the organisation's signing key safe

It is the one key that can make any node trusted. Instead of a file on the
org node, give the enrollment settings a `signer`: a command that reads the
bytes to sign on stdin and prints the signature. That can be a KMS's own
command-line tool, a hardware key's, or `ssh` to an admin's machine running
`noosphere cert sign`. The org node checks every signature against the
configured public key before using it, and each signature is then logged
by the KMS. See [Keep the signing key off the org node](../guides/org/signer.md).

## Workload tokens

A service node enrolls with its platform's own short-lived token (a GitHub
Actions OIDC token, a projected Kubernetes service-account token). Noosphere
does not keep one: `node-key.enroll.json` records only how to get a fresh
one (`--workload github-actions`) or which token file to read again. The
certificate it gets lasts 24 hours by default.

## A key per node, not per person

Each node has its own key. A person with a laptop and a desktop has two,
and losing one laptop means replacing or revoking one key, not the
person's access everywhere. Under sign-in, revoke just that node with
`noosphere cert revoke --node laptop`.

Next: [Threat model](threat-model.md).
