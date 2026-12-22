# Security review checklist

A checklist for an organisation reviewing a Noosphere rollout. It assumes
the rest of this section; each line links to where the reasoning is. Every
setting named here is listed with its default in
[Security settings](../reference/security-settings.md).

## Settings to check

Settings in the org layer (`noosphere node --org FILE`) are defaults, not
locks: a project's `.noosphere.json` can override them (see
[Known limits](limits.md#agents-and-approval)). Check them in the org layer,
and spot-check projects with `noosphere join`, which prints each setting
and the layer it came from.

- [ ] `participate` is `false` except in projects that chose to join.
  Default `false`.
- [ ] `session-sends` is `ask`. Default `ask`.
  ([Approval of every send](agents.md#approval-of-every-send))
- [ ] `woken-turn` is `report-only`. Default `report-only`.
  ([A woken turn is report-only](agents.md#a-woken-turn-is-report-only))
- [ ] `share-plans` is `on-match`, or `never` for projects whose plans must
  stay home. Default `on-match`.
  ([What leaves your machine](what-leaves.md#only-on-a-match))
- [ ] `may-instruct` is empty. Default empty, and not built.
- [ ] Every headless ambassador on a sensitive project has
  `"send-replies": false`. Default `true`.
  ([The headless ambassador](agents.md#the-headless-ambassador))
- [ ] `--report` on people's nodes is `counts` or `off`. Default `counts`.
- [ ] `--take-key-changes` is what you intend. Default `on`.
- [ ] The gate's `on-unreachable` is `deny` where a factory must fail
  closed. Default `allow`.
- [ ] Every `noosphere-mcp --listen` has `--token-file`, including on
  loopback, and off loopback sits behind TLS or an encrypted network.
  ([Local surfaces](local.md#noosphere-mcp-over-http))
- [ ] Every node's `--listen` address is reachable only from trusted
  networks. ([Who may connect](network.md#who-may-connect))

For an organisation using sign-in:

- [ ] Nodes run with `--trust-source idp` and an `org-ca` holding only your
  organisation's key.
- [ ] `required-group` names a group you manage. Default
  `noosphere-members`; `null` lets anyone the provider signs in enroll.
- [ ] `person-hours` and each service rule's `hours` are as short as your
  people can live with. Defaults 168 and 24.
- [ ] Every service rule pins its claims (repository, branch or
  namespace) and sets `node-prefix`. Default prefix empty.
- [ ] `scim` is set up, so people who leave are revoked at once.
- [ ] The org console's `public-url` is `https`, and `allow` names only the
  people or groups who should see it. Default: nobody.
- [ ] `audit` is not `off`. Default `audit.jsonl`.

## Decisions to make

- [ ] **Trust list or identity provider.** A trust list suits a small team;
  an organisation should use sign-in. ([Identity and access](identity.md))
- [ ] **Who holds the organisation's signing key, and where.** A KMS or a
  hardware key through `signer`, not a file on the org node.
  ([Keys and key custody](keys.md#keeping-the-organisations-signing-key-safe))
- [ ] **Who runs the org node,** since it can read every plan fetched
  through it and every addressed message.
  ([Threat model](threat-model.md#a-relay-that-misbehaves))
- [ ] **Which projects may run a headless ambassador,** knowing a peer
  could try to talk it into quoting files.
- [ ] **Which projects use `share-plans: never`.**
- [ ] **How long to keep the audit journal,** and where it is shipped.
- [ ] **Whether to require build attestations** (`--attestation require`)
  for installs and upgrades. ([Release integrity](audit.md#release-integrity))
- [ ] **Which known limits you accept.** Read [Known limits](limits.md)
  and record the answer.

## On each machine

- [ ] `~/.config/noosphere` is `0700` on any machine more than one person
  uses. ([Files and their modes](local.md#files-and-their-modes))
- [ ] `$XDG_RUNTIME_DIR` is set, or `$NOOSPHERE_SOCKET` points into a
  private folder.
- [ ] The disk is encrypted, since the node key, refresh token and message
  store are on it.
- [ ] Projects were set up with the setup scripts, which write only inside
  the project, and nobody added Noosphere to a user-level harness config.
- [ ] Token files kept in a project are left out of version control.

## On Kubernetes

- [ ] The org node's key is a Secret, and only the people who run the org
  node can read Secrets or `kubectl exec` in its namespace: exec reaches the
  message store and the node's socket.
- [ ] The links port is reachable only from your people's networks, and the
  chart's NetworkPolicy is on.
- [ ] The volume is encrypted at rest; it holds message text.
- [ ] The image is verified before it runs, where your cluster can enforce it.

The rest is in [Run the org node on Kubernetes](../guides/org/kubernetes.md#7-check-before-you-go-wider).

## What to monitor

- [ ] **The audit journal:** `enroll` entries with `"state": "refused"`
  (who tried and why), enrollments of node names you don't expect, every
  `revoke`, and `console` refusals.
- [ ] **Org node health:** nodes linked but not taking part, nodes refused
  and why (`link` entries with `"state": "refused"`), and any `trust` entry
  with `key-conflict`, which means someone else holds a node's key.
- [ ] **What left each machine:** the console's "What left this machine"
  view and `plan-fetched` entries in people's journals.
  ([How to see what left](what-leaves.md#how-to-see-what-left))
- [ ] **Approvals:** `approval` entries with `refused`, which can mean an
  agent tried to send something its person did not want sent.
- [ ] **Certificate expiry and renewal failures,** which show as nodes
  refused after their certificate ran out.
- [ ] **Releases:** every node runs the same release (`noosphere upgrade
  --check`), and new releases are installed with the attestation checked.

Next: back to [Security at a glance](README.md), or on to the
[Guides](../guides/connect/choose.md).
