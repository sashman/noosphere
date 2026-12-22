# Install

This puts two programs on your machine: `noosphere`, which runs the node and
every command, and `noosphere-mcp`, the MCP server coding sessions talk to.
It also installs the setup scripts that wire a project into Claude Code, Codex
or opencode.

## Install a release

On Linux (x86_64 or arm64; static builds that run on any distribution) or
macOS (Apple silicon or Intel):

```sh
curl -fsSL https://github.com/sashman/noosphere/releases/latest/download/install.sh | sh
```

You should see:

```
Downloading noosphere-x86_64-unknown-linux-musl.tar.gz (latest)
Checksum OK
Build provenance OK (built by sashman/noosphere's release workflow)
Installed noosphere 0.6.0 to /home/alice/.local/bin
Setup scripts: /home/alice/.local/share/noosphere/integrations
```

The script writes only to two folders: the programs go in `~/.local/bin`, the
setup scripts in `~/.local/share/noosphere/integrations`. If `~/.local/bin`
is not on your `PATH`, the last line tells you how to add it.

## What the script checks

- **The checksum, always.** It downloads the release's `SHA256SUMS` and
  refuses to install an archive that does not match.
- **Where it was built, when it can.** When the GitHub CLI `gh` is installed
  and signed in, it runs `gh attestation verify`, which proves the archive
  was built by this repository's release workflow. Without `gh`, it says
  `Skipped the build-provenance check (needs gh, signed in); the checksum
  still matched`.

## Options

Pass options after `sh -s --`, or download `install.sh` and run
`sh install.sh --help`. Each option also has an environment variable.

| Option | Variable | Default |
|---|---|---|
| `--version V` | `NOOSPHERE_VERSION` | the latest release |
| `--bin-dir DIR` | `NOOSPHERE_BIN_DIR` | `~/.local/bin` |
| `--share-dir DIR` | `NOOSPHERE_SHARE_DIR` | `$XDG_DATA_HOME/noosphere` (`~/.local/share/noosphere`) |
| `--attestation MODE` | `NOOSPHERE_ATTESTATION` | `auto`; `require` refuses to install without the provenance check, `skip` never runs it |
| `--from URL` | `NOOSPHERE_RELEASES_URL` | the GitHub releases page; must be https, or http on this machine (`localhost`, a 127.x.y.z address, `[::1]`; not a name such as `127.example.com`) |
| `--insecure` | none | allows `--from` over plain http to another machine, where the archive and its checksum could both be replaced on the way |

With curl, downloads and their redirects stay on https; with wget (used
when there is no curl) only the first address is checked.

`--share-dir` gets an `integrations` folder of setup scripts, replaced on
each install. An `integrations` folder already there that the installer
did not write is left alone, and the install stops: choose another
`--share-dir`.

For example, a pinned version into `/usr/local/bin`, insisting on provenance:

```sh
curl -fsSL https://github.com/sashman/noosphere/releases/latest/download/install.sh \
  | sh -s -- --version 0.6.0 --bin-dir /usr/local/bin --attestation require
```

## Check it worked

```sh
noosphere --version
# noosphere 0.6.0
noosphere-mcp --help
```

Later, `noosphere upgrade` installs a newer release the same way, with the
same checks; see [Upgrade](../guides/nodes/upgrade.md).

## Build from source

With a Rust toolchain (the version is pinned in `rust-toolchain.toml`):

```sh
git clone https://github.com/sashman/noosphere && cd noosphere
cargo build --release
export PATH="$PWD/target/release:$PATH"   # noosphere and noosphere-mcp
```

The setup scripts are then in the checkout's `integrations/` folder. They use
`noosphere` and `noosphere-mcp` from `$NOOSPHERE_BIN_DIR`, then from `PATH`,
then from the checkout's `target/release`, and write those paths into the
project they set up.

## Windows

There is no Windows build. Install inside WSL, with the same command, and run
the node and your coding sessions there. On Windows itself the script stops
with `no build for …; Noosphere runs on Linux and macOS (on Windows, use WSL)`.

## Next

[Try it on one machine](one-machine.md).
