#!/bin/sh
# Installs Noosphere from a GitHub release: noosphere and noosphere-mcp into
# ~/.local/bin, the integration setup scripts into
# ~/.local/share/noosphere/integrations. Checks the archive's SHA-256
# against the release's SHA256SUMS, and its build provenance with
# `gh attestation verify` when gh is signed in. Writes nothing outside the
# two install folders, and replaces an integrations folder there only if it
# is one it wrote.
#
#   curl -fsSL https://github.com/sashman/noosphere/releases/latest/download/install.sh | sh
#   sh install.sh --version v0.1.0 --bin-dir /usr/local/bin
#
# Every option also has an environment variable:
#   --version V          NOOSPHERE_VERSION      default: the latest release
#   --bin-dir DIR        NOOSPHERE_BIN_DIR      default: ~/.local/bin
#   --share-dir DIR      NOOSPHERE_SHARE_DIR    default: $XDG_DATA_HOME/noosphere
#   --attestation MODE   NOOSPHERE_ATTESTATION  auto (default), require or skip
#   --from URL           NOOSPHERE_RELEASES_URL default: the GitHub releases page
#                                               (https; http only on this machine)
#   --insecure           (no variable)          allow --from over http to another host
set -eu

repo=sashman/noosphere
version=${NOOSPHERE_VERSION:-latest}
bin_dir=${NOOSPHERE_BIN_DIR:-$HOME/.local/bin}
share_dir=${NOOSPHERE_SHARE_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/noosphere}
attestation=${NOOSPHERE_ATTESTATION:-auto}
releases=${NOOSPHERE_RELEASES_URL:-https://github.com/$repo/releases}
insecure=0

die() { echo "install.sh: $*" >&2; exit 1; }
need_value() { [ $# -ge 2 ] || die "$1 needs a value"; }

while [ $# -gt 0 ]; do
  case $1 in
    --version) need_value "$@"; version=$2; shift 2 ;;
    --bin-dir) need_value "$@"; bin_dir=$2; shift 2 ;;
    --share-dir) need_value "$@"; share_dir=$2; shift 2 ;;
    --attestation) need_value "$@"; attestation=$2; shift 2 ;;
    --from) need_value "$@"; releases=$2; shift 2 ;;
    --insecure) insecure=1; shift ;;
    -h|--help) awk 'NR > 1 && !/^#/ { exit } NR > 1' "$0" 2>/dev/null | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown option $1 (see --help)" ;;
  esac
done
case $attestation in auto|require|skip) ;; *) die "--attestation is auto, require or skip" ;; esac
case $version in latest|v*) ;; *) version=v$version ;; esac

# The archive and SHA256SUMS come from the same place, so over plain http
# anyone on the path could replace both. http is for a server on this
# machine, or with --insecure.
case $releases in
  https://*) ;;
  http://*)
    host=${releases#http://}; host=${host%%/*}; host=${host##*@}
    case $host in
      \[*\]*) host=${host%%]*}]; ;;
      *) host=${host%%:*} ;;
    esac
    # A loopback address is four numbers, the first 127: 127.evil.com is not.
    case $host in
      127.*) printf '%s\n' "$host" | grep -Eq '^127(\.[0-9]{1,3}){3}$' || host=remote ;;
    esac
    case $host in
      localhost|127.*|\[::1\]) ;;
      *) [ "$insecure" = 1 ] || die "--from $releases is plain http, where the download and its checksum could both be replaced; use https, or pass --insecure if you mean it" ;;
    esac ;;
  *) die "--from must be an https:// URL (or http:// on this machine), not $releases" ;;
esac

# The share folder's integrations: replaced only if this installer wrote
# them (its mark), or they are an earlier release's (from before the mark).
mark=.installed-by-noosphere
scripts=$share_dir/integrations
if [ -e "$scripts" ] && [ ! -e "$scripts/$mark" ] && [ ! -f "$scripts/claude-code/setup-project.sh" ]; then
  die "$scripts is not Noosphere's setup scripts, so it is left alone; choose another --share-dir"
fi

case $(uname -s) in
  Linux) os=unknown-linux-musl ;;
  Darwin) os=apple-darwin ;;
  *) die "no build for $(uname -s); Noosphere runs on Linux and macOS (on Windows, use WSL)" ;;
esac
case $(uname -m) in
  x86_64|amd64) arch=x86_64 ;;
  aarch64|arm64) arch=aarch64 ;;
  *) die "no build for $(uname -m); build from source instead (see README.md)" ;;
esac
target=$arch-$os
asset=noosphere-$target.tar.gz
if [ "$version" = latest ]; then base=$releases/latest/download
else base=$releases/download/$version; fi

if command -v curl >/dev/null 2>&1; then
  case $releases in
    # Redirects too stay on https (GitHub sends downloads elsewhere).
    https://*) fetch() { curl -fsSL --proto '=https' --proto-redir '=https' "$1" -o "$2"; } ;;
    *) fetch() { curl -fsSL --proto '=http,https' --proto-redir '=https' "$1" -o "$2"; } ;;
  esac
elif command -v wget >/dev/null 2>&1; then fetch() { wget -q "$1" -O "$2"; }
else die "needs curl or wget"; fi
if command -v sha256sum >/dev/null 2>&1; then sha256() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
else die "needs sha256sum or shasum to check the download"; fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM

echo "Downloading $asset ($version)"
if ! fetch "$base/$asset" "$tmp/$asset"; then
  [ "$os" = apple-darwin ] && die "could not download $base/$asset: a new release gets its macOS archives a little after the Linux ones; try again in a while"
  die "could not download $base/$asset"
fi
fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" || die "could not download $base/SHA256SUMS"
want=$(awk -v f="$asset" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || die "SHA256SUMS has no line for $asset"
[ "$(sha256 "$tmp/$asset")" = "$want" ] || die "checksum mismatch for $asset; not installing"
echo "Checksum OK"

if [ "$attestation" != skip ]; then
  if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
    gh attestation verify "$tmp/$asset" --repo "$repo" >/dev/null \
      || die "build provenance did not verify for $asset; not installing"
    echo "Build provenance OK (built by $repo's release workflow)"
  elif [ "$attestation" = require ]; then
    die "--attestation require needs gh, signed in (gh auth login)"
  else
    echo "Skipped the build-provenance check (needs gh, signed in); the checksum still matched"
  fi
fi

tar -xzf "$tmp/$asset" -C "$tmp"
src=$tmp/noosphere-$target
[ -x "$src/noosphere" ] && [ -x "$src/noosphere-mcp" ] || die "the archive is missing its binaries"

mkdir -p "$bin_dir" "$share_dir"
for b in noosphere noosphere-mcp; do
  # Copy then rename, so a running node keeps its old file until it restarts.
  cp "$src/$b" "$bin_dir/.$b.new" && chmod 755 "$bin_dir/.$b.new" && mv -f "$bin_dir/.$b.new" "$bin_dir/$b"
done
# Copied beside the old folder first, so a failed copy leaves it as it was.
rm -rf "$share_dir/.integrations.new"
cp -R "$src/integrations" "$share_dir/.integrations.new"
: > "$share_dir/.integrations.new/$mark"
rm -rf "$scripts"
mv "$share_dir/.integrations.new" "$scripts"

echo "Installed $("$bin_dir/noosphere" --version) to $bin_dir"
echo "Setup scripts: $share_dir/integrations"
case ":$PATH:" in
  *":$bin_dir:"*) ;;
  *) echo "Add $bin_dir to PATH, for example: export PATH=\"$bin_dir:\$PATH\"" ;;
esac
