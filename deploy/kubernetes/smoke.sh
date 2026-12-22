#!/usr/bin/env bash
# Installs the chart in the current Kubernetes context (a throwaway kind
# cluster in CI) with scratch keys, links a node from this machine, and
# checks the org node sees it, keeps what it holds across a restart, and
# takes a helm upgrade. Used by CI's kube job; runnable by hand:
#
#   deploy/kubernetes/smoke.sh IMAGE NOOSPHERE_BINARY
#
# IMAGE must already be in the cluster (kind load docker-image IMAGE).
# Everything it makes is in a temp folder and the namespace noosphere-smoke,
# both removed at the end.
set -eu

image=${1:?image, such as noosphere:smoke}
bin=${2:?the noosphere binary to run the local node}
bin=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
ns=noosphere-smoke
release=smoke
pod=$release-noosphere-0
chart=$(cd "$(dirname "$0")/../helm/noosphere" && pwd)
work=$(mktemp -d)
pids=

cleanup() {
  for p in $pids; do kill "$p" 2>/dev/null || true; done
  kubectl delete namespace "$ns" --wait=false >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
say() { echo "smoke: $*"; }
fail() { echo "smoke: FAILED: $*" >&2; kubectl -n "$ns" logs "$pod" -c node --tail=50 >&2 || true; exit 1; }
in_pod() { kubectl -n "$ns" exec "$pod" -c node -- noosphere "$@"; }
wait_for() { # seconds, description, command...
  t=$1 what=$2; shift 2
  i=0
  until "$@" >/dev/null 2>&1; do
    i=$((i + 1)); [ $i -le "$t" ] || fail "$what"
    sleep 1
  done
}

say "keys and trust list"
NOOSPHERE_HUB=true "$bin" identity --key-file "$work/org/node-key" --name org --person platform > "$work/trust"
"$bin" identity --key-file "$work/me/node-key" --name runner --person ci >> "$work/trust"
cat "$work/trust"

kubectl create namespace "$ns" >/dev/null
kubectl -n "$ns" create secret generic org-key --from-file=node-key="$work/org/node-key" >/dev/null

say "install"
repo=${image%:*} tag=${image##*:}
helm install "$release" "$chart" -n "$ns" --wait --timeout 3m \
  --set image.repository="$repo" --set image.tag="$tag" --set image.pullPolicy=Never \
  --set key.existingSecret=org-key --set-file trust="$work/trust" \
  --set links.service.type=ClusterIP --set node.advertise=org.smoke.test:7477 \
  || fail "helm install"
line=$(in_pod identity)
[ "$line" = "$(head -1 "$work/trust")" ] || fail "the pod's identity is '$line'"

say "link a node from here"
kubectl -n "$ns" port-forward "svc/$release-noosphere-links" 17477:7477 >/dev/null 2>&1 &
pids="$pids $!"
wait_for 30 "port-forward" bash -c 'exec 3<>/dev/tcp/127.0.0.1/17477'
"$bin" --socket "$work/me.sock" node --name runner --person ci \
  --key-file "$work/me/node-key" --trust "$work/trust" --peer 127.0.0.1:17477 \
  > "$work/node.log" 2>&1 &
pids="$pids $!"
mkdir -p "$work/project"
printf '{"participant": "probe", "settings": {"participate": true}}\n' > "$work/project/.noosphere.json"
wait_for 20 "local node" "$bin" --socket "$work/me.sock" ping
(cd "$work/project" && "$bin" --socket "$work/me.sock" join >/dev/null)
wait_for 60 "the org node lists ci/runner/probe" sh -c "kubectl -n $ns exec $pod -c node -- noosphere participants | grep -q ci/runner/probe"

say "publish, then restart the pod"
(cd "$work/project" && "$bin" --socket "$work/me.sock" intent "Smoke test: rename the ledger API's id field" --topic ledger >/dev/null)
wait_for 30 "the org node holds the intent" sh -c "kubectl -n $ns exec $pod -c node -- noosphere messages | grep -q 'ledger'"
kubectl -n "$ns" delete pod "$pod" --wait >/dev/null
kubectl -n "$ns" wait --for=condition=Ready "pod/$pod" --timeout=120s >/dev/null || fail "pod back"
in_pod messages | grep -q ledger || fail "the intent did not survive the restart"
[ "$(in_pod identity)" = "$line" ] || fail "the key changed across the restart"

say "upgrade"
helm upgrade "$release" "$chart" -n "$ns" --wait --timeout 3m --reuse-values \
  --set node.journalDays=3 || fail "helm upgrade"
in_pod messages | grep -q ledger || fail "the intent did not survive the upgrade"

say "passed"
