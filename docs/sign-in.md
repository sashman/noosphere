# Sign-in: nodes trusted through your identity provider

By default, every node lists every trusted node's key in a trust list
([Linking nodes](nodes.md)). In an organisation with an identity provider
(Okta, Entra ID, Google, Keycloak, Dex or any OIDC provider), nodes can instead
be trusted because of who signed in:

- The organisation has one **signing key**. Every node is given its public
  half once, in its `org-ca` file.
- A person runs `noosphere enroll` and signs in with the provider. If they are
  in the right group, the org node signs a **certificate** for their node's key:
  "node `laptop` is Ann's, until next week".
- Nodes run with `--trust-source idp`. They trust any node holding a valid
  certificate and pass certificates on to each other, so nobody edits a list.
- A running node renews its certificate (7 days by default) two thirds of the
  way through its life. If it cannot renew, the certificate expires: that
  node's links close everywhere within seconds, and it must enroll again.
- When someone leaves, the provider tells the org node over SCIM, or an admin
  runs `noosphere cert revoke`. Their nodes are cut off everywhere in seconds.

Service nodes, such as a CI runner or a cloud agent, enroll with their
platform's own token instead of a person's sign-in. A team owns each one.

Noosphere keeps no accounts. The provider says who someone is, and the
certificate ties that person to a key.

The org node keeps an audit journal of enrollments, renewals and revocations,
and its console can be opened by the people your sign-in admits. For a whole
rollout, see [Noosphere in an organisation](enterprise.md).

Not built yet: polling a provider that cannot push SCIM, and roles from
groups. See TODO.md.

## 1. Make the organisation's signing key

Do this on an admin's machine, not on the org node if you can avoid it:

```sh
noosphere cert init --signing-key ~/noosphere-admin/signing-key
# prints: <public key> organisation
```

Put the printed line in `~/.config/noosphere/org-ca` on every node. Anyone who
holds the signing key can make any node trusted, so keep it readable only by
the people who issue certificates.

Until enrollment runs (step 3), an admin can issue a certificate by hand:

```sh
noosphere identity --name laptop          # on the node: prints its key first
noosphere cert issue --signing-key ~/noosphere-admin/signing-key \
  --node laptop --key <its key> --subject ann > node-key.cert
noosphere cert show node-key.cert         # who it is for, until when, and whether org-ca trusts it
```

Copy `node-key.cert` next to the node's key (`~/.config/noosphere/node-key.cert`).
The org node's certificate needs `--org` and is always issued this way.

## 2. Register Noosphere with the provider

Create an OAuth client for Noosphere with the **device authorization grant**
turned on. That is the sign-in where a link and a code are shown, and it works
over SSH. Note its client id, and make sure ID tokens carry:

- the person's groups, in a `groups` claim (`groups-claim` picks another);
- a name, as `preferred_username` or `email` (`name-claims` picks others).

Add the people who may enroll to a group, `noosphere-members` by default.

Provider notes:

- **Dex** puts groups in ID tokens only for the `groups` scope: set
  `"scopes": ["openid", "profile", "email", "offline_access", "groups"]` in the
  enrollment settings. Its device-flow client must list the device callback as
  a redirect URI: `/device/callback` up to 2.45, and the issuer's path plus
  `/device/callback` (such as `/dex/device/callback`) from 2.46. Dex 2.46.1
  hangs on refresh tokens, so renewal fails with it; 2.45.1 works.
- **Okta** also needs the `groups` scope, with a groups claim on the
  authorization server.
- **Entra ID** sends group ids, not names, unless the app is set to emit names
  (cloud-only groups) or app roles are used: set `groups-claim` to `roles` and
  `required-group` to the role's value.

## 3. Run the org node with enrollment

Write the enrollment settings, for example `/etc/noosphere/enroll.json`:

```json
{
  "issuer": "https://login.example.com/realms/acme",
  "client-id": "noosphere",
  "required-group": "noosphere-members",
  "person-hours": 168,
  "signing-key": "signing-key"
}
```

`signing-key` is read relative to this file. Set `"required-group": null` to let
anyone the provider signs in enroll. The `scopes` default to `openid profile
email offline_access`.

```sh
noosphere node --name org --hub --listen 0.0.0.0:7717 \
  --trust-source idp --enroll /etc/noosphere/enroll.json
```

The org node checks each ID token against the provider's published keys:
issuer, audience (the client id), expiry, signature and group. It then signs a
certificate, trusts the new node at once and passes the certificate on to the
other nodes. A node name belongs to one person or team at a time.

## 4. Enroll each node

On each person's machine, with `org-ca` in place:

```sh
noosphere enroll --org org.example.com:7717
# Sign in at https://login.example.com/device
# and enter the code ABCD-EFGH if asked. Waiting…
noosphere node --peer org.example.com:7717 --trust-source idp
```

Before sending anything, `enroll` checks that the org node holds a certificate
from the organisation's key, marked `org`, for the key the connection is
encrypted to. So a sign-in token never goes to an impostor. The token travels
over that encrypted connection, which is also encrypted to this node's key, so
it can only enroll the key that sent it.

