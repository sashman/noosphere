# Sign-in and enrollment

By default, every node lists every trusted node's key in a trust list
([Run nodes](../nodes/linking.md)). In an organisation with an identity provider
(Okta, Entra ID, Google, Keycloak, Dex or any OIDC provider), nodes can instead
be trusted because of who signed in:

- The organisation has one **signing key**. Every node is given its public
  half once, in its `org-ca` file.
- A person runs `noosphere enroll` and signs in with the provider. If they are
  in the right group, the org node signs a **certificate** for their node's key:
  "node `laptop` is alice's, until next week".
- Nodes run with `--trust-source idp`. They trust any node holding a valid
  certificate and pass certificates on to each other, so nobody edits a list.
- A running node renews its certificate (7 days by default) two thirds of the
  way through its life. If it cannot renew, the certificate expires: that
  node's links close everywhere within seconds, and it must enroll again.
- When someone leaves, the provider tells the org node over SCIM, or an admin
  runs `noosphere cert revoke`. Their nodes are cut off everywhere in seconds.

Service nodes, such as a CI runner or a cloud agent, enroll with their
platform's own token instead of a person's sign-in. A team owns each one:
see [Service nodes](service-nodes.md).

Noosphere keeps no accounts. The provider says who someone is, and the
certificate ties that person to a key.

The org node keeps an [audit journal](../watch/audit.md) of enrollments,
renewals and revocations, and [its console](console.md) can be opened by the
people your sign-in admits. For a whole rollout, see
[Run it for an organisation](rollout.md). This page sets up the org node for
sign-in and enrolls people; a person joining follows
[Join your organisation's org node](../../start/join-org.md).

<strong class="st">Not built.</strong> Polling a provider that cannot push
SCIM, and roles from groups. See [Not built yet and open questions](../../project/roadmap.md).

## 1. Make the organisation's signing key

Do this on an admin's machine, not on the org node if you can avoid it:

```sh
noosphere cert init --signing-key ~/noosphere-admin/signing-key
# prints: <public key> organisation
```

Put the printed line in `~/.config/noosphere/org-ca` on every node (or give
`--org-ca <file>`). Anyone who holds the signing key can make any node
trusted, so keep it readable only by the people who issue certificates, or
keep it in a KMS or on a hardware key instead: see
[Keep the signing key off the org node](signer.md).

Until enrollment runs (step 3), an admin can issue a certificate by hand:

```sh
noosphere identity --name laptop          # on the node: prints its key first
noosphere cert issue --signing-key ~/noosphere-admin/signing-key \
  --node laptop --key <its key> --subject alice > node-key.cert
noosphere cert show node-key.cert         # who it is for, until when, and whether org-ca trusts it
```

Copy `node-key.cert` next to the node's key (`~/.config/noosphere/node-key.cert`).
`cert issue` also takes `--group` (repeat for more), `--hours` (7 days for a
person's node by default) and `--service` for a node a team owns.

The org node's certificate needs `--org` and is always issued this way. With
the org node's key in `~/.config/noosphere/org/node-key`:

```sh
noosphere identity --hub --name org --person platform \
  --key-file ~/.config/noosphere/org/node-key     # prints its key first
noosphere cert issue --signing-key ~/noosphere-admin/signing-key \
  --node org --key <its key> --subject platform --org \
  > ~/.config/noosphere/org/node-key.cert
```

Without it, people's `noosphere enroll` refuses to send a sign-in to the org
node, since it cannot be told from an impostor.

## 2. Register Noosphere with the provider

Create an OAuth client for Noosphere with the **device authorization grant**
turned on. That is the sign-in where a link and a code are shown, and it works
over SSH. Note its client id, and make sure ID tokens carry:

- the person's groups, in a `groups` claim (`groups-claim` picks another);
- a name, as `preferred_username` or `email` (`name-claims` picks others).

Add the people who may enroll to a group, `noosphere-members` by default.
What each provider needs is in [Identity providers](../../reference/providers.md).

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
email offline_access`. Other keys: `groups-claim` (default `groups`),
`name-claims` (default `preferred_username`, then `email`; an email gives
its part before the `@`), `jwks-uri` if the provider's discovery document
does not name its keys, `services` ([Service nodes](service-nodes.md)),
`scim` ([Revoke access](revoke.md)), `signer` ([Keep the signing key off the
org node](signer.md)) and `audit` ([Read the audit journal](../watch/audit.md)).

```sh
noosphere node --hub --name org --person platform \
  --key-file ~/.config/noosphere/org/node-key --listen 100.64.0.1:7477 \
  --trust-source idp --enroll /etc/noosphere/enroll.json
```

The org node checks each ID token against the provider's published keys:
issuer, audience (the client id), expiry, signature and group. It then signs a
certificate, trusts the new node at once and passes the certificate on to the
other nodes. A node name belongs to one person or team at a time.

## 4. Enroll each node

On each person's machine, with `org-ca` in place:

```sh
noosphere enroll --org org.example.com:7477
# Sign in at https://login.example.com/device
# and enter the code ABCD-EFGH if asked. Waiting…
noosphere node --peer org.example.com:7477 --trust-source idp
```

Before sending anything, `enroll` checks that the org node holds a certificate
from the organisation's key, marked `org`, for the key the connection is
encrypted to. So a sign-in token never goes to an impostor. The token travels
over that encrypted connection, which is also encrypted to this node's key, so
it can only enroll the key that sent it.

The certificate is saved next to the node key, with how the node enrolled
(`node-key.enroll.json`) and the provider's refresh token
(`node-key.refresh-token`, readable only by its owner). With `--trust-source idp` the
node names its participants after the certificate (`alice/laptop/payments`),
whatever `--person` says. A provider that wants a client secret even for the
device flow gets it from `$NOOSPHERE_OIDC_CLIENT_SECRET`.

`enroll` opens a browser at the sign-in link; `--no-browser` only prints it.
`--name` picks the node's name (the host name by default), and `--token-file`
takes an ID token from a file, or `-` for stdin, instead of signing in.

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

## Mixing in a trust list

With `--trust-source idp`, a trust list at `--trust` still counts and comes
first. Use it for nodes outside the organisation's sign-in, such as a partner's
org node. Key changes (`identity --rotate`) apply only to nodes in that list;
for a node with a certificate, see [Replace a key](../nodes/keys.md).

## Check

- `noosphere cert show ~/.config/noosphere/node-key.cert` says the certificate
  is valid and signed by a key in `org-ca`.
- The org node logs `enrolled` with the person, and every node logs
  `took a node certificate` for each new node.
- A node whose certificate expired is refused with `untrusted key` until it
  enrolls again.
- After two thirds of a certificate's life, the node logs `certificate
  renewed`, and the org node's `audit.jsonl` has a `renewed` entry.
