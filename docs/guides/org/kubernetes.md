# Run the org node on Kubernetes

The org node runs well on a cluster: one pod, one volume, one load balancer.
This page installs it with the Helm chart, or without Helm from one file, and
covers sign-in, the console, upgrades and what to check. It assumes you have
read [Run an org node](../../start/run-org-node.md), which explains what an
org node is and what the trust list holds.

What you get, with the chart's defaults:

- a Deployment of one pod running the image `ghcr.io/sashman/noosphere`
  (static binaries on distroless, as a non-root user, with a read-only root
  filesystem);
- a 1 GiB PersistentVolumeClaim, `noosphere-data`, for what the node keeps:
  the message store, journal, relay log, certificates and audit journal. It is
  kept when the release is uninstalled;
- a `LoadBalancer` Service on port 7477 for links from people's nodes;
- health checks on port 7478, JSON logs on stderr, and a NetworkPolicy.

<strong class="st">Limit.</strong> One org node per mesh: the chart runs one
replica, and running several behind one name is not built. A restart takes
the node away for a few seconds; linked nodes link again on their own and
catch up from its relay log. Upgrades stop the old pod before starting the
new one, and a node locks its state while it runs, so a pod started early
waits for the old one rather than run beside it.

## 1. Make the key and the trust list

Make the org node's key on your machine, not in the cluster, so you have its
line before installing:

```sh
noosphere identity --hub --name org --person platform --key-file ./org/node-key
# 9mA0Fv2kQ+1nI1oQ7yJ0cX4kq0F0q0bV0e7mJbqk1jQ platform org org
```

