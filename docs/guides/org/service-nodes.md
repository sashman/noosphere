# Service nodes

A service node is a node with no person behind it: a CI runner, a cloud
agent, a factory on a server. It has no one to sign in, so its platform's own
workload token enrolls it, under a rule in the org node's
[enrollment settings](sign-in.md#3-run-the-org-node-with-enrollment). A team
owns each one.

## Write a rule

Add a rule per team and platform under `services`:

```json
{
  "issuer": "https://login.example.com/realms/acme",
  "client-id": "noosphere",
  "signing-key": "signing-key",
  "services": [
    {
      "issuer": "https://token.actions.githubusercontent.com",
      "audience": "noosphere",
      "claims": { "repository": "acme/payments", "ref": "refs/heads/main" },
      "team": "payments",
      "node-prefix": "ci-",
      "hours": 24
    }
  ]
}
```

- **`issuer`** is the platform's token issuer. Workload issuers for common
  platforms are in [Identity providers](../../reference/providers.md#workload-issuers-for-service-nodes).
- **`audience`** is what the token must be issued for; `noosphere` by
  default, and what `enroll --audience` asks for by default.
- **`claims`** must all match. A value ending in `*` matches by prefix
  (`refs/heads/*`). A name starting with `/` is a JSON pointer
  (`/kubernetes.io/namespace`). A rule must name at least one claim, or it would
  take any token from that issuer.
- **`team`** owns the node, as a group at the identity provider. Its
  participants read as `team:payments/ci-runner/…`, so they can never pass
  for a person.
- **`node-prefix`** keeps a service from taking a person's node name: the
  node's name must start with it.
- **`hours`** is how long its certificate lasts, 24 by default.
- **`jwks-uri`** is where the issuer publishes its keys, if its discovery
  document cannot be read anonymously.

## Enroll from GitHub Actions

The job needs `permissions: id-token: write`. Then:

```sh
noosphere enroll --org org.example.com:7477 --workload github-actions --name ci-payments
noosphere node --name ci-payments --peer org.example.com:7477 --trust-source idp &
```

`--workload github-actions` asks the job's OIDC token service for a token
with audience `noosphere` (`--audience` for another). The organisation's
public key must be in `org-ca`, as on any node.

## Enroll on Kubernetes

Project a service account token with audience `noosphere` into the pod and
pass it with `--token-file`:

```sh
noosphere enroll --org org.example.com:7477 --token-file /var/run/secrets/noosphere/token --name ci-runner
```

If the cluster's discovery document cannot be read anonymously, give the rule
a `jwks-uri`. A hosted integration must share the node's socket folder; see
[Servers and clusters](../nodes/linking.md#servers-and-clusters).

## Renewal

The node renews its certificate two thirds of the way through its life, the
way it enrolled: a node enrolled with `--token-file` reads the file again (a
projected Kubernetes token is kept fresh by the cluster), and a GitHub Actions
node asks the job for a new token. See [Renewal](sign-in.md#renewal).

## Cutting a team off

Revoke `team:<team>` with `noosphere cert revoke --subject team:payments`, or
empty or delete the team's group at the provider with SCIM turned on. See
[Revoke access](revoke.md).

<strong class="st">Not built.</strong> Approvals for a service node routed to
its owning team, service nodes drafting replies by default, and a fallback for
a service with no workload identity. See
[Not built yet and open questions](../../project/roadmap.md).
