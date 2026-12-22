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
- A certificate expires (7 days by default). When it does, that node's links
  close everywhere within seconds, and it must enroll again.

Service nodes, such as a CI runner or a cloud agent, enroll with their
platform's own token instead of a person's sign-in. A team owns each one.

Noosphere keeps no accounts. The provider says who someone is, and the
certificate ties that person to a key.

Not built yet: renewing without signing in again, revoking before expiry,
keeping the signing key in a KMS or hardware key, and sign-in for the console.
See TODO.md.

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

The certificate is saved next to the node key. With `--trust-source idp` the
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
- A node whose certificate expired is refused with "untrusted key" until it
  enrolls again.