Put that line and every person's line in a file, `trusted-nodes`, as in
[Collect the trust list](../../start/run-org-node.md#3-collect-the-trust-list).
Then store the key as a Secret:

```sh
kubectl create namespace noosphere
kubectl -n noosphere create secret generic noosphere-org-key --from-file=node-key=./org/node-key
```

Keep `./org/node-key` somewhere safe, or delete it: the Secret is the copy the
node uses. If you leave `key.existingSecret` empty, the node makes a key on its
volume at first start instead; `kubectl exec` then prints its line (step 3).

## 2. Install

With Helm:

```sh
helm install noosphere oci://ghcr.io/sashman/charts/noosphere -n noosphere \
  --set key.existingSecret=noosphere-org-key \
  --set-file trust=./trusted-nodes \
  --set node.advertise=org.example.com:7477
```

Without Helm, each release also carries the chart rendered into one file, for
the namespace `noosphere`, the Secret above and a ConfigMap holding the trust
list:

```sh
kubectl -n noosphere create configmap noosphere-trust --from-file=trusted-nodes=./trusted-nodes
kubectl -n noosphere apply -f https://github.com/sashman/noosphere/releases/latest/download/noosphere-org-node.yaml
```

`node.advertise` is the address people's nodes dial: the load balancer's DNS
name or address. The node shows it in their logs and journals; nobody dials
it from there, so it can be set after the load balancer has an address.

Every setting is a value; the full list, with its defaults, is in the chart's
[values.yaml](https://github.com/sashman/noosphere/blob/main/deploy/helm/noosphere/values.yaml).
The ones most often changed:

| Value | Default | What it does |
|---|---|---|
| `node.name`, `node.person` | `org`, `platform` | The org node's name and person, as trust lists name it. |
| `node.advertise` | none | Where people's nodes reach it, as host:port. |
| `trust` / `trustExistingConfigMap` | none | The trust list, or a ConfigMap holding it under `trusted-nodes`. |
| `trustSource` | `file` | `idp` for certificates from sign-in (step 5). |
| `node.orgSettings` | none | The organisation layer of settings ([Configuration](../../reference/config.md)), as an object. |
| `links.service.type` | `LoadBalancer` | `NodePort` or `ClusterIP` if something else carries the port. |
| `links.service.loadBalancerSourceRanges` | none | The CIDRs that may open links, where the platform supports it. |
| `persistence.size`, `persistence.storageClass` | `1Gi`, the cluster's default | The claim the chart makes. |
| `persistence.existingClaim` | none | A claim you made, such as one restored from a snapshot; the chart then makes none. |
| `persistence.enabled` | `true` | `false` keeps the state in an `emptyDir`, gone with the pod. For trials only. |
| `node.logFormat` | `json` | `text` for people reading `kubectl logs`. |

Links are encrypted TCP (Noise), authenticated by key, not HTTP: give them a
load balancer, not an Ingress. Keep the port off the public internet where
you can, with `loadBalancerSourceRanges`, a private load balancer (your
platform's internal-load-balancer annotation in
`links.service.annotations`) or a VPN.

## 3. Check it

```sh
kubectl -n noosphere exec deploy/noosphere -c node -- noosphere identity
kubectl -n noosphere get service noosphere-links
```

The first prints the line the node runs with; it should match the one you put
in the trust list. Then on a person's machine:

```sh
noosphere node --name laptop --person alice --peer org.example.com:7477
```

and back in the cluster:

```sh
kubectl -n noosphere exec deploy/noosphere -c node -- noosphere participants
kubectl -n noosphere logs deploy/noosphere -c node
```

Every `noosphere` command run with `kubectl exec` talks to the node in that
pod: the image sets `NOOSPHERE_SOCKET` and the other variables the node uses.

## 4. Change the trust list

Change the value and upgrade, or edit the ConfigMap:

```sh
helm upgrade noosphere oci://ghcr.io/sashman/charts/noosphere -n noosphere --reuse-values --set-file trust=./trusted-nodes
```

Kubernetes updates the mounted file within a minute or two, and the node reads
it again every 5 seconds: no restart. A node whose line is gone has its links
closed at once. Key changes the node takes from other nodes
(`noosphere identity --rotate`) are kept on its volume, since the ConfigMap is
read-only.

## 5. Sign-in, SCIM and the console

For an organisation with an identity provider, first read
[Sign-in and enrollment](sign-in.md); the chart takes the same settings.
Make the organisation's signing key with `noosphere cert init`, and store it,
SCIM's token and the console's OIDC client secret as Secrets:

```sh
kubectl -n noosphere create secret generic noosphere-signing --from-file=signing-key=./org/signing-key
kubectl -n noosphere create secret generic noosphere-scim --from-file=token=./scim-token
kubectl -n noosphere create secret generic noosphere-console --from-file=client-secret=./console-secret
```

Then a values file, `org.yaml`:

```yaml
node:
  advertise: org.example.com:7477
key:
  existingSecret: noosphere-org-key
trustSource: idp
orgCa: |
  <the organisation's public key, as noosphere cert init prints it> organisation
enroll:
  enabled: true
  settings:
    issuer: https://login.example.com/realms/acme
    client-id: noosphere
    required-group: noosphere-members
    person-hours: 168
  signingKey:
    existingSecret: noosphere-signing
  scim:
    enabled: true
    tokenSecret: noosphere-scim
console:
  enabled: true
  settings:
    public-url: https://noosphere.example.com
    oidc:
      issuer: https://login.example.com/realms/acme
      client-id: noosphere-console
    allow:
      groups: [noosphere-admins]
  clientSecret:
    existingSecret: noosphere-console
ingress:
  enabled: true
  className: nginx
  host: noosphere.example.com
  tls:
    - secretName: noosphere-tls
      hosts: [noosphere.example.com]
networkPolicy:
  webFromNamespaceLabels:
    kubernetes.io/metadata.name: ingress-nginx
```

```sh
helm upgrade --install noosphere oci://ghcr.io/sashman/charts/noosphere -n noosphere -f org.yaml
```

The chart fills in the paths it owns: the signing key, SCIM's address and
token, and the audit journal on the node's volume. The console runs as a
second container in the node's pod, sharing its socket. The Ingress sends
`/scim/v2` to SCIM and everything else to the console; links still go
through the load balancer.

To keep the signing key out of the cluster, leave `enroll.signingKey` empty
and give a `signer` in `enroll.settings`, as
[Keep the signing key off the org node](signer.md) describes; the command it
names must be in the image, or reached over the network.

Service nodes in the same or another cluster enroll with a projected service
account token, as [Service nodes](service-nodes.md#enroll-on-kubernetes)
describes. The rule's `issuer` is the cluster's service account issuer
(`kubectl get --raw /.well-known/openid-configuration`).

## 6. Upgrade

Upgrading is a new image tag:

```sh
helm upgrade noosphere oci://ghcr.io/sashman/charts/noosphere -n noosphere --reuse-values --version 0.5.1
```

The chart's version is the release's, and its image tag defaults to it, so
moving the chart moves the image. Pin `image.tag` to hold the image back.
The pod restarts on the new image with its volume; linked nodes link again
and catch up. Mixed releases from 0.2 link, so people's nodes need not move
at the same time. `noosphere upgrade` refuses to run in a container, since the
next restart would bring back the image's files.

To remove it, `helm uninstall noosphere -n noosphere`. The claim
`noosphere-data` stays, with the message store and audit journal on it, so
installing again picks up where the node left off; delete the claim
(`kubectl -n noosphere delete pvc noosphere-data`) to remove them too.

## 7. Check before you go wider

- [ ] The key is a Secret (`key.existingSecret`), and only the people who run
  the org node can read Secrets in its namespace.
- [ ] The links port is reachable only from your people's networks
  (`loadBalancerSourceRanges`, an internal load balancer, or a VPN).
- [ ] The NetworkPolicy is on (the default), and
  `networkPolicy.webFromNamespaceLabels` names your ingress controller's
  namespace.
- [ ] `kubectl exec` into the pod is limited to the same people: anyone who
  can exec can read the message store and use the node as any participant on
  it ([Local surfaces](../../security/local.md)).
- [ ] The volume's storage class is encrypted at rest, if your rules ask for it;
  it holds message text.
- [ ] The audit journal is shipped somewhere (`kubectl logs` holds the node's
  log, not the audit journal; read it from the volume or mount a sidecar).
- [ ] The image is verified before it runs, if your cluster enforces it:
  `gh attestation verify oci://ghcr.io/sashman/noosphere:<version> --owner sashman`,
  or `cosign verify` with the release workflow's identity.

Then work through the rest of the
[Security review checklist](../../security/checklist.md).

## Running it by hand

The image runs anywhere containers do. On one server, the Compose file does
it with the same defaults: [Run the org node with Docker
Compose](compose.md). Or by hand:

```sh
docker run -d --name noosphere-org -p 7477:7477 \
  -v noosphere-org:/var/lib/noosphere \
  -v "$PWD/trusted-nodes:/etc/noosphere/trust/trusted-nodes:ro" \
  ghcr.io/sashman/noosphere:latest
docker exec noosphere-org noosphere identity
```

The image's defaults: the key, state and socket in `/var/lib/noosphere` (the
key is made there on first start), the trust list at
`/etc/noosphere/trust/trusted-nodes`, a hub named `org` for the person
`platform` listening on 7477, health checks on 7478, JSON logs. Every one is
a `NOOSPHERE_*` variable, listed with its flag in the
[command-line reference](../../reference/cli.md#noosphere-node).