The certificate is saved next to the node key, with how the node enrolled
(`node-key.enroll.json`) and the provider's refresh token
(`node-key.refresh-token`, readable only by its owner). With `--trust-source idp` the
node names its participants after the certificate (`ann.lee/laptop/alice`),
whatever `--person` says. A provider that wants a client secret even for the
device flow gets it from `$NOOSPHERE_OIDC_CLIENT_SECRET`.

## Service nodes

A service node has no person to sign in. Its platform's workload token
enrolls it under a rule in the org node's settings:

```json
{
  "issuer": "https://login.example.com/realms/acme",
  "client-id": "noosphere",
  "signing-key": "signing-key",
  "services": [
    {
      "issuer": "https://token.actions.githubusercontent.com",
      "audience": "noosphere",
      "claims": { "repository": "acme/payments", "ref": "refs/heads/main" },
      "team": "payments",
      "node-prefix": "ci-",
      "hours": 24
    }
  ]
}
```

- **`claims`** must all match. A value ending in `*` matches by prefix
  (`refs/heads/*`). A name starting with `/` is a JSON pointer
  (`/kubernetes.io/namespace`). A rule must name at least one claim, or it would
  take any token from that issuer.
- **`team`** owns the node. Its participants read as `team:payments/ci-runner/…`,
  so they can never pass for a person.
- **`node-prefix`** keeps a service from taking a person's node name.

In a GitHub Actions job (`permissions: id-token: write`):

```sh
noosphere enroll --org org.example.com:7717 --workload github-actions --name ci-payments
```

On Kubernetes, project a service account token with audience `noosphere` and
pass it with `--token-file`. If the cluster's discovery document cannot be read
anonymously, give the rule a `jwks-uri`.

## Renewal

A running node with `--trust-source idp` renews its certificate two thirds of
the way through its life, the way it enrolled:

- a person's node uses its refresh token, so nobody signs in again;
- a node enrolled with `--token-file` reads the file again (a projected
  Kubernetes token is kept fresh by the cluster);
- a GitHub Actions node asks the job for a new token.

The new certificate replaces the old one on every node before the old one
runs out, and links stay up. `noosphere enroll --renew` does the same at once. If renewing fails (the refresh token was revoked,
or the person left), the node logs why and tries again. When the certificate
runs out, the node is refused until someone runs `noosphere enroll` again.

## When someone leaves

A certificate stops counting before it expires once the organisation revokes
it. A revocation names a person or team (`ann`, `team:payments`), a node, or a
key, and covers every certificate issued for it until then. It is signed with
the organisation's key, and every node takes it and closes the links it covers
within seconds. Enrolling again later gets a new certificate, which is not
covered.

**From the provider, over SCIM.** Okta, Entra ID and others push users and
groups to apps over SCIM 2.0. Add an endpoint to the enrollment settings:

```json
"scim": { "listen": "127.0.0.1:7718", "token-file": "scim-token" }
```

Put it behind your TLS proxy (the provider needs HTTPS) at
`https://noosphere.example.com/scim/v2`. Give the provider the token from
`scim-token` (at least 32 characters). The org node then revokes:

- every node of a person deactivated or deleted at the provider;
- every node of a person removed from `required-group`;
- every service node of a team whose group is emptied or deleted.

It keeps only what it needs to notice those changes, in `scim-state.json`:
each user's id, name and whether they are active, and each group's members.
Names are matched as enrollment names them: `ann@acme.example` is `ann`.

**By hand, for a stolen key or a provider without SCIM.**

```sh
noosphere cert revoke --signing-key ~/noosphere-admin/signing-key \
  --subject ann --reason "left" --to /etc/noosphere/revocations.jsonl
# or --node laptop, or --key <stolen key>
```

Run the org node with `--revocations /etc/noosphere/revocations.jsonl`. It
reads the file again at each trust reload and passes new revocations on.

## Keeping the signing key off the org node

Anyone holding the signing key can make any node trusted, so keep it in a KMS
or on a hardware key where you can. In the enrollment settings, put `signer`
in place of `signing-key`: a command that reads the bytes to sign on stdin and
prints an Ed25519 signature (raw, or in base64), and the key's public half
(as in `org-ca`, or PEM, or a file holding either):

```json
"signer": {
  "command": ["aws", "kms", "sign", "--key-id", "alias/noosphere",
              "--message", "fileb:///dev/stdin", "--message-type", "RAW",
              "--signing-algorithm", "ED25519_SHA_512",
              "--output", "text", "--query", "Signature"],
  "public-key": "signer.pem"
}
```

Any tool that signs with Ed25519 fits, such as `gcloud kms asymmetric-sign`,
`pkcs11-tool` for a hardware key, or `ssh admin-box noosphere cert sign
--signing-key …` for a key kept on one admin's machine. The org node checks
each signature against the public key before using it, so a tool signing with
the wrong key is caught at once. `noosphere cert issue` and `revoke` take the
same choice: `--signer-command '["…"]' --public-key …`.

## The audit journal

The org node appends one JSON line to `audit.jsonl`, next to the enrollment
settings, for each:

