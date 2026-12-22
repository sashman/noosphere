# Trust and identity

This page explains how a node decides which other nodes to talk to: node
keys and the trust list, the encrypted link between two nodes, replacing a
key, and, for an organisation, trusting nodes through its identity provider
instead of a list. It builds on [Across machines](machines.md), which
introduced links and the org node.

## Node keys and the trust list

Every node makes an Ed25519 key pair the first time it runs
(`~/.config/noosphere/node-key` by default). `noosphere identity` prints the
node's line: its public key, its person and its name.

The <dfn title="The file naming every trusted node's key, person and name">trust list</dfn>
(`~/.config/noosphere/trusted-nodes` by default) holds one such line for
every node this node trusts. A node refuses a link from any key that is not
on its list under the name it claims. Even a trusted link may only list
participants, relay messages, fetch plans and catch up.

The node a message starts on signs it, and every receiver checks the
signature against the key it trusts for that node. So a relay such as the
org node can pass a message on but not change it. Ids are scoped by person
(`alice/laptop/payments`), so one person's node cannot speak as another's
participant.

A running node reads its trust list again every 5 seconds
(`--reload-trust-every`). Adding a node, replacing its key or removing it is
an edit to the list, with no restart; links on a key taken off the list
close at once.

## Encrypted two-way links

Every link between two nodes is encrypted with the keys the trust list
already names, so there is no second key to make, copy or trust.

- The dialling node sends one plain line naming the protocol, then the two
  nodes run a Noise handshake (`Noise_XX_25519_ChaChaPoly_BLAKE2s`). Each
  node's static key is its Ed25519 node key in X25519 form.
- The link's own challenge then runs inside the encrypted connection, and
  each side checks that the key the connection is encrypted to belongs to
  the node that claims it. So no node can pass on another node's handshake.
- **No plain mode.** Encryption has no off switch. A plain link would only be
  a way to leak plans by mistake; its cost is one handshake per link.
- **One link kept.** A link carries requests both ways. If two nodes end up
  with two links (both name each other with `--peer`, or an old connection
  lingers after a restart), both keep the one dialled by the node whose name
  sorts first, the newest of equals, and close the other quietly. A node
  never dials the address another advertises (`--advertise` only shows up
  in logs and journals).
- **A refused node is told when it is trusted.** A node that refuses an
  unknown key keeps the refused connection open for a while (at most 64, for
  at most 10 minutes). When its trust list changes, it says so, and the
  refused node dials again at once instead of waiting for its next retry
  (which backs off to 30 seconds).

See [Between machines](../security/network.md) for what an observer on the
wire can and cannot see.

## Replacing keys

`noosphere identity --rotate` makes a new key pair and a record, "this
node's key is now N", signed with both the old key and the new. The record
travels in the link handshake both ways. A node that trusts the old key
takes the new one, keeps the change next to its trust list
(`<trust list>.changes`; the list itself is left as the person wrote it),
closes links on the old key and refuses it from then on. It passes the
change on at once, so the org node spreads it, and nodes that were away get
it when they next link. Changes chain (A to B, then B to C) and are taken in
any order. `--take-key-changes off` turns this off; a new key then goes in
the list by hand.

A link's encryption key is the node key in X25519 form, so a new node key is
also a new encryption key.

**Conflicts.** Two different changes for the same old key mean someone else
holds it. A node that sees both takes neither, refuses that node, journals
the conflict, and passes both on, so every node refuses it. A person settles
it by editing the list and the changes file.

<strong class="st">Limit.</strong> A rotation cannot recover from a stolen
key: whoever holds the old key can sign a change too. Under a trust list, a
stolen key is removed by editing every copy of the list; under sign-in
(below), it is revoked.

<strong class="st">Not built.</strong> A trust list signed by an
organisation admin key, for organisations without an identity provider.

## Sign-in

A trust list names every key, which does not scale to an organisation and
does not notice when someone leaves. With `--trust-source idp`, the
organisation's identity provider says who someone is, and a certificate
ties that person to a node key. Noosphere keeps no accounts.

**Certificates.** The organisation has one signing key (`noosphere cert
init`), and every node is given its public half once, in its `org-ca` file.
A <dfn title="The organisation's signed statement that a key is node N of person P or team T, until a time">certificate</dfn>
says "key K is node N of person P (or of team T, for a service node), until
time E", signed by that key. A node with `--trust-source idp` trusts any node
holding a valid one. A trust list, if present, still counts and comes first,
for nodes outside the sign-in such as a partner's org node.

