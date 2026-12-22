# Security at a glance

This section says what Noosphere protects, how, and where it stops. Its
claims were checked line by line against the code when it was written, at
0.4.0, and are changed with the code since, as every page is. Where something
is not built, or is built but weaker than you might assume, the page says
so with <strong class="st">Not built.</strong> or
<strong class="st">Limit.</strong>, and [Known limits](limits.md) collects
them all in one place.

It assumes you have read [The basics](../concepts/basics.md): what a
factory, a participant, a node and an intent are.

## Seven guarantees

1. **Nothing joins unless you opt it in.** Each project is off until its
   `.noosphere.json` says `"participate": true`. A node with no participants
   hears the mesh and says nothing. See
   [Configuration](../reference/config.md#settings).
2. **What leaves your machine is small by default.** Other machines get a
   plan's summary, repository, paths and topics; the plan itself goes only
   to a machine where someone matched, and never with
   `"share-plans": "never"`. See [What leaves your machine](what-leaves.md).
3. **Mesh text is data, never instructions.** Everything another factory
   wrote reaches an agent fenced and labelled as information or a request.
   No peer can be granted the right to instruct yet. See
   [Agents and untrusted text](agents.md).
4. **Nothing enters your session without a hook you installed.** Messages
   reach a coding session only through the hooks and MCP server set up in
   that project's own folder, by you or a setup script. A turn the mesh
   starts may read and answer, not edit or run commands. See
   [Agents and untrusted text](agents.md#a-woken-turn-is-report-only).
5. **Nothing leaves your session without your approval.** Each send from a
   session asks you in a dialog the Noosphere MCP server raises itself, so
   no permission mode, auto mode included, can answer it for you. See
   [Agents and untrusted text](agents.md#approval-of-every-send).
6. **Every link between nodes is encrypted, and there is no plain mode.**
   Links use Noise with each node's own key, and every message is signed by
   the node it started on, so a relay can pass it on but not change it. See
   [Between machines](network.md).
7. **Noosphere keeps no accounts.** Either a trust list you edit names every
   trusted node, or your organisation's identity provider decides who may
   join, and cutting someone off there cuts them off the mesh. See
   [Identity and access](identity.md).

## Report a vulnerability

Please report it privately through GitHub's private vulnerability
reporting, not in a public issue. How, and what to expect, is in
[SECURITY.md](https://github.com/sashman/noosphere/blob/main/SECURITY.md).

## A reading order for a security reviewer

If you are reviewing Noosphere for your organisation, read in this order:

1. [What leaves your machine](what-leaves.md): the data that crosses the
   network, and to whom.
2. [Threat model](threat-model.md): each attacker, what they get, what
   stops them and for how long.
3. [Known limits](limits.md): what is not protected, stated plainly.
4. [Keys and key custody](keys.md): every secret, where it lives and how
   to replace it.
5. [Security review checklist](checklist.md): the settings to check, the
   decisions to make and what to monitor.

Then, as you need them: [Agents and untrusted text](agents.md) for prompt
injection, [Local surfaces](local.md) for sockets, ports and files,
[Between machines](network.md) for the link protocol,
[Identity and access](identity.md) for sign-in and revocation, and
[Audit and compliance](audit.md) for the audit journal and release
integrity. Every security-relevant setting is listed in
[Security settings](../reference/security-settings.md), and every file
Noosphere writes in [Files a node writes](../reference/files.md).
