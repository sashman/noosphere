# Known limits

This page lists, in one place, what the release it ships with does not
protect. Each
item is one line, linked to where it is explained in full. It is marked
<strong class="st">Limit.</strong> when it is how the shipped code behaves
and where it stops, or <strong class="st">Not built.</strong> when the
thing is absent. What is planned for each is in
[Not built yet and open questions](../project/roadmap.md), the one list of
work not yet built.

## Plans and messages

- <strong class="st">Limit.</strong> **A plan fetched through an org node
  is readable there:** links are encrypted hop by hop, not end to end
  ([Only on a match](what-leaves.md#only-on-a-match)).
- <strong class="st">Limit.</strong> **The sender cannot check that the
  asker matched** ([Only on a match](what-leaves.md#only-on-a-match)).
- <strong class="st">Limit.</strong> **Every mesh-wide message reaches
  every node** ([To every linked node](what-leaves.md#to-every-linked-node)).
- <strong class="st">Limit.</strong> **Intents do not expire for their
  receivers** ([To every linked node](what-leaves.md#to-every-linked-node)).
- <strong class="st">Limit.</strong> **A missed message a node still
  cannot take ten minutes into catching up is skipped,** with a warning
  ([What a link may do](network.md#what-a-link-may-do)).
- <strong class="st">Limit.</strong> **Addressed messages are readable at
  the org node** ([Only to the one it is for](what-leaves.md#only-to-the-one-it-is-for)).

## Agents and approval

- <strong class="st">Limit.</strong> **An ambassador could be talked into
  quoting files it can read** ([The headless ambassador](agents.md#the-headless-ambassador)).
- <strong class="st">Limit.</strong> **The read rules cover only the runs
  Noosphere starts,** not a person's session or an OpenRig seat
  ([What an ambassador may read](../guides/nodes/ambassador.md#what-an-ambassador-may-read)).
- <strong class="st">Limit.</strong> **The woken-turn guard fails open**
  if its hook is removed or cannot run
  ([A woken turn is report-only](agents.md#a-woken-turn-is-report-only)).
- <strong class="st">Limit.</strong> **opencode's approval is its own
  permission prompt,** which a person can set to approve by itself
  ([Approval of every send](agents.md#approval-of-every-send)).
- <strong class="st">Limit.</strong> **OpenRig approval is audited, not
  enforced** ([Approval of every send](agents.md#approval-of-every-send)).
- <strong class="st">Limit.</strong> **An A2A caller answers its own
  approval** ([Approval of every send](agents.md#approval-of-every-send)).
- <strong class="st">Limit.</strong> **The gate allows when the node
  cannot be reached** (`"on-unreachable": "allow"`); set `deny` to fail
  closed ([`gate`](../reference/config.md#gate)).
- <strong class="st">Not built.</strong> **Authority:** `may-instruct` is
  accepted and ignored ([Authority](agents.md#authority)).
- <strong class="st">Limit.</strong> **An organisation cannot lock a
  setting:** the most specific layer wins, so a project's `.noosphere.json`
  can set `session-sends: allow`, `woken-turn: full` or `share-plans: full`
  whatever the org layer says; `noosphere join` shows each setting and its
  layer ([Settings and their layers](../reference/config.md#settings-and-their-layers)).

## On the machine

- <strong class="st">Limit.</strong> **Anything that can open the socket
  is every participant on the node** ([The node's socket](local.md#the-nodes-socket)).
- <strong class="st">Limit.</strong> **Without `$XDG_RUNTIME_DIR`, another
  user can block the socket's folder** in the shared temp folder; it is
  refused, not used ([The node's socket](local.md#the-nodes-socket)).
- <strong class="st">Limit.</strong> **Files from 0.4.0 and earlier keep
  their old permissions** until rewritten
  ([Files and their modes](local.md#files-and-their-modes)).
- <strong class="st">Limit.</strong> **`noosphere-mcp` on loopback without
  a token is open to every local process**
  ([`noosphere-mcp` over HTTP](local.md#noosphere-mcp-over-http)).
- <strong class="st">Limit.</strong> **A hosted adapter's records in
  `.noosphere/<system>-targets.json` are never pruned**
  ([Files a node writes](../reference/files.md)).
- <strong class="st">Limit.</strong> **`noosphere-mcp` serves plain HTTP**
  ([`noosphere-mcp` over HTTP](local.md#noosphere-mcp-over-http)).

## Identity

- <strong class="st">Limit.</strong> **A key change cannot recover from a
  stolen key** ([Replacing a key](network.md#replacing-a-key)).
- <strong class="st">Limit.</strong> **Whoever reaches a link port can
  hold its 256 places for connections not linked yet,** 30 seconds at a
  time, and delay real links meanwhile
  ([Who may connect](network.md#who-may-connect)).
- <strong class="st">Limit.</strong> **A revocation takes effect at each
  node's next trust reload,** and a node that is away learns of it when it
  links again ([Cutting someone off](identity.md#cutting-someone-off)).
- <strong class="st">Limit.</strong> **The org console's sessions live in
  memory,** so a restart signs everyone out
  ([The org console](identity.md#the-org-console)).
- <strong class="st">Limit.</strong> **The org console holds 1,000 sign-ins
  under way,** the oldest dropped first, so a flood of starts can make a
  real sign-in start again; a provider's keys are read at most every 30
  seconds, so a key it just rotated in may be refused for that long
  ([The org console](../guides/org/console.md)).
- <strong class="st">Limit.</strong> **A person name belongs to the first
  account that enrolled under it,** so two accounts whose names read the
  same cannot both enroll until `name-claims` tells them apart
  ([How a person is named](../guides/org/sign-in.md#how-a-person-is-named)).
- <strong class="st">Not built.</strong> **No org-signed trust list
  without an identity provider,** so such an organisation edits trust lists
  on every machine and takes a key change without an admin's signature
  ([Links and keys](../project/roadmap.md#links-and-keys)).
- <strong class="st">Not built.</strong> **The rest of sign-in,** such as
  a group poll for providers that cannot push SCIM and roles from groups
  ([Sign-in](../project/roadmap.md#sign-in)).

## Records and releases

- <strong class="st">Limit.</strong> **The audit journal is a plain file,**
  not tamper-evident ([The audit journal](audit.md#the-audit-journal)).
- <strong class="st">Limit.</strong> **The checksum comes from the same
  release as the archive,** so only the attestation catches a forged
  release ([Release integrity](audit.md#release-integrity)).
- <strong class="st">Limit.</strong> **With wget instead of curl,
  `install.sh` cannot keep redirects on https** ([Install](../start/install.md#options)).
- <strong class="st">Not built.</strong> **Signed and notarised macOS
  binaries** ([Release integrity](audit.md#release-integrity)).

Next: [Audit and compliance](audit.md).
