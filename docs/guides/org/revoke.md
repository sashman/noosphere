# Revoke access

A certificate stops counting before it expires once the organisation revokes
it. This page covers someone leaving, a stolen laptop, and a team whose
service nodes should stop. With a trust list instead of sign-in, revoking is
deleting the node's line from every copy of the list; see
[Run nodes](../nodes/linking.md).

## What a revocation does

A revocation names a person or team (`alice`, `team:payments`), a node, or a
key, and covers every certificate issued for it until then. When it names
more than one, all must match. It is signed with the organisation's key, and
every node takes it and closes the links it covers within seconds. Enrolling
again later gets a new certificate, which is not covered, so a revocation
needs no undo.

Revocations spread like certificates: when a link comes up, before
certificates, so a revoked one is never taken; and as soon as a node takes
one. A node that was away learns of it when it next links.

## From the provider, over SCIM

Okta, Entra ID and others push users and groups to apps over SCIM 2.0. Add an
endpoint to the [enrollment settings](sign-in.md#3-run-the-org-node-with-enrollment):

```json
"scim": { "listen": "127.0.0.1:7721", "token-file": "scim-token" }
```

Put it behind your TLS proxy (the provider needs HTTPS) at
`https://noosphere.example.com/scim/v2`. Give the provider the token from
`scim-token` (at least 32 characters; a relative path is read from the
settings file's folder). The org node then revokes:

- every node of a person deactivated or deleted at the provider;
- every node of a person removed from `required-group`;
- every service node of a team whose group is emptied or deleted.

It keeps only what it needs to notice those changes, in `scim-state.json`
in the node's `--state-dir`, else next to the settings (`state-file` for elsewhere): each user's id, `userName`,
emails and whether they are active, and each group's members. Ids are
random, so they never repeat. A state file that does not read stops the
node from starting, rather than losing every user the provider knows; move
it away and have the provider provision again to start over.

The person revoked is whoever enrolled with any of the SCIM user's names
(`userName` or an address in `emails`) as a `preferred_username`, `email`,
`upn` or one of `name-claims`: enrollment records those in `people.json`
([How a person is named](sign-in.md#how-a-person-is-named)). A person who
has not enrolled since that record began is found by the name enrollment
would give `userName` (`alice@acme.example` is `alice`), unless another
account holds that name. That is a guess: someone who enrolled as
`alice.lee` is missed. Each guess is logged and written to the audit journal
(`"state": "guessed"`, with the name), so check those; the record began when
the org node first ran 0.6.2, and a person is in it once they enroll or
renew again. A change that finds no one, or names a user id
the node does not know, revokes nothing and is logged and written to the
audit journal (`"state": "no-person"` or `"unknown-user"`).

Test it by deactivating a test user: their node's links close within seconds.

<strong class="st">Not built.</strong> Polling a provider that cannot push
SCIM. See [Identity providers](../../reference/providers.md).

## By hand, for a stolen key or a provider without SCIM

```sh
noosphere cert revoke --signing-key ~/noosphere-admin/signing-key \
  --subject alice --reason "left" --to /etc/noosphere/revocations.jsonl
# or --node laptop, or --key <stolen key>, or --subject team:payments
```

It appends the signed revocation to the file given in `--to`. With the
signing key kept elsewhere, give `--signer-command` and `--public-key`
instead of `--signing-key`; see [Keep the signing key off the org node](signer.md).

Run the org node with `--revocations /etc/noosphere/revocations.jsonl`. It
reads the file again at each trust reload (every 5 seconds by default) and
passes new revocations on.

## Check

- Every node logs `took a revocation`, with what it covers and the reason.
- The revoked node is refused with `untrusted key` until it enrolls again.
- The org node's `audit.jsonl` has a `revoke` entry, with where it came from
  (`file`, `scim`, or the node that passed it on). See
  [Read the audit journal](../watch/audit.md).
