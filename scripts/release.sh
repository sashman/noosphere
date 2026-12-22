#!/bin/sh
# Bumps the version, commits, tags and pushes, which starts the release
# workflow (.github/workflows/release.yml).
#
#   scripts/release.sh patch           0.1.0 -> 0.1.1
#   scripts/release.sh minor           0.1.3 -> 0.2.0
#   scripts/release.sh major           0.4.2 -> 1.0.0
#   scripts/release.sh 0.2.0-rc.1      any version; a hyphen makes a pre-release
#   scripts/release.sh patch           0.2.0-rc.1 -> 0.2.0 (finishes the pre-release)
#
# Options:
#   --dry-run       show what would happen and change nothing
#   --skip-checks   don't run cargo fmt, clippy and test first
#   --no-push       commit and tag locally only; push later with
#                   git push origin main vX.Y.Z
#   --yes           push without asking
#   --remote NAME   push to NAME (default: origin, or $NOOSPHERE_RELEASE_REMOTE)
#
# Refuses unless on main, with a clean tree, level with the remote, and with
# the new tag unused.
set -eu

die() { echo "release.sh: $*" >&2; exit 1; }

bump= dry=0 checks=1 push=1 yes=0
remote=${NOOSPHERE_RELEASE_REMOTE:-origin}
while [ $# -gt 0 ]; do
  case $1 in
    --dry-run) dry=1 ;;
    --skip-checks) checks=0 ;;
    --no-push) push=0 ;;
    --yes|-y) yes=1 ;;
    --remote) [ $# -ge 2 ] || die "--remote needs a value"; remote=$2; shift ;;
    -h|--help) awk 'NR > 1 && !/^#/ { exit } NR > 1' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) die "unknown option $1 (see --help)" ;;
    *) [ -z "$bump" ] || die "one version or bump only"; bump=$1 ;;
  esac
  shift
done
[ -n "$bump" ] || die "say patch, minor, major or a version (see --help)"

cd "$(git rev-parse --show-toplevel)"
current=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
[ -n "$current" ] || die "no version under [workspace.package] in Cargo.toml"

base=${current%%-*}
major=${base%%.*}; rest=${base#*.}; minor=${rest%%.*}; patch=${rest#*.}
case $bump in
  patch) if [ "$base" != "$current" ]; then new=$base; else new=$major.$minor.$((patch + 1)); fi ;;
  minor) new=$major.$((minor + 1)).0 ;;
  major) new=$((major + 1)).0.0 ;;
  v*) new=${bump#v} ;;
  *) new=$bump ;;
esac
echo "$new" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' \
  || die "$new is not a version like 1.2.3 or 1.2.3-rc.1"
[ "$new" != "$current" ] || die "the version is already $current"
tag=v$new
kind=release; case $new in *-*) kind=pre-release ;; esac

branch=$(git rev-parse --abbrev-ref HEAD)
[ "$branch" = main ] || die "on $branch; releases are made from main"
[ -z "$(git status --porcelain)" ] || die "the working tree has changes; commit or stash them first"
git fetch -q "$remote" main --tags
[ "$(git rev-parse HEAD)" = "$(git rev-parse "$remote/main")" ] \
  || die "main is not level with $remote/main; pull or push first"
! git rev-parse -q --verify "refs/tags/$tag" >/dev/null || die "tag $tag already exists"

echo "$current -> $new ($kind, tag $tag)"
if [ $dry = 1 ]; then
  echo "Dry run: would set the version in Cargo.toml, Cargo.lock, the Helm chart and the Compose file,"
  [ $checks = 1 ] && echo "  run cargo fmt, clippy and test,"
  echo "  commit \"Release $tag\", tag $tag,"
  [ $push = 1 ] && echo "  and push main and $tag to $remote."
  exit 0
fi

# Only the [workspace.package] version; dependency versions stay as they are.
sed -i.bak '/^\[workspace.package\]/,/^\[/s/^version = ".*"$/version = "'"$new"'"/' Cargo.toml
rm -f Cargo.toml.bak
# The Helm chart is released with the binaries, at the same version.
sed -i.bak -e 's/^version: .*/version: '"$new"'/' -e 's/^appVersion: .*/appVersion: "'"$new"'"/' deploy/helm/noosphere/Chart.yaml
rm -f deploy/helm/noosphere/Chart.yaml.bak
# So is the Compose file, whose image tag defaults to the release.
sed -i.bak 's/NOOSPHERE_TAG:-[^}]*}/NOOSPHERE_TAG:-'"$new"'}/; s/^#   NOOSPHERE_TAG=[^ ]*/#   NOOSPHERE_TAG='"$new"'/' deploy/compose/compose.yaml
rm -f deploy/compose/compose.yaml.bak
cargo update --workspace --offline -q 2>/dev/null || cargo update --workspace -q
restore() { git checkout -q -- Cargo.toml Cargo.lock deploy/helm/noosphere/Chart.yaml deploy/compose/compose.yaml; }

if [ $checks = 1 ]; then
  echo "Running cargo fmt, clippy and test"
  { cargo fmt --all --check \
    && cargo clippy --workspace --all-targets -q -- -D warnings \
    && cargo test --workspace -q >/dev/null; } \
    || { restore; die "checks failed; the version is back at $current"; }
fi

git add Cargo.toml Cargo.lock deploy/helm/noosphere/Chart.yaml deploy/compose/compose.yaml
git commit -q -m "Release $tag"
git tag -a "$tag" -m "Noosphere $new"
echo "Committed and tagged $tag"

if [ $push = 0 ]; then
  echo "Not pushed. To release: git push $remote main $tag"
  exit 0
fi
if [ $yes = 0 ]; then
  printf "Push main and %s to %s, which publishes the %s? [y/N] " "$tag" "$remote" "$kind"
  { read -r answer < /dev/tty; } 2>/dev/null || { answer=; echo; echo "No terminal to ask on; pass --yes to push without asking."; }
  case $answer in
    y|Y|yes) ;;
    *) echo "Not pushed. To release later: git push $remote main $tag"
       echo "To undo: git tag -d $tag && git reset --hard HEAD~1"
       exit 0 ;;
  esac
fi
git push -q "$remote" main "$tag"
echo "Pushed $tag to $remote."
url=$(git remote get-url "$remote" | sed -E 's#^git@github.com:#https://github.com/#; s#\.git$##')
case $url in
  https://github.com/*)
    echo "The release workflow builds it: $url/actions/workflows/release.yml"
    echo "Then it appears at $url/releases/tag/$tag" ;;
esac