- enrollment (`"kind": "enroll"`, `"state": "enrolled"`, `"renewed"` (the
  same key enrolling again, by renewal or a new sign-in) or `"refused"` with
  the reason), with the node, person or team, groups and expiry;
- revocation it takes (`"kind": "revoke"`), with what it covers, the reason
  and where it came from (`file`, `scim`, or the node that passed it on);
- sign-in to the org console, refusal, page opened and sign-out
  (`"kind": "console"`), with who.

```json
{"at_ms":1797927644117,"by":"org","kind":"enroll","node":"laptop","person":"ann","state":"enrolled","until":1798532444, ...}
```

It is never pruned or rewritten. Ship it to your log store or SIEM with the
agent you already run (Vector, Fluent Bit, the OpenTelemetry Collector's
`filelog` receiver). Set `"audit"` in the enrollment settings to another file,
or to `off`.

## The org console

`noosphere console` serves on 127.0.0.1 only, behind a token in its address.
On an org node, it can instead be opened from other machines, by the people
your identity provider signs in. It shows what crossed the org node (plans'
summaries, repos and paths, the kinds of findings, counts from people's
nodes), never message text, and stays read-only. A person's own console can't
be opened this way.

Write the console's sign-in settings, for example
`/etc/noosphere/console.json`, and pick one way to sign people in.

**The console signs people in itself.** Register a web client at the provider
with the redirect URI `https://noosphere.example.com/callback`:

```json
{
  "listen": "127.0.0.1:7720",
  "public-url": "https://noosphere.example.com",
  "oidc": {
    "issuer": "https://login.example.com/realms/acme",
    "client-id": "noosphere-console",
    "client-secret-file": "console-secret"
  },
  "allow": { "groups": ["platform"], "domains": [], "emails": [] }
}
```

It uses the authorization code flow with PKCE and checks the ID token's
signature, issuer, audience, expiry and nonce. A sign-in lasts 8 hours
(`session-hours`), in memory: restarting the console signs everyone out.
`/sign-out` ends it early. Leave out `client-secret-file` for a public client,
or set `$NOOSPHERE_CONSOLE_CLIENT_SECRET`.

**A sign-in proxy signs people in.** If the organisation already puts internal
tools behind a proxy, let it do the sign-in. The console checks the signed
token the proxy attaches to every request, against the proxy's published keys.
An identity header on its own (an email in a header) is never trusted.

```json
{
  "listen": "127.0.0.1:7720",
  "public-url": "https://noosphere.example.com",
  "proxy": {
    "header": "Cf-Access-Jwt-Assertion",
    "issuer": "https://acme.cloudflareaccess.com",
    "audience": "<the application's AUD tag>",
    "jwks-uri": "https://acme.cloudflareaccess.com/cdn-cgi/access/certs"
  },
  "allow": { "domains": ["acme.example"] }
}
```

| Proxy | `header` | `issuer` | `jwks-uri` |
|---|---|---|---|
| Cloudflare Access | `Cf-Access-Jwt-Assertion` | `https://<team>.cloudflareaccess.com` | `https://<team>.cloudflareaccess.com/cdn-cgi/access/certs` |
| Google IAP | `X-Goog-Iap-Jwt-Assertion` | `https://cloud.google.com/iap` | `https://www.gstatic.com/iap/verify/public_key-jwk` |
| Pomerium | `X-Pomerium-Jwt-Assertion` | your Pomerium address | `<address>/.well-known/pomerium/jwks.json` |
| oauth2-proxy (`--pass-authorization-header`) | `Authorization` | your provider's issuer | from the provider's discovery |

AWS's load balancer signs its header in a form of its own, and Tailscale Serve
sends unsigned headers, so neither works yet.

**Who may look.** `allow` admits anyone matching one entry: an email, an email
domain (only an email the provider has verified counts) or a group. With
nothing in it, nobody gets in.

Then, on the org node's machine:

```sh
noosphere console --sign-in /etc/noosphere/console.json
```

Put your TLS proxy in front of `listen`. The console answers only requests
whose `Host` is the public address's, and refuses requests from other sites'
pages. Its audit entries go to `audit.jsonl` next to this file by default
(`"audit"`), which is the org node's own when both settings files sit in the
same folder.

## Mixing in a trust list

With `--trust-source idp`, a trust list at `--trust` still counts and comes
first. Use it for nodes outside the organisation's sign-in, such as a partner's
org node. Key changes (`identity --rotate`) apply only to nodes in that list; a
node with a certificate gets a new key by enrolling again.

## Check

- `noosphere cert show ~/.config/noosphere/node-key.cert` says the certificate
  is valid and signed by a key in `org-ca`.
- The org node logs `enrolled` with the person, and every node logs
  `took a node certificate` for each new node.
- A node whose certificate expired or was revoked is refused with "untrusted
  key" until it enrolls again; every node logs `took a revocation`.
- After two thirds of a certificate's life, the node logs `certificate
  renewed`, and the org node's `audit.jsonl` has a `renewed` entry.
- With `--sign-in`, opening the public address sends you to the provider, and
  someone `allow` doesn't name is refused. Each attempt is in `audit.jsonl`.
