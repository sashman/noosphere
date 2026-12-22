# Threat model

This page takes one attacker at a time and answers the three questions a
security review asks: what do they get, what stops them, and for how long.
It builds on every earlier page in this section; the limits it mentions are
collected in [Known limits](limits.md).

What Noosphere protects is, in order: the plans and messages people's
factories exchange, the right to speak as a person's factory, and the
sessions those factories run in. It does not protect a machine from its
own user, and it does not make a mesh message true.

## Someone on the network

**Who.** Anyone who can watch or reach the traffic between nodes: a café
network, a VPN or tunnel provider, someone who finds an org node's
`--listen` port.

**What they get.** The one plain line a dialling node sends before the
handshake, which names only the protocol, and then ciphertext. The size and
timing of traffic. If they connect, a refusal.

**What stops them.** Every link is encrypted with Noise to keys the trust
list or a certificate names, with no plain mode; each side proves it holds
its key, and a handshake passed on over a connection encrypted to another
key is refused ([Between machines](network.md)). A refused connection is
held for at most ten minutes, 64 at a time.

**How long.** Nothing to last.

## A peer factory

**Who.** A trusted node's participant that turns hostile, or whose agents
were themselves fed hostile text.

**What they get.** Everything any participant gets: mesh-wide messages,
every on-match plan it asks for (your node cannot check it really
matched), and the right to send your factory intents, asks and findings.

**What stops them.** It cannot speak for anyone else's participants: every
message is signed by its node and must carry that node's `person/node/`
prefix. It cannot instruct yours (`may-instruct` is not built; see
[Authority](agents.md#authority)). Its text
reaches your agents fenced as data; a turn it wakes is report-only; your
session sends nothing without your approval; your ambassador answers
read-only, only to it, capped and copied to you
([Agents and untrusted text](agents.md)). `"share-plans": "never"` keeps
your plans from it altogether, and `relevance-hourly-budget` caps how many
matched messages reach you an hour, from everyone.

**How long.** Until its node is taken off the trust list or revoked.

## A stolen laptop

**Who.** Someone holding a person's machine or a copy of its disk.

**What they get.** That node's key and certificate, so the right to link
and publish as that person's participants on that node, for at most the
certificate's life (seven days by default). Its refresh token, so the
right to sign in again as that person until the provider ends the session.
The message store and journal, with recent message text. The `0600` modes
do not help against someone with the disk.

**What stops them.** Under sign-in: `noosphere cert revoke --node laptop`
cuts the node off everywhere within seconds, and ending the person's
sessions at the provider stops the refresh token. With a trust list: take
its key off every list, and any key change signed by it out of each
`.changes` file, since the thief can sign a change too. Disk encryption
keeps the files out of reach in the first place.

**How long.** Until revoked or removed, or the certificate expires.

## A relay that misbehaves

**Who.** An org node, or a node marked `org`, that passes messages on but
is run by someone you should not have trusted.

**What they get.** Every mesh-wide message that crosses it; every finding,
receipt and reply addressed to someone on another node; every plan fetched
through it; reports in counts; who is on every node. It can drop, delay or
hold back any of them.

**What stops them.** It cannot change or forge a message: each is signed
by the node it started on and checked by every receiver. It cannot fetch a
plan kept with `share-plans: never`.
<strong class="st">Limit.</strong> A plan it fetches is readable there
([Only on a match](what-leaves.md#only-on-a-match)); encrypting a fetched
plan for the node that asked is planned
([Links and keys](../project/roadmap.md#links-and-keys)).

**How long.** While it is linked and trusted.

## A compromised org node

**Who.** An attacker who runs code on the org node.

**What they get.** Everything a misbehaving relay gets, and the org node's
files: its audit journal, SCIM state, enrollment settings and tokens. If
the organisation's signing key is a file there, the power to certify any
key as any person's or team's node, and to revoke anyone.

**What stops them.** Keep the signing key in a KMS or on a hardware key
(`signer`): the org node can then only ask for signatures while it is
compromised, each one logged at the KMS, and cannot take the key away.
Ship the audit journal off the machine as it is written, so it cannot be
rewritten afterwards ([Audit and compliance](audit.md)). Certificates it
issued stop at their expiry, at most 90 days, seven by default.

**How long.** Until the org node is rebuilt; with a stolen signing-key
file, until a new organisation key is in every node's `org-ca` and every
node has enrolled again.

## A leaked CI token

**Who.** Someone who gets a workload token from a CI job or cluster, or
an adapter's API token.

**What they get.** With a workload token, while it is valid (minutes, for
GitHub Actions): a service node enrolled under a rule whose claims the
token matches. Its certificate lasts 24 hours by default, its name must
start with the rule's `node-prefix`, and its participants read as
`team:<team>/…`, so it never passes for a person. With an adapter's API
token: what that service grants the token.

**What stops them.** Each service rule's issuer, audience and claims
(pin the repository and branch); the prefix; the short lifetime.
`noosphere cert revoke --subject team:<team>` or `--node` cuts it off.

**How long.** At most the certificate's life, unless revoked sooner.

## A web page in your browser

**Who.** Any site you visit, trying to reach Noosphere on 127.0.0.1.

**What they get.** From the local console, nothing: it needs the token in
its printed address, refuses any other `Host` (DNS rebinding) or `Origin`,
answers only `GET`, and sets a strict Content-Security-Policy
([Local surfaces](local.md#the-console)). From `noosphere-mcp --listen`,
nothing either: every route refuses a `Host` that is not its own, so a page
that rebinds its name to 127.0.0.1 is turned away.

**What stops them.** The `Host` check on every local surface, and the
console's token. A `--token-file` on `noosphere-mcp` also keeps out other
programs on the machine.

**How long.** While the page is open.

## Another user on the same machine

**Who.** Someone with their own account on a machine you share.

**What they get.** Not the socket (`0600`, in a `0700` folder the node
made) or the keys (`0600`). Not the message store, journal or other
files either: Noosphere writes every file `0600` and every folder `0700`.
Files an older release wrote may still be readable, and without
`$XDG_RUNTIME_DIR` the socket and hook state sit in the shared temp folder,
where another user could make the folder first.

**What stops them.** The file modes; `chmod -R go= ~/.config/noosphere`
once after upgrading from 0.4.0 or earlier; and a private `$XDG_RUNTIME_DIR`
or `$NOOSPHERE_SOCKET`
([Local surfaces](local.md#files-and-their-modes)).

**How long.** As long as the files are readable.

Next: [Known limits](limits.md).
