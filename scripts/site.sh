#!/bin/sh
# Builds the site as GitHub Pages publishes it (.github/workflows/pages.yml),
# into target/site, and serves it for a look.
#
#   scripts/site.sh              build, then serve on http://127.0.0.1:8000
#   scripts/site.sh --port 9000  serve on another port
#   scripts/site.sh --build      build only
#
# Needs mdBook (cargo install mdbook --locked) and, to serve, python3.
# Serves on loopback only; stop it with Ctrl-C.
set -eu

port=8000
serve=1
while [ $# -gt 0 ]; do
  case "$1" in
    --port) port="$2"; shift 2 ;;
    --build) serve=0; shift ;;
    -h|--help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "site.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

command -v mdbook >/dev/null 2>&1 || {
  echo "site.sh: mdbook not found; install it with: cargo install mdbook --locked" >&2
  exit 1
}

mdbook build docs
cp design/index.html design/console.html design/mark.svg target/site/
echo "site.sh: built target/site"

[ "$serve" = 1 ] || exit 0
echo "site.sh: serving http://127.0.0.1:$port/ (docs at /docs/)"
exec python3 -m http.server --bind 127.0.0.1 --directory target/site "$port"
