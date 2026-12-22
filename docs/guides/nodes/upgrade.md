# Upgrade

`noosphere upgrade` installs a release over the running program, with the
same checks as [the installer](../../start/install.md), then restarts the
node on it.

## See what you run

```sh
noosphere upgrade --check
```

```
this program: noosphere 0.4.0
latest release: 0.4.1
node at /run/user/1000/noosphere/node.sock: noosphere 0.4.0
```

`--check` only looks; it installs nothing. A node older than 0.3.1 does not
say its release and shows as `older`. `noosphere --version` and
`noosphere ping` also print the version.

## Upgrade

```sh
noosphere upgrade                    # the latest release
noosphere upgrade --version 0.4.1    # a given one
```

It downloads the release for this machine, checks it against the
release's `SHA256SUMS` and, when `gh` is signed in, its build provenance
(`--attestation require` insists on it; `skip` leaves it out, and the
checksum is always checked). It then puts `noosphere` and
`noosphere-mcp` next to the running program (`--bin-dir` for elsewhere), each
renamed into place so nothing running is disturbed, and the setup scripts in
`~/.local/share/noosphere` (`--share-dir` for elsewhere).

A build newer than the latest release (one you built from source) is left
alone unless you name a `--version`.

Then it asks the node on this socket to restart: the node closes its links
and starts again from the new file, with the same arguments and process
id, and its participants, links and what it holds come back from disk. It
says `Restarted the node at …: 0.4.0 -> 0.4.1`. Because the process id stays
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

## Which versions link

Mixed versions link as long as every node runs 0.2 or newer, so an
organisation can upgrade one machine at a time. A node older than 0.2 that
tries to link is refused and told to upgrade; the node it tried logs
`an older node tried to link; it needs noosphere 0.2 or newer`.

## Options

| Option | Default |
|---|---|
| `--version` | the latest release |
| `--attestation` | `auto`: checked when `gh` is signed in; `require` or `skip` |
| `--restart` | `node`: restart the node on this socket; `none` leaves it running |
| `--bin-dir` | the folder this program is in |
| `--share-dir` | `$XDG_DATA_HOME/noosphere` (`~/.local/share/noosphere`) |
| `--from` | `https://github.com/sashman/noosphere/releases` |
| `--check` | only say what is installed, what is latest and what the node runs |