Certificates travel in the link handshake and are passed on as soon as a
node takes one, so a node can check messages from nodes it never linked to.
A newer certificate for the same node replaces the older one, which is how a
key is replaced under sign-in. An expired certificate is dropped at the next
trust reload, and links on that key close everywhere.

**Enrolling a person's node.**
<dfn title="Getting a node a certificate by signing in, or with a workload token">Enrollment</dfn>
starts with `noosphere enroll --org <host:port>`. The node asks the org node
where to sign in, signs the person in with the OAuth device flow (a link and
a code, so it works over SSH), and sends the ID token over the encrypted link
connection. Before sending, it checks that the org node holds an `org`
certificate from `org-ca` for the key the connection is encrypted to, so a
token never goes to an impostor; and since the connection is encrypted to
the node's own key, a token can only enroll the key that sent it. The org
node (`--enroll <settings>`) checks the token against the provider's
published keys, requires a group (`noosphere-members` by default), names the
person from the token, signs a certificate, and passes it on. A node name
belongs to one person or team at a time.

**Service nodes.** A CI runner or cloud agent has no person to sign in. A
<dfn title="A node owned by a team, enrolled with its platform's workload token">service node</dfn>
enrolls with its platform's workload token (`noosphere enroll --workload
github-actions`, or `--token-file` for a Kubernetes token) under a rule in the
org node's settings: an issuer, an audience, claims that must match, the
owning team, a node-name prefix and a lifetime. Its participants read as
`team:<team>/<node>/…`, so a service never passes for a person.

**Renewal.** A running node renews its certificate two thirds of the way
through its life, the way it enrolled: with the provider's refresh token, by
reading its token file again, or with a fresh workload token. The new
certificate reaches every node before the old one runs out, so links stay
up. `noosphere enroll --renew` does it at once. If renewal keeps failing, the
certificate expires and the node is refused until someone enrolls it again.

**Revocation.** A <dfn title="A signed record voiding every certificate issued before a time for a person, team, node or key">revocation</dfn>,
signed with the organisation's key, voids every certificate issued before a
time for a person or team, a node, or a key. Revocations are separate
records kept as a set, so two admins revoking at once never overwrite each
other. They spread like certificates, and ahead of them when a link comes
up, so a void certificate is never taken. Enrolling again later issues a
newer certificate, which is not covered, so a revocation needs no undo.
`noosphere cert revoke` writes one to a file the org node reads
(`--revocations`), for a stolen key or a provider without SCIM.

**Leaving the company.** The org node can take SCIM 2.0 pushes from the
provider (`scim` in the enrollment settings). A person deactivated or
deleted, removed from the group that may enroll, or a service team whose
group is emptied or deleted, is revoked at once. The org node keeps only
each user's id, name and whether they are active, and each group's members.

**The signing key off the org node.** Instead of a key file, the org node can
use a signer command that signs what it is given and prints the signature:
a KMS's or hardware key's own tool, or `ssh` to an admin's machine running
`noosphere cert sign`. Every signature is checked against the configured
public key before it is used.

**The audit journal.** The org node appends one JSON line for each
enrollment (enrolled, renewed or refused, and why), each revocation it takes
and where from, and each sign-in to, refusal by, page opened in and sign-out
from the org console ([Seeing the mesh](observability.md#the-org-console-behind-sign-in)). The
<dfn title="The org node's append-only record of enrollments, revocations and console sign-ins">audit journal</dfn>
(`audit.jsonl` by default) is a file apart from the node's
[journal](observability.md#the-journal): never pruned, for the organisation
to keep as long as its rules say.

**Defaults.**

| Setting | Default |
|---|---|
| Trust source | `--trust-source file`: a trust list, so a small team sees no change |
| Person certificate | 7 days |
| Service certificate | 24 hours |
| Longest certificate | 90 days; revocations older than that are let go |
| Renewal | two thirds of the way through a certificate's life |

<strong class="st">Not built.</strong> Polling a provider's groups for
providers that cannot push SCIM; roles from groups (member, observer,
admin); approvals for a service node routed to its owning team; trusting
another organisation's signing key for named groups.

Next: [Seeing the mesh](observability.md).

Go deeper: [Sign-in and enrollment](../guides/org/sign-in.md),
[Service nodes](../guides/org/service-nodes.md),
[Revoke access](../guides/org/revoke.md),
[Keep the signing key off the org node](../guides/org/signer.md),
[Replace a key](../guides/nodes/keys.md),
[Certificates, revocations and key changes](../reference/formats.md),
[Identity providers](../reference/providers.md),
[Identity and access](../security/identity.md),
[Keys and key custody](../security/keys.md),
[Audit and compliance](../security/audit.md).
