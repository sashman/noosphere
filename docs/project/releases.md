# Releases

Noosphere is released as binaries, so joining needs no Rust toolchain.
Every release is on
[GitHub Releases](https://github.com/sashman/noosphere/releases).

## What a release holds

A tag `v*` (such as `v0.3.0`) builds one archive for each of four targets:

- `noosphere-x86_64-unknown-linux-musl.tar.gz`
- `noosphere-aarch64-unknown-linux-musl.tar.gz`
- `noosphere-aarch64-apple-darwin.tar.gz`
- `noosphere-x86_64-apple-darwin.tar.gz`

Each archive holds both commands, `noosphere` and `noosphere-mcp`, the
setup scripts (`integrations/`), the README and the licences. Linux builds
are static (musl), so one archive runs on every distribution.

Next to the archives are `install.sh` and `SHA256SUMS`, the SHA-256 of
every archive and of `install.sh`. Each file also has a GitHub
build-provenance attestation, which says which workflow run built it from
which commit.

The release is published once the Linux archives are built; the macOS
archives are added when their builds finish, usually minutes later, and
`SHA256SUMS` is written again to cover them. Until then `install.sh` and
`noosphere upgrade` on a Mac say to try again in a while. Why: macOS
runners are sometimes scarce, and the Linux archives, the image and the
chart need not wait for them.

Each release also publishes, for running a node in a container:

- the image `ghcr.io/sashman/noosphere:<version>` (and `:<major>.<minor>`,
  and `:latest` for a release that is not a pre-release), for amd64 and
  arm64: the same static binaries on distroless, as a non-root user, with an
  SBOM, a build-provenance attestation and a keyless cosign signature;
- the Helm chart `oci://ghcr.io/sashman/charts/noosphere` at the same
  version, whose image tag defaults to it;
- `noosphere-org-node.yaml`, the chart rendered for `kubectl apply`, the
  packaged chart, and `noosphere-compose.yaml`, the Compose file with the
  image's tag set to the release, attached to the release.

See [Run the org node on Kubernetes](../guides/org/kubernetes.md) and
[Run the org node with Docker Compose](../guides/org/compose.md).

A tag with a hyphen, such as `v0.3.0-rc.1`, makes a pre-release.
`install.sh` skips pre-releases unless you ask for one by version.

Releases from 0.2 on speak the same protocol and link to each other, so nodes
need not move together; one release everywhere is still simplest.

<strong class="st">Limit.</strong> The macOS binaries are not signed or
notarised, and have been run on macOS no further than `--version`.

## Installing with `install.sh`

```sh
curl -fsSL https://github.com/sashman/noosphere/releases/latest/download/install.sh | sh
```

It picks the archive for your machine, checks it against `SHA256SUMS`,
checks its attestation with `gh attestation verify` when `gh` is signed in,
and installs. It writes nothing outside its two folders. Every option also
has an environment variable:

| Option | Variable | Default |
|---|---|---|
| `--version V` | `NOOSPHERE_VERSION` | the latest release |
| `--bin-dir DIR` | `NOOSPHERE_BIN_DIR` | `~/.local/bin` |
| `--share-dir DIR` | `NOOSPHERE_SHARE_DIR` | `$XDG_DATA_HOME/noosphere` (`~/.local/share/noosphere`) |
| `--attestation MODE` | `NOOSPHERE_ATTESTATION` | `auto`; also `require` or `skip` |
| `--from URL` | `NOOSPHERE_RELEASES_URL` | the GitHub releases page |

See [Install](../start/install.md) for the walk-through.

## Upgrading with `noosphere upgrade`

`noosphere upgrade` installs a release over the running program with the
same checks as `install.sh`, then moves the node to it:

1. It finds the release: the latest, or `--version`.
2. It downloads the archive for this machine and `SHA256SUMS`, and checks
   the archive. The checksum is always checked; the attestation as
   `--attestation` says (`auto`, `require` or `skip`).
3. It puts `noosphere` and `noosphere-mcp` next to the running program,
   each copied beside the old file and renamed into place, so a running
   process keeps its old file. The setup scripts go to the share folder.
4. It asks the node to restart. The node closes its links and starts again
   from the new file in the same process (`exec`): same process id,
   arguments and state on disk. `--restart none` leaves running processes
   alone.
5. It names the other Noosphere processes still running the old file, for
   you to restart.

`noosphere upgrade --check` only says which release is installed, which is
the latest, and which the node runs. See [Upgrade](../guides/nodes/upgrade.md).

<strong class="st">Limit.</strong> Naming processes still on the old file
works on Linux only, where a replaced file shows as deleted. Consoles and
adapters are not restarted for you.

## Making a release

`scripts/release.sh` makes one, from `main`:

```sh
scripts/release.sh patch        # 0.1.0 -> 0.1.1
scripts/release.sh minor        # 0.1.3 -> 0.2.0
scripts/release.sh major        # 0.4.2 -> 1.0.0
scripts/release.sh 0.2.0-rc.1   # any version; a hyphen makes a pre-release
```

`patch` on a pre-release finishes it (`0.2.0-rc.1` becomes `0.2.0`). The
script refuses unless you are on `main`, the tree is clean, `main` is level
with the remote and the tag is unused. It then:

1. sets the version under `[workspace.package]` in `Cargo.toml`, and in
   `Cargo.lock`;
2. runs `cargo fmt --all --check`, `cargo clippy` and `cargo test`, and puts
   the version back if any fails;
3. commits `Release vX.Y.Z` and makes the tag;
4. asks before pushing `main` and the tag.

| Option | Meaning |
|---|---|
| `--dry-run` | Show what would happen and change nothing. |
| `--skip-checks` | Don't run fmt, clippy and test first. |
| `--no-push` | Commit and tag locally only. |
| `--yes` | Push without asking. |
| `--remote NAME` | Push to `NAME` (default `origin`, or `$NOOSPHERE_RELEASE_REMOTE`). |

Pushing the tag starts the release workflow
([`release.yml`](https://github.com/sashman/noosphere/blob/main/.github/workflows/release.yml)).
It refuses a tag that does not match the version in `Cargo.toml`, builds
and runs `--version` on each archive its runner can run, writes `SHA256SUMS`, attests the files and
creates the release with generated notes. Running the workflow by hand is a
dry run: the same archives and checksums, kept as workflow artifacts, with
no release and no attestation.
