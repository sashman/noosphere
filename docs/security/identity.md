# Identity and access

A link is only as good as the answer to "is this key really that node, and
whose is it?". How Noosphere answers it, with a trust list you edit or with
your organisation's identity provider through certificates, is explained in
[Trust and identity](../concepts/identity.md). This page is the reviewer's
detail: what each way checks, how someone is cut off, and who may open the
org console. [Between machines](network.md) covers how a node proves it
holds its key; this page is about which keys are trusted.

## Trust list or sign-in

| | Trust list (`--trust-source file`, default) | Sign-in (`--trust-source idp`) |
|---|---|---|
| Who decides | whoever edits the file on each machine | the identity provider, through the organisation's signing key |
| What a node is given | every trusted node's key, person and name | the organisation's public key, once (`org-ca`) |
| Adding a node | a line in every trust list | the person signs in (`noosphere enroll`) |
| Cutting one off | remove its line everywhere | revoke it once, by hand or over SCIM |
| Fits | a small team, no org node needed | an organisation |

The trust list is `~/.config/noosphere/trusted-nodes` by default
(`--trust`), one `<public key> <person> <node name>` line per node, as
`noosphere identity` prints them. A node name appears on one line only,
even for different people, as with certificates (rule 7 below); `noosphere
trust check <file>` refuses a list a node would refuse. With `--trust-source idp`, a trust list,
if present, still counts and comes first, which is how you mix in a node
the provider does not know.

## Certificates

A certificate says "key K is node N of person P (or of team T, for a
service node), until time E", signed with the organisation's signing key.
A node with `--trust-source idp` trusts any node holding a valid one.

A certificate lasts 7 days for a person's node and 24 hours for a service
node by default, and never more than 90 days; the settings are in
[Security settings](../reference/security-settings.md#sign-in-and-enrollment).

- **Renewal.** A running node renews two thirds of the way through its
  certificate's life, the way it enrolled: with the provider's refresh
  token, a token file read again, or a fresh GitHub Actions token. The new
  certificate reaches every node before the old one runs out. If renewal
  fails, the certificate expires and the node is refused until someone
  enrolls it again. `noosphere enroll --renew` renews at once.
- **Expiry closes links.** A node lets go of an expired certificate at its
  next trust reload, and links on that key close everywhere.
- **Spread like key changes.** Certificates travel in the link handshake and
  as soon as a node takes one, so a node can check messages from nodes it
  never linked to.
- **A newer certificate replaces the older one** for the same node. That
  is how a key is replaced under sign-in: enroll the new key.

## Enrolling a person's node

`noosphere enroll --org <host:port>`:

1. Your node asks the org node where to sign in.
2. **It checks the org node first.** It sends a token only if the org node
   holds a certificate from your `org-ca`, marked `org`, for the key the
   connection is encrypted to. A node given another organisation's key
   sends nothing.
3. You sign in with the OAuth device flow (RFC 8628), so it works over SSH.
4. Your node sends the ID token over the link connection, which is
   encrypted to your node's own key. The org node refuses to enroll any
   key but the one the connection is encrypted to, so a token can only
   enroll the key that sent it.
5. The org node checks the token against the provider's published keys:
   issuer, audience, expiry and signature. It takes RSA, RSA-PSS, ECDSA and
   EdDSA signatures only, never `none` or a shared secret.
6. It requires the group in `required-group` (`noosphere-members` by
   default; `null` lets anyone the provider signs in enroll), names you
   from `preferred_username` or `email` (not from an email the provider
   marks unverified), and signs a certificate. A name belongs to the
   provider account (`sub`) that first enrolled under it, so two accounts
   whose names read the same are never one person
   ([How a person is named](../guides/org/sign-in.md#how-a-person-is-named)).
7. A node name belongs to one person or team at a time: enrolling a name
   someone else holds is refused.

Each enrollment, renewal and refusal is written to the
[audit journal](audit.md). The refresh token is kept next to your node key,
readable only by you (see [Keys and key custody](keys.md)).

## Service nodes

A CI runner or a cloud agent has no person to sign in. The org node's
enrollment settings hold service rules, each with an issuer (GitHub
Actions, a Kubernetes cluster, any OIDC workload issuer), an audience
(`noosphere` by default), claims the token must have (at least one), the
owning team, a node-name prefix, and a lifetime. A matching workload token
gets a `service` certificate, and the node's participants read as
`team:<team>/<node>/…`, so a service never passes for a person.
`noosphere enroll --workload github-actions` asks the job for its token.
See [Service nodes](../guides/org/service-nodes.md).

<strong class="st">Check.</strong> `node-prefix` is empty by default. Set
it in every rule, so a service node cannot take a name a person might use.

## Cutting someone off

- **By hand.** `noosphere cert revoke --subject alice --to revocations.jsonl`
  (or `--node laptop`, or `--key <stolen key>`, or `--subject team:ci`)
  appends a revocation, signed with the organisation's key, to a file the
  org node reads with `--revocations`. It voids every certificate issued
  before that moment for everything it names.
- **From the provider.** With `scim` in the enrollment settings, the
  provider pushes users and groups to the org node over SCIM 2.0, behind a
  bearer token. A user deactivated or deleted, a user removed from the
  enrolling group, or a service team's group emptied or deleted, is revoked
  at once. The person revoked is whoever enrolled under the user's
  `userName` or emails, as enrollment recorded them. The org node keeps
  only each user's id, names and whether they are active, and each
  group's members, and will not start on a damaged record.
- **Kept as a set.** Revocations are separate records, never one list that
  is rewritten, so two admins revoking at once never overwrite each other.
- **How fast.** A revocation spreads like a certificate, ahead of
  certificates when a link comes up, so a void one is never taken. Links
  close everywhere within seconds, at each node's next trust reload; a node
  that was away learns of it when it next links.
- **No undo needed.** Enrolling again later issues a newer certificate,
  which the revocation does not cover.

See [Revoke access](../guides/org/revoke.md).

## The org console

`noosphere console --sign-in <settings>` serves an org node's console to
the people your sign-in admits. It refuses to run on a person's node, whose
console shows message text. One of two ways in:

- **The console signs people in itself**, with the OIDC authorization code
  flow and PKCE (`S256`). Each sign-in gets a fresh random `state`, `nonce`
  and verifier; the `nonce` in the ID token must match, and an unfinished
  sign-in is forgotten after ten minutes. Sessions live in memory for
  `session-hours` (8 by default), so a restart signs everyone out. With an
  `https` public address, the cookie is `__Host-noosphere`, `Secure`,
  `HttpOnly` and `SameSite=Lax`.
- **A sign-in proxy signs people in** (Cloudflare Access, Google IAP,
  Pomerium, oauth2-proxy), and the console checks the signed token it
  attaches to every request against the issuer's keys and the audience. An
  identity header on its own is never trusted.

`allow` lists emails, email domains and groups; empty admits nobody. An
email or domain matches only the token's `email` claim, never a user name,
and only when the provider has not marked it unverified.
The `Host` and `Origin` checks take the public address, and the console
stays read-only. Every sign-in, refusal, page opened and sign-out goes to
the audit journal. See [The org console](../guides/org/console.md).

<strong class="st">Check.</strong> With a plain `http` public address the
cookie is named `noosphere` and is not `Secure`. Serve the org console over
HTTPS.

<strong class="st">Not built.</strong> The rest of sign-in, such as a group
poll for providers that cannot push SCIM and roles from groups; see
[Sign-in](../project/roadmap.md#sign-in) in the roadmap.

Next: [Keys and key custody](keys.md).
