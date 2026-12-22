# Run the org node with Docker Compose

For one server with Docker and no cluster, the org node runs from one
Compose file: one container, one volume, the links port published. This
page covers only what is particular to Compose; what an org node is, what
its trust list holds and how people link to it are in
[Run an org node](../../start/run-org-node.md). For a cluster, see
[Run the org node on Kubernetes](kubernetes.md).

What you get, with the file's defaults:

- the image `ghcr.io/sashman/noosphere` at the release's version
  ([what it is](../../project/releases.md#what-a-release-holds)), with a
  read-only root filesystem, no capabilities and `no-new-privileges`;
- a Docker volume, `noosphere_state`, for the node's key and what it keeps:
  the message store, journal, relay log, certificates and audit journal.
  `docker compose down` keeps it;
- the links port, 7477, published on every address, a health check (the
  image's own `noosphere ping`), and a restart after a crash or a reboot.

It needs Docker Compose 2.24 or later.

<strong class="st">Limit.</strong> One org node per mesh, as
[on Kubernetes](kubernetes.md). A restart or an upgrade takes the node away
for a few seconds; linked nodes link again on their own and catch up from
its relay log.

## 1. Make the folder

```sh
mkdir -p noosphere-org/trust noosphere-org/config noosphere-org/secrets && cd noosphere-org
curl -fsSL -o compose.yaml https://github.com/sashman/noosphere/releases/latest/download/noosphere-compose.yaml
touch trust/trusted-nodes
chmod 755 trust && chmod 644 trust/trusted-nodes
```

The node runs as user 65532, so it must be able to read the trust list. The
list holds public keys only.

Settings go in a `.env` file beside `compose.yaml`. Every one is optional;
the one most often set is where people's nodes reach this one:

```sh
cat > .env <<'EOF'
NOOSPHERE_ADVERTISE=org.example.com:7477
EOF
```

| Variable | Default | What it does |
|---|---|---|
| `NOOSPHERE_TAG` | the release's version | The image's tag. Upgrading is changing it. |
| `NOOSPHERE_IMAGE` | `ghcr.io/sashman/noosphere` | The image, such as a mirror of it. |
| `NOOSPHERE_LINKS_PORT` | `7477` | Where links are published: a port, or `address:port` to publish on one address only, such as a VPN's. |
| `NOOSPHERE_NAME`, `NOOSPHERE_PERSON` | `org`, `platform` | The org node's name and person, as trust lists name it. |
| `NOOSPHERE_LOG_FORMAT` | `text` | `json` for a log collector. The file defaults to `text`, unlike the image and the chart, because on one server people read `docker compose logs`. |
| `NOOSPHERE_CONSOLE_PORT` | `127.0.0.1:7720` | Where the console is published (step 5). |

Any other `NOOSPHERE_*` variable in `.env` reaches the node as it is:
`NOOSPHERE_PEERS`, `NOOSPHERE_HOLD_HOURS`, `NOOSPHERE_JOURNAL_DAYS` and the
rest, each listed with its flag in the
[command-line reference](../../reference/cli.md#noosphere-node). For the
organisation layer of settings ([Configuration](../../reference/config.md)),
put them in `config/org.json` and set
`NOOSPHERE_ORG=/etc/noosphere/config/org.json`.

## 2. Make the key and the trust list

Make the org node's key on its volume, before the node first starts, so you
have its line for the trust list. The key never leaves the volume:

```sh
docker compose run --rm node identity
# 9mA0Fv2kQ+1nI1oQ7yJ0cX4kq0F0q0bV0e7mJbqk1jQ platform org org
```

Put that line and every person's line in `trust/trusted-nodes`
([Collect the trust list](../../start/run-org-node.md#3-collect-the-trust-list)).
Back the volume up (step 6) to keep the key.

To bring a key made elsewhere instead, put it in `secrets/node-key`, readable
by the node's user (`sudo chown 65532 secrets/node-key && chmod 400
secrets/node-key`), and set `NOOSPHERE_KEY_FILE=/etc/noosphere/secrets/node-key`.

## 3. Start it and check it

```sh
docker compose up -d --wait
docker compose exec node noosphere identity
```

The second prints the line the node runs with; it should match the one in
the trust list. Then link a person's node, as in
[Link the first person](../../start/run-org-node.md#5-link-the-first-person),
and back on the server:

```sh
docker compose exec node noosphere participants
docker compose logs node
```

Every `noosphere` command run with `docker compose exec` talks to the node in
the container.

Links are encrypted TCP, not HTTP ([Pick an address](../../start/run-org-node.md#1-pick-an-address)):
publish the port directly rather than through an HTTP proxy. Keep it to your
people's networks with a firewall, or by publishing it on a VPN address only
(`NOOSPHERE_LINKS_PORT=100.64.0.1:7477`).

## 4. Change the trust list

Edit `trust/trusted-nodes`; the node takes it as on any server
([Collect the trust list](../../start/run-org-node.md#3-collect-the-trust-list)),
with no restart. The file's folder is mounted rather than the file, so an
editor that saves a new file in place of the old one is seen too. Keep the
new file readable by the node (`chmod 644`).

## 5. Sign-in, SCIM and the console

What sign-in is, and each setting, is in [Sign-in and enrollment](sign-in.md).
Here, make the signing key with
`noosphere cert init`, put it and SCIM's token in `secrets/`, readable by the
node's user:

```sh
cp ./org/signing-key secrets/signing-key
printf '%s' "$SCIM_TOKEN" > secrets/scim-token
sudo chown 65532 secrets/* && sudo chmod 400 secrets/*
```

Write `config/enroll.json` with the paths inside the container, and the
organisation's public key in `config/org-ca`:

```json
{
  "issuer": "https://login.example.com/realms/acme",
  "client-id": "noosphere",
  "required-group": "noosphere-members",
  "person-hours": 168,
  "signing-key": "/etc/noosphere/secrets/signing-key",
  "scim": {
    "listen": "0.0.0.0:7721",
    "token-file": "/etc/noosphere/secrets/scim-token"
  }
}
```

and add to `.env`:

```sh
NOOSPHERE_ENROLL=/etc/noosphere/config/enroll.json
NOOSPHERE_TRUST_SOURCE=idp
NOOSPHERE_ORG_CA=/etc/noosphere/config/org-ca
```

SCIM's port is not published by the file; publish it to your TLS proxy with
a `compose.override.yaml`:

```yaml
services:
  node:
    ports:
      - 127.0.0.1:7721:7721
```

The console runs as a second service, `console`, beside the node and on its
volume, so it reaches the node's socket. Write `config/console.json` as
[The org console](console.md) describes, with two values particular to the
container: `"listen": "0.0.0.0:7720"`, so it listens inside the container,
and `"audit": "/var/lib/noosphere/audit.jsonl"`, so its audit entries go on
the volume beside the node's. The container has no log rotator, so set
`"audit-split": "monthly"` in both `console.json` and `enroll.json` to get a
file a month (see [The audit journal](../../security/audit.md)).

Put the OIDC client's secret, if the provider gave one, in `.env` as
`NOOSPHERE_CONSOLE_CLIENT_SECRET`, and keep `.env` readable by you alone
(`chmod 600 .env`). Then:

```sh
chmod 644 config/*
docker compose --profile console up -d --wait
```

The console is published on `127.0.0.1:7720`: put your TLS proxy in front of
it, at `public-url`.

## 6. Upgrade, back up and remove

Upgrading is a new image tag: set it in `.env`, such as
`NOOSPHERE_TAG=0.7.0`, then

```sh
docker compose pull && docker compose up -d --wait
```

Or download the new release's `noosphere-compose.yaml` over `compose.yaml`,
whose default tag is that release.

Compose stops the old container before starting the new one on the same
volume. People's nodes need not move at the same time
([Which versions link](../nodes/upgrade.md#which-versions-link)), and
`noosphere upgrade` is not for containers
([In a container](../nodes/upgrade.md#in-a-container)).

To back up the volume, with the node stopped so its files are whole:

```sh
docker compose stop node
docker run --rm -v noosphere_state:/state:ro -v "$PWD":/backup busybox tar czf /backup/noosphere-state.tgz -C /state .
docker compose start node
```

The archive holds the node's key and message text: keep it as you would the
key.

`docker compose down` removes the container and keeps the volume, so `up`
picks up where the node left off. `docker compose down -v` removes the volume
too, with the key.

## 7. Check before you go wider

- [ ] The links port is reachable only from your people's networks (a
  firewall, or `NOOSPHERE_LINKS_PORT` on a VPN address).
- [ ] Only the people who run the org node can use Docker on the server:
  anyone who can `docker exec` or mount the volume can read the message store
  and use the node as any participant on it
  ([Local surfaces](../../security/local.md)).
- [ ] `secrets/` and `.env` are readable by the node's user and you alone,
  and out of any repository.
- [ ] The volume and its backups are on encrypted disks, if your rules ask for
  it; they hold message text and the key.
- [ ] The audit journal is shipped somewhere (`docker compose logs` holds the
  node's log, not the audit journal, which is on the volume).
- [ ] The image is verified before it runs, if your rules ask for it:
  `gh attestation verify oci://ghcr.io/sashman/noosphere:<version> --owner sashman`.

Then work through the rest of the
[Security review checklist](../../security/checklist.md).

## Without Compose

The image runs anywhere containers do. With plain Docker:

```sh
docker run -d --name noosphere-org -p 7477:7477 \
  -v noosphere-org:/var/lib/noosphere \
  -v "$PWD/trust:/etc/noosphere/trust:ro" \
  ghcr.io/sashman/noosphere:latest
docker exec noosphere-org noosphere identity
```

The image's defaults: the key, state and socket in `/var/lib/noosphere` (the
key is made there when the node first starts), the trust list at
`/etc/noosphere/trust/trusted-nodes`, a hub named `org` for the person
`platform` listening on 7477, health checks on 7478, and JSON logs for a log
collector. Every one is a `NOOSPHERE_*` variable, listed with its flag in the
[command-line reference](../../reference/cli.md#noosphere-node).
