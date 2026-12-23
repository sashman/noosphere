# Trust and identity

This page explains how a node decides which other nodes to talk to: node
keys and the trust list, the encrypted link between two nodes, replacing a
key, and, for an organisation, trusting nodes through its identity provider
instead of a list. It builds on [Across machines](machines.md), which
introduced links and the org node. What each mechanism checks, step by
step, is in the security pages [Between machines](../security/network.md)
and [Identity and access](../security/identity.md).

## Node keys and the trust list

Every node has its own Ed25519 key pair, made the first time it is needed
and never overwritten. `noosphere identity` prints the node's line: its
public key, its person and its name. Person and node names use ASCII
letters, digits, `-`, `_` and `.`, up to 48 characters; `identity`,
`enroll` and a linked `node` refuse any other name, so a printed line
always parses. Without `--person`, the person is `$USER` up to any `@`,
less any other character: `ann.lee@acme.io` gives `ann.lee`, and the
command says when it had to change `$USER`. The
<dfn title="The file naming every trusted node's key, person and name">trust list</dfn>
holds one such line for every node this node trusts, and a node refuses a
link from any key that is not on its list under the name it claims. A node
is found by its name alone, so a node name is unique across the whole list,
whoever's node it is: a list with `alice laptop` and `bob laptop` is refused
(`node name laptop is listed twice`), and `noosphere trust check` says so
before the list is deployed. A running node whose list is edited into one
it refuses keeps the list it had, and reports why in `participants`,
`inbox` and the console until the file reads again. Even a
trusted link may only list participants, relay messages, fetch plans and
catch up.

The node a message starts on signs it, and every receiver checks the
signature against the key it trusts for that node. So a relay such as the
org node can pass a message on but not change it. Ids are scoped by person
(`alice/laptop/payments`), so one person's node cannot speak as another's
participant.

A running node reads its trust list again every few seconds, so adding a
node, replacing its key or removing it is an edit to the list, with no
restart; links on a key taken off the list close at once. The line format
is in [Trust-list line](../reference/formats.md#trust-list-line), and the
steps in [Link two of your own machines](../start/two-machines.md).

## Encrypted two-way links

Every link between two nodes is encrypted with the keys the trust list
already names, so there is no second key to make, copy or trust. Inside the
encrypted connection each node proves it holds its key, and that the key
the connection is encrypted to is its own, so no node can pass on another
node's handshake. Encryption has no off switch: a plain link would only be
a way to leak plans by mistake, and its cost is one handshake per link.

A link carries requests both ways, whichever node dialled, and two nodes
keep only one link between them even if both dial. A node that refused an
unknown key tells it when its trust list changes, so a newly trusted node
links at once instead of waiting for its next retry. The handshake, the
proof and the reasons a link is refused are in
[Between machines](../security/network.md).

## Replacing keys

`noosphere identity --rotate` makes a new key pair and a record, "this
node's key is now N", signed with both the old key and the new. The record
travels in link handshakes: a node that trusts the old key takes the new
one, closes links on the old key, and passes the change on, so it spreads
across the mesh without anyone editing a trust list. Two different changes
for the same old key mean someone else holds it, so every node refuses that
node until a person settles it.

<strong class="st">Limit.</strong> A rotation cannot recover from a stolen
key: whoever holds the old key can sign a change too
([Replacing a key](../security/network.md#replacing-a-key)). The steps are
in [Replace a key](../guides/nodes/keys.md), the record in
[Key-change record](../reference/formats.md#key-change-record).

<strong class="st">Not built.</strong> A trust list signed by an
organisation admin key, for organisations without an identity provider
([Links and keys](../project/roadmap.md#links-and-keys)).

## Sign-in

A trust list names every key, which does not scale to an organisation and
does not notice when someone leaves. With `--trust-source idp`, the
organisation's identity provider says who someone is, and a certificate
ties that person to a node key. Noosphere keeps no accounts.

**Certificates.** The organisation has one signing key, and every node is
given its public half once. A
<dfn title="The organisation's signed statement that a key is node N of person P or team T, until a time">certificate</dfn>
says "key K is node N of person P (or of team T, for a service node), until
time E", signed by that key, and a node trusts any node holding a valid
one. A node's own certificate travels in the link handshake; the others it
knows go to a node once it has proved its key, and are passed on, so a node
can check messages from nodes it never linked to; a newer certificate for
the same node replaces the older one, which is how a key is replaced under
sign-in. A trust list, if present, still counts, for nodes outside the
sign-in such as a partner's org node.

**Enrolling a person's node.**
<dfn title="Getting a node a certificate by signing in, or with a workload token">Enrollment</dfn>
starts with `noosphere enroll`. The person signs in with their provider
through a link and a code, so it works over SSH, and their node sends the
ID token to the org node over the encrypted link connection. The node first
checks that the org node holds a certificate from the organisation, so a
token never goes to an impostor, and a token can only enroll the key that
sent it. The org node checks the token and the person's group, and signs a
certificate in their name ([Enrolling a person's node](../security/identity.md#enrolling-a-persons-node)).

**Service nodes.** A CI runner or cloud agent has no person to sign in. A
<dfn title="A node owned by a team, enrolled with its platform's workload token">service node</dfn>
enrolls with its platform's workload token, under a rule in the org node's
settings that names the issuer, the claims that must match and the owning
team. Its participants read as `team:<team>/<node>/…`, so a service never
passes for a person ([Service nodes](../guides/org/service-nodes.md)).

**Renewal.** Certificates are short-lived. A running node renews its own
well before it runs out, the way it enrolled, and the new one reaches every
node in time, so links stay up. If renewal keeps failing, the certificate
expires and the node is refused until someone enrolls it again.

**Revocation.** A <dfn title="A signed record voiding every certificate issued before a time for a person, team, node or key">revocation</dfn>,
signed with the organisation's key, voids every certificate issued before a
time for a person or team, a node, or a key. Revocations spread like
certificates, and ahead of them, so a void certificate is never taken.
Enrolling again later issues a newer certificate, which is not covered, so
a revocation needs no undo ([Revoke access](../guides/org/revoke.md)).

**Leaving the company.** The org node can take SCIM pushes from the
provider, so a person deactivated or removed from the group that may enroll
is revoked at once, with no command to run
([Cutting someone off](../security/identity.md#cutting-someone-off)).

**The signing key off the org node.** Instead of a key file, the org node
can use a signer command: a KMS, a hardware key, or an admin's machine. It
checks every signature against the organisation's public key before using
it ([Keep the signing key off the org node](../guides/org/signer.md)).

**The audit journal.** The org node appends a line for each enrollment,
revocation and org-console sign-in to its
<dfn title="The org node's append-only record of enrollments, revocations and console sign-ins">audit journal</dfn>,
a file apart from the node's [journal](observability.md#the-journal), never
pruned, for the organisation to keep as long as its rules say
([Audit and compliance](../security/audit.md#the-audit-journal)).

Without `--trust-source idp`, a node uses its trust list, so a small team
sees no change. Certificate lifetimes and the other defaults are in
[Security settings](../reference/security-settings.md#sign-in-and-enrollment).

<strong class="st">Not built.</strong> A group poll for providers that
cannot push SCIM, roles from groups, and the rest listed under
[Sign-in](../project/roadmap.md#sign-in).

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
