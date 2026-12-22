#!/usr/bin/env bash
# Runs the org node with deploy/compose/compose.yaml under a scratch project
# name, makes its key on its volume, links a node from this machine, and
# checks the org node sees it and keeps what it holds across a restart, a
# recreate (what an upgrade does) and `docker compose down` and up again.
# Used by CI's kube job; runnable by hand:
#
#   deploy/compose/smoke.sh IMAGE NOOSPHERE_BINARY
#
# IMAGE is repository:tag, local or pulled. Everything it makes is in a temp
# folder and the compose project nssmoke, both removed at the end.
set -eu

image=${1:?image, such as noosphere:smoke}
bin=${2:?the noosphere binary to run the local node}
bin=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
pids=
port=${NOOSPHERE_SMOKE_PORT:-17487}

compose() { docker compose -p nssmoke --project-directory "$work/org" "$@"; }
cleanup() {
  for p in $pids; do kill "$p" 2>/dev/null || true; done
  compose down -v >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
say() { echo "smoke: $*"; }
fail() { echo "smoke: FAILED: $*" >&2; compose logs --tail=50 >&2 || true; exit 1; }
in_node() { compose exec -T node noosphere "$@"; }
wait_for() { # seconds, description, command...
  t=$1 what=$2; shift 2
  i=0
  until "$@" >/dev/null 2>&1; do
    i=$((i + 1)); [ $i -le "$t" ] || fail "$what"
    sleep 1
  done
}

say "a folder as the guide makes it"
mkdir -p "$work/org/trust"
cp "$here/compose.yaml" "$work/org/"
cat > "$work/org/.env" <<EOF
NOOSPHERE_IMAGE=${image%:*}
NOOSPHERE_TAG=${image##*:}
NOOSPHERE_LINKS_PORT=127.0.0.1:$port
NOOSPHERE_ADVERTISE=org.smoke.test:7477
EOF
touch "$work/org/trust/trusted-nodes"
# The container's user reads the trust list.
chmod 755 "$work" "$work/org" "$work/org/trust"
chmod 644 "$work/org/trust/trusted-nodes"

say "the key, made on the volume"
line=$(compose run --rm -T node identity) || fail "identity"
echo "$line"
"$bin" identity --key-file "$work/me/node-key" --name runner --person ci > "$work/me.line"
{ echo "$line"; cat "$work/me.line"; } > "$work/trust.new"
chmod 644 "$work/trust.new"
# As an editor saves it: a new file in place of the old.
mv "$work/trust.new" "$work/org/trust/trusted-nodes"

say "up"
compose up -d --wait --wait-timeout 120 || fail "compose up"
[ "$(in_node identity)" = "$line" ] || fail "the node runs with another key than identity printed"

say "link a node from here"
"$bin" --socket "$work/me.sock" node --name runner --person ci \
  --key-file "$work/me/node-key" --trust "$work/org/trust/trusted-nodes" \
  --peer "127.0.0.1:$port" > "$work/node.log" 2>&1 &
pids="$pids $!"
mkdir -p "$work/project"
printf '{"participant": "probe", "settings": {"participate": true}}\n' > "$work/project/.noosphere.json"
wait_for 20 "local node" "$bin" --socket "$work/me.sock" ping
(cd "$work/project" && "$bin" --socket "$work/me.sock" join >/dev/null)
wait_for 60 "the org node lists ci/runner/probe" sh -c "docker compose -p nssmoke --project-directory '$work/org' exec -T node noosphere participants | grep -q ci/runner/probe"

say "publish, then restart"
(cd "$work/project" && "$bin" --socket "$work/me.sock" intent "Smoke test: rename the ledger API's id field" --topic ledger >/dev/null)
wait_for 30 "the org node holds the intent" sh -c "docker compose -p nssmoke --project-directory '$work/org' exec -T node noosphere messages | grep -q ledger"
compose restart node >/dev/null || fail "compose restart"
compose up -d --wait --wait-timeout 120 >/dev/null || fail "healthy after restart"
in_node messages | grep -q ledger || fail "the intent did not survive the restart"

say "recreate, as an upgrade does"
compose up -d --force-recreate --wait --wait-timeout 120 >/dev/null || fail "compose up --force-recreate"
in_node messages | grep -q ledger || fail "the intent did not survive the recreate"
[ "$(in_node identity)" = "$line" ] || fail "the key changed across the recreate"

say "down, then up again on the kept volume"
compose down >/dev/null || fail "compose down"
compose up -d --wait --wait-timeout 120 >/dev/null || fail "compose up again"
in_node messages | grep -q ledger || fail "the intent did not survive down and up"
[ "$(in_node identity)" = "$line" ] || fail "the key changed across down and up"
wait_for 60 "the local node links again" sh -c "docker compose -p nssmoke --project-directory '$work/org' exec -T node noosphere participants | grep -q ci/runner/probe"

say "passed"
