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
every archive and of `install.sh`. Every file attached to a release (the
archives, `install.sh`, `SHA256SUMS`, the packaged chart and the two
manifest files below) has a GitHub build-provenance attestation, which says
which workflow run built it from which commit; check one with
`gh attestation verify <file> --owner sashman`.

The release is published once the Linux archives are built; the macOS
archives are added when their builds finish, usually minutes later, and
`SHA256SUMS` is written again, and attested again, to cover them. Until then `install.sh` and
`noosphere upgrade` on a Mac say to try again in a while. Why: macOS
runners are sometimes scarce, and the Linux archives, the image and the
chart need not wait for them. The chart's push to ghcr is tried up to three
times, since ghcr sometimes refuses the last step of a push it has just
taken.

Each release also publishes, for running a node in a container:

- the image `ghcr.io/sashman/noosphere:<version>` (and `:<major>.<minor>`,
  and `:latest` for a release that is not a pre-release), for amd64 and
  arm64: the same static binaries on distroless, as a non-root user, with an
  SBOM, a build-provenance attestation and a keyless cosign signature;
- the Helm chart `oci://ghcr.io/sashman/charts/noosphere` at the same
  version, whose image tag defaults to it, with a build-provenance
  attestation and a keyless cosign signature on its digest, as the image
  has;
- `noosphere-org-node.yaml`, the chart rendered for `kubectl apply`, the
  packaged chart, and `noosphere-compose.yaml`, the Compose file with the
  image's tag set to the release, attached to the release.

See [Run the org node on Kubernetes](../guides/org/kubernetes.md) and
[Run the org node with Docker Compose](../guides/org/compose.md).

A tag with a hyphen, such as `v0.3.0-rc.1`, makes a pre-release.
`install.sh` skips pre-releases unless you ask for one by version.

Releases from 0.2 on link to each other, so nodes need not move together
([Which versions link](../guides/nodes/upgrade.md#which-versions-link)).

<strong class="st">Limit.</strong> The macOS binaries are not signed or
notarised, and have been run on macOS no further than `--version`.

## Installing and upgrading

`install.sh` picks the archive for your machine, checks it against
`SHA256SUMS` and, when `gh` is signed in, its attestation, and installs it:
see [Install](../start/install.md), which lists its options.
`noosphere upgrade` installs a release over the running program with the
same checks and restarts the node on it: see
[Upgrade](../guides/nodes/upgrade.md).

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

1. sets the version under `[workspace.package]` in `Cargo.toml` and in
   `Cargo.lock`, the chart's `version` and `appVersion` in
   `deploy/helm/noosphere/Chart.yaml`, and the default image tag in
   `deploy/compose/compose.yaml`;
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
creates the release with generated notes. Every action the workflows use is pinned to a
commit SHA, with its tag in a comment; Dependabot proposes updates, and
`cargo test` (the docs checks) fails on a `uses:` line that is not pinned.
Running the workflow by hand is a
dry run: the same archives and checksums, kept as workflow artifacts, with
no release and no attestation.
