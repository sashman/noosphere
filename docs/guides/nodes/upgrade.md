# Upgrade

`noosphere upgrade` installs a release over the running program, with the
same checks as [the installer](../../start/install.md), then restarts the
node on it.

## See what you run

```sh
noosphere upgrade --check
```

```
this program: noosphere 0.6.0
latest release: 0.6.1
node at /run/user/1000/noosphere/node.sock: noosphere 0.6.0
```

`--check` only looks; it installs nothing. A node older than 0.3.1 does not
say its release and shows as `older`. `noosphere --version` and
`noosphere ping` also print the version.

## Upgrade

```sh
noosphere upgrade                    # the latest release
noosphere upgrade --version 0.6.1    # a given one
```

It downloads the release for this machine, checks it against the
release's `SHA256SUMS` and, when `gh` is signed in, its build provenance
(`--attestation require` insists on it; `skip` leaves it out, and the
checksum is always checked). It then puts `noosphere` and
`noosphere-mcp` next to the running program (`--bin-dir` for elsewhere), each
renamed into place so nothing running is disturbed, and the setup scripts in
`~/.local/share/noosphere` (`--share-dir` for elsewhere), replacing the
`integrations` folder there only if a Noosphere install wrote it. As with
`install.sh`, `--from` must be https, or http on this machine, and
redirects never leave https.

A build newer than the latest release (one you built from source) is left
alone unless you name a `--version`.

Then it asks the node on this socket to restart: the node closes its links
and starts again from the new file, with the same arguments and process
id, and its participants, links and what it holds come back from disk. It
says `Restarted the node at …: 0.6.0 -> 0.6.1`. Because the process id stays
the same, this works under systemd or launchd too.

`--restart none` leaves the node running; it says the node still runs the
old version until you restart it. `--socket` picks another node, such as an
org node on its own socket.

A node older than 0.3.1 cannot restart itself: stop it and start it again.

## Other processes

On Linux, `upgrade` names the other Noosphere processes still on the old
file (a second node, a console, an adapter, an MCP server) under `Still
running the old version; restart these when convenient:`, with each process
id. Claude Code and Codex start a new MCP server with each session, so a new
session picks up the new one.

<strong class="st">Limit.</strong> Naming processes still on the old file
works on Linux only, where a replaced file shows as deleted. Consoles and
adapters are not restarted for you.

## Which versions link

Mixed versions link as long as every node runs 0.2 or newer, so an
organisation can upgrade one machine at a time. A node older than 0.2 that
tries to link is refused and told to upgrade; the node it tried logs
`an older node tried to link; it needs noosphere 0.2 or newer`.

## In a container

In a container (Docker, Podman, Kubernetes), `noosphere upgrade` refuses to
run: the next start from the image would bring back the image's files.
Change the image's tag instead, as
[Docker Compose](../org/compose.md#6-upgrade-back-up-and-remove) and
[Kubernetes](../org/kubernetes.md#6-upgrade) describe. `--check` still
works there, and `--in-container` upgrades the files anyway, until the
container next starts.

## Options

Every option, with its default, is in the
[command-line reference](../../reference/cli.md#noosphere-upgrade).
`--version` picks a release other than the latest.
