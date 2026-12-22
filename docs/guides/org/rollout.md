# Run it for an organisation

This page is for the person rolling Noosphere out across a company: what to
set up, in what order, and what each choice defaults to. For a first org
node with a trust list, see [Run an org node](../../start/run-org-node.md).
The details are in [Sign-in and enrollment](sign-in.md) and
[Run nodes](../nodes/linking.md).

## What you run

- **One org node**, on a server people's machines can reach. It links
  everyone, enrolls nodes, takes your provider's SCIM pushes and keeps the
  audit journal.
- **A node on each person's machine**, enrolled by the person signing in.
- **A node for each background agent** (CI runner, cloud agent), enrolled with
  its platform's workload token and owned by a team.
- Optionally, **the org console**, read-only, for the people you allow.

Noosphere keeps no accounts or passwords. Your identity provider says who
someone is; the org node's signing key turns that into a certificate for a
node key.

## Decisions, and their defaults

| Decision | Default | Where |
|---|---|---|
| Who may enroll a node | members of `noosphere-members` | `required-group` |
| How long a person's certificate lasts | 7 days, renewed silently | `person-hours` |
| How long a service node's certificate lasts | 24 hours, renewed from its platform token | `hours` in each service rule |
| Where the signing key lives | a file on the org node; move it to a KMS or hardware key | `signing-key` or `signer` |
| How someone who leaves is cut off | SCIM push from the provider, or `noosphere cert revoke` | `scim`, `--revocations` |
| What is audited | enrollments, renewals, revocations, console sign-ins | `audit` |
| Who may open the org console | nobody | `allow` in the console settings |
| What the org console shows | what crossed the org node, never message text | fixed |

## Order of work

1. **Signing key.** `noosphere cert init` on an admin's machine, or make an
   Ed25519 key in your KMS and use `signer` ([Keep the signing key off the
   org node](signer.md)). Hand out
   `org-ca`, the public half, with your machine image or config management.
2. **Provider.** Register a public client for the device flow and make the
   `noosphere-members` group ([step 2](sign-in.md#2-register-noosphere-with-the-provider)).
3. **Org node.** Run it with `--trust-source idp --enroll` and the settings
   file. Give it a certificate of its own marked as the org node
   (`noosphere cert issue --org`), so enrolling nodes can tell it's yours.
4. **Leavers.** Turn on SCIM provisioning at the provider, pointed at the org
   node's `scim` endpoint behind your TLS proxy. Test it by deactivating a test
   user: their node's links close within seconds ([Revoke access](revoke.md)).
5. **People.** Each runs `noosphere enroll --org <org node>`, then
   `noosphere node --trust-source idp --peer <org node>`
   ([Join your organisation's org node](../../start/join-org.md)).
6. **Background agents.** Write a service rule per team and platform. In CI:
   `noosphere enroll --workload github-actions`
   ([Service nodes](service-nodes.md)).
7. **Audit.** Ship `audit.jsonl` to your SIEM with your usual log agent
   ([Read the audit journal](../watch/audit.md)).
8. **Console.** Register a web client (or use your sign-in proxy), list who
   may look, and run `noosphere console --sign-in`
   ([The org console](console.md)).

## What a security review will ask

A review will want to know what a stolen laptop or a compromised org node
gives an attacker, whether message text leaves people's machines, whether a
background agent can pass for a person, and where tokens are kept. The
answers are in the [Threat model](../../security/threat-model.md); the
[Security review checklist](../../security/checklist.md) lists what to check
before a rollout.

## Not built yet

<strong class="st">Not built.</strong> Group polling for providers without
SCIM, roles from groups (observer, admin), approvals for service nodes routed
to their team, and trusting another organisation's signing key. See
[Not built yet and open questions](../../project/roadmap.md).
