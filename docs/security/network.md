# Between machines

How links work, and why, is explained in
[Across machines](../concepts/machines.md) and
[Trust and identity](../concepts/identity.md). This page is the reviewer's
detail: how a link is protected, what a linked node may ask for, and how a
node refuses one it does not trust. Which keys are trusted at all is on the
next page, [Identity and access](identity.md).

## Every link is encrypted

Before any message, the dialling node sends one plain line naming the
protocol, and the two nodes run a Noise handshake,
`Noise_XX_25519_ChaChaPoly_BLAKE2s` (the `snow` crate). After it, every
byte of the connection is encrypted, in Noise messages of at most 64 KiB.

- **One key per node.** Each node's static Noise key is its Ed25519 node
  key in X25519 form, converted as libsodium does, so there is no second
  key to make, copy or trust. Using one key for both is analysed in
  [ePrint 2021/509](https://eprint.iacr.org/2021/509).
- **No plain mode.** Encryption has no off switch. A node never sends a
  message before the handshake, and the encryption handshake must finish
  within ten seconds. The time limits on the rest are under
  [Who may connect](#who-may-connect).
- **What a tap on the wire sees.** The plain first line, and then only
  ciphertext: no plan, summary, id or handshake text. The link tests check
  exactly that.

## Proving who is on the other end

Inside the encrypted connection, each node proves it holds its key:

1. Each side sends a fresh nonce, and the other signs it with its node
   key.
2. The key must be trusted for the node name it claims, by the trust list
   or a certificate (see [Identity and access](identity.md)). A key that
   belongs to another node is refused.
3. The X25519 form of that key must be the key the connection is encrypted
   to. So no node can pass on another node's handshake over a connection
   encrypted to its own key.

A node that fails any step is refused, and the refusal goes in both nodes'
journals as a `link` entry with the reason (`untrusted key`, `bad proof`,
`encryption key does not match`, `key belongs to another node`).

Until a node has proved its key, it is shown, and may show, only what makes
that key trusted: the other node's own certificate and the changes of its
own key. The other certificates and key changes each node knows of, which
say who is in the organisation, travel only once the link is up. So
whoever reaches the port learns nothing of the roster, and the signatures
a node checks for a caller that has proved nothing are a handful, not
thousands. Certificates are checked without holding the trust list's lock.

## Every message is signed where it starts

The node a message is published on signs it with its node key. Every node
that receives it, directly or through an org node, checks:

- the signature, against the key it trusts for the node of origin;
- that the sender's id starts with that node's `person/node/` prefix, so
  no node can speak for another person's participants;
- that the body matches its category. A `report` must also have a
  report's fields and types, take at most 512 KiB, and carry lines per plan
  only at the `conversations` level; an org node keeps only a report's own
  fields in its journal ([Report envelope body](../reference/formats.md#report-envelope-body)).

So an org node can pass a message on but cannot change it or write one in
someone else's name. It can still read it, hold it back or drop it (see
[Threat model](threat-model.md)).

## What a link may do

A linked node may ask for only these things. Anything else is refused with
"a link may only relay, fetch, catch up and list participants".

| Request | What it does |
|---|---|
| `ping` | Version check |
| `participants` | List who is on the node (see [What leaves your machine](what-leaves.md#to-every-linked-node)) |
| `relay` | Hand over a signed message |
| `fetch` | Ask for an intent's plan, which the sender's node refuses under `share-plans: never` |
| `catch-up` | Ask for what it missed since its saved cursor |
| `key-changes`, `certificates`, `revocations` | Pass on records that are themselves signed and checked |

A node never dials an address another node advertises: `--advertise` is
only shown in logs and journals. A catch-up gives an ordinary node only
mesh-wide messages and those addressed to its own participants; only a
node marked `org` gets what is addressed to people on other nodes. A node
keeps what it passed on for `--hold-hours` (24 by default) so nodes that
were away can catch up. Its saved cursor moves past what it took and what
it can never take (a bad signature, a body that does not match), but not
past a message from a node it does not trust yet, whose certificate may
still be on its way, or for someone not joined yet: that is asked for again
at each poll, for up to ten minutes, then dropped with a `gave-up` journal
entry. `noosphere inbox` and `noosphere participants` list what waits.

## Who may connect

`noosphere node --listen` takes connections from anyone who can reach the
address, so use an address only trusted machines reach, such as a tailnet
address. A connection that does not complete the handshake and the proof
above gets the node's own certificate and key changes, from its challenge,
and then the refusal. On an org node with `--enroll`, an
unproven connection may also ask where to sign in and present a sign-in
token, which is how enrollment works (see
[Identity and access](identity.md#enrolling-a-persons-node)).

A connection must be linked within 30 seconds of being accepted, sending
each request within ten; otherwise it is closed. At most 256 connections
wait to be linked at once, and one more is closed straight away until one
of them links or goes. `noosphere enroll` holds no connection while its
person signs in: it asks where to sign in, closes, and dials again with the
token, so connections that ask and go quiet keep no one from enrolling. For
nodes from before 0.6.3, which wait on the connection, one that asked where
to sign in waits apart, for up to 30 minutes, at most 64 at once; when all
64 are taken, a new one keeps the 30-second limits.
The dialling side gives up on an answer after the same 30 seconds, and
`noosphere enroll` after 30 seconds. A failed `accept`, such as running
out of file descriptors, is logged and the listener carries on; only a
listener that is gone stops the node.

A node needs no listener to be a full member: one that only dials out
(`--peer`) is treated exactly like one that was dialled, and nothing dials
back the address a node advertises: peers only show it in logs and journals.
A link carries requests both ways, and a large frame (a plan) arriving while
the node is answering another request is read whole, never cut off. If two nodes end up with two links (both name each
other with `--peer`, or an old connection lingers after a restart), both
keep the one dialled by the node whose name sorts first, the newest of
equals, and close the other quietly.

## Refused keys

When a node refuses a key it does not trust, it keeps the refused
connection open (at most 64 at once, for at most ten minutes) and, when its
own trust list changes, says so on it. The refused node then dials again at
once instead of at its next retry, which backs off to 30 seconds. An older
node closes the connection instead.

Each node reads its trust list again every five seconds
(`--reload-trust-every`; `0` reads it only at start). A key taken off the
list, or a certificate that expires or is revoked, closes that node's links
at once.

## Replacing a key

`noosphere identity --rotate` makes a new key pair and a record saying
"node X's key is now N", signed with both the old key and the new one,
kept next to the key in `node-key.key-changes.jsonl`. The record travels in
every link handshake, both ways. A node that trusts the old key takes the
new one, keeps the change in `<trust list>.changes` (the list itself is
left as you wrote it), closes links on the old key and refuses it from then
on. It passes the change on at once, so an org node spreads it, and a node
that was away gets it when it next links. Changes chain (A to B, then B to
C) and are taken in any order. Since a link is encrypted to the node key in
X25519 form, a new node key is also a new encryption key. See
[Replace a key](../guides/nodes/keys.md) and
[Key-change record](../reference/formats.md#key-change-record).

`--take-key-changes off` turns this off; a new key then goes in the list
by hand.

<strong class="st">Limit.</strong> A key change cannot recover from a
stolen key: the thief can sign a record too. Take a stolen key off every
trust list, or revoke its certificate (see [Identity and access](identity.md)).

## Key conflicts

Two different changes for the same old key mean someone else holds that
key. The node takes neither, refuses that node, journals a `trust` entry
with `key-conflict`, and passes both changes on, so every node refuses it.
A person settles it by editing the trust list and the `.changes` file.

## Versions

Links speak protocol 1, which nodes have spoken since 0.2. A newer node
that gets a plain request from an older one answers, in the old protocol,
that it needs 0.2 or newer, and journals the older node once; a newer node
that gets a plain error back says the peer runs an older Noosphere. There
is no fallback to an unencrypted link. Mixed releases from 0.2 on link, so
an organisation can upgrade one machine at a time; see
[Which versions link](../guides/nodes/upgrade.md#which-versions-link).

Next: [Identity and access](identity.md).
