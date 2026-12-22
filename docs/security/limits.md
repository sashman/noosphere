# Known limits

This page lists, in one place, what Noosphere 0.4.0 does not protect. Each
item is marked <strong class="st">Limit.</strong> when it is how the design
works today, or <strong class="st">Not built.</strong> when a fix is
designed or planned and not yet written. The design record keeps the same
list under "Gaps" and "Not built yet"
([DESIGN.md](https://github.com/sashman/noosphere/blob/main/DESIGN.md));
the plan for them is in [Not built yet and open questions](../project/roadmap.md).

## Plans and messages

- <strong class="st">Not built.</strong> **A plan fetched through an org
  node is readable there.** Links are encrypted hop by hop, not end to end.
  Encrypting a fetched plan for the node that asked is planned. Until then,
  `"share-plans": "never"` keeps a plan off the network entirely.
- <strong class="st">Limit.</strong> **The sender cannot check that the
  asker matched.** Any linked node can fetch any on-match plan by its id;
  your node does not see the asker's relevance check. Every fetch is in
  your journal (`plan-fetched`) and on the console.
- <strong class="st">Not built.</strong> **Every mesh-wide message reaches
  every node.** Each node runs its own relevance check, so a message's
  summary, repo, paths and topics reach nodes where nobody matched. Routing
  by topic at the org node is planned.
- <strong class="st">Not built.</strong> **Intents do not expire for their
  receivers.** An intent stays in a receiver's store until it is pruned or
  withdrawn, however old the work is.
- <strong class="st">Limit.</strong> **Addressed messages are readable at
  the org node.** Findings, receipts and replies cross the org node on
  their way to the one they are for.

## Agents and approval

- <strong class="st">Limit.</strong> **An ambassador could be talked into
  quoting files it can read.** What `.noosphereignore`, `read-ignore` and the
  built-in list hide it cannot read at all. For what they show, its rules, a
  1,000-character cap, replying only to the sender and copying every reply
  to its person make that harder and visible, not impossible
  ([Agents and untrusted text](agents.md#the-headless-ambassador)).
- <strong class="st">Limit.</strong> **The read rules cover only the runs
  Noosphere starts:** the headless ambassador and a hosted factory's judge.
  A person's session and an OpenRig ambassador seat read with their own
  tools.
- <strong class="st">Limit.</strong> **The woken-turn guard fails open.**
  It is a hook; if it is removed or cannot run, the harness goes ahead.
- <strong class="st">Limit.</strong> **opencode's approval is its own
  permission prompt,** which a person can set to approve by itself. The
  guard refuses sends in a woken opencode turn to make up for it.
- <strong class="st">Limit.</strong> **OpenRig approval is audited, not
  enforced.** The question goes to the rig's human seat as a work item, and
  a seat could answer as the human.
- <strong class="st">Limit.</strong> **An A2A caller answers its own
  approval.** The factory behind the A2A endpoint decides who says yes.
- <strong class="st">Limit.</strong> **The gate allows when the node
  cannot be reached** (`"on-unreachable": "allow"`), keeping the mesh
  advisory. Set it to `deny` to fail closed.
- <strong class="st">Not built.</strong> **Authority.** `may-instruct` is
  accepted and ignored: no peer can instruct a participant, and none can
  be granted the right.
- <strong class="st">Limit.</strong> **An organisation cannot lock a
  setting.** The most specific layer wins, so a project's
  `.noosphere.json` can set `session-sends: allow`, `woken-turn: full` or
  `share-plans: full` whatever the org layer says. `noosphere join` shows
  each setting and the layer it came from.

## On the machine

- <strong class="st">Limit.</strong> **Anything that can open the socket
  is every participant on the node.** The socket is `0600`; there is no
  check beyond that.
- <strong class="st">Limit.</strong> **Files from 0.4.0 and earlier keep their
  old permissions.** Noosphere now writes every file `0600` and every folder
  `0700`, and makes the message store and journal private when the node
  opens them; other files an older release wrote, and the folder
  `~/.config/noosphere` it made, keep your default permissions until they
  are rewritten ([Local surfaces](local.md#files-and-their-modes)).
- <strong class="st">Limit.</strong> **Without `$XDG_RUNTIME_DIR`, the
  socket and hook state go in the shared temp folder,** where another user
  could create the folder first.
- <strong class="st">Limit.</strong> **`noosphere-mcp` on loopback without
  a token is open to every local process.** Every route checks the `Host`
  header, so a web page cannot reach it through DNS rebinding, but any
  program running as any user on the machine can. Use `--token-file` on a
  shared machine.
- <strong class="st">Limit.</strong> **`noosphere-mcp` serves plain
  HTTP.** Off loopback, run it on an encrypted network or behind a TLS
  proxy.

## Identity

- <strong class="st">Limit.</strong> **A key change cannot recover from a
  stolen key.** The thief can sign a change too; take the key off every
  trust list or revoke its certificate.
- <strong class="st">Not built.</strong> **No org-signed trust list without
  an identity provider.** An organisation that has no provider edits trust
  lists on every machine, and a self-vouched key change is taken without
  an admin's signature.
- <strong class="st">Not built.</strong> **The rest of sign-in:** a group
  poll for providers that cannot push SCIM, roles from groups, approvals
  for a service node routed to its team, and trusting another
  organisation's signing key.
- <strong class="st">Limit.</strong> **A revocation takes effect at each
  node's next trust reload,** every five seconds by default; a node that is
  away learns of it when it links again.
- <strong class="st">Limit.</strong> **The org console's sessions live in
  memory,** so a sign-out is immediate but a restart signs everyone out.

## Records and releases

- <strong class="st">Limit.</strong> **The audit journal is a plain file.**
  It is append-only in use, not tamper-evident: whoever controls the org
  node can rewrite it. Ship it off the machine as it is written
  ([Audit and compliance](audit.md)).
- <strong class="st">Limit.</strong> **The checksum comes from the same
  release as the archive.** It catches a broken download, not a forged
  release. The build-provenance check does that, and by default it runs
  only when `gh` is installed and signed in; use `--attestation require`.
- <strong class="st">Not built.</strong> **Signed and notarised macOS
  binaries,** and tests of the cluster layout on Kubernetes.

Next: [Audit and compliance](audit.md).
