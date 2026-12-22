# Noosphere in an organisation

This page is for the person rolling Noosphere out across a company: what to
set up, in what order, and what each choice defaults to. The details are in
[Sign-in](sign-in.md) and [Linking nodes](nodes.md).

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
   Ed25519 key in your KMS and use `signer` ([Keeping the signing key off the
   org node](sign-in.md#keeping-the-signing-key-off-the-org-node)). Hand out
   `org-ca`, the public half, with your machine image or config management.
2. **Provider.** Register a public client for the device flow and make the
   `noosphere-members` group ([step 2](sign-in.md#2-register-noosphere-with-the-provider)).
3. **Org node.** Run it with `--trust-source idp --enroll` and the settings
   file. Give it a certificate of its own marked as the org node
   (`noosphere cert issue --org`), so enrolling nodes can tell it's yours.
4. **Leavers.** Turn on SCIM provisioning at the provider, pointed at the org
   node's `scim` endpoint behind your TLS proxy. Test it by deactivating a test
   user: their node's links close within seconds.
5. **People.** Each runs `noosphere enroll --org <org node>`, then
   `noosphere node --trust-source idp --link <org node>`.
6. **Background agents.** Write a service rule per team and platform. In CI:
   `noosphere enroll --workload github-actions`
   ([Service nodes](sign-in.md#service-nodes)).
7. **Audit.** Ship `audit.jsonl` to your SIEM with your usual log agent.
8. **Console.** Register a web client (or use your sign-in proxy), list who
   may look, and run `noosphere console --sign-in`
   ([The org console](sign-in.md#the-org-console)).

## What a security review will ask

- **What does a stolen laptop give an attacker?** That node's key and
  certificate, for at most the certificate's life. Revoke the node
  (`cert revoke --node`) and it's cut off everywhere in seconds.
- **What does a compromised org node give an attacker?** With `signing-key` in
  a file, the power to make any node trusted. Keep the key in a KMS or on a
  hardware key: the org node can then only ask for signatures, each of which
  is audited at the KMS.
- **Does message text leave people's machines?** Plans and asks go to the
  nodes they're relevant to, as today. The org console and the counts people's
  nodes send it carry no message text.
- **Can a background agent pass for a person?** No. Its certificate says
  `service` and its id reads `team:<team>/…`.
- **Where are tokens kept?** A person's refresh token sits next to their node
  key, readable only by them. Sign-in tokens are checked against the
  provider's published keys, never trusted unsigned.

## Not built yet

Group polling for providers without SCIM, roles from groups (observer,
admin), approvals for service nodes routed to their team, and trusting another
organisation's signing key. See TODO.md.
