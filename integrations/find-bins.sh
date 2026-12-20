# Sourced by the setup scripts. Sets $bin and $mcp to absolute paths of
# noosphere and noosphere-mcp: from $NOOSPHERE_BIN_DIR if set, else from
# PATH, else from this checkout's target/release.
_nf_find() {
  if [ -n "${NOOSPHERE_BIN_DIR:-}" ]; then _nf=$NOOSPHERE_BIN_DIR/$1
  elif _nf=$(command -v "$1" 2>/dev/null) && [ -n "$_nf" ]; then :
  else _nf=$(cd "$(dirname "$0")/../.." && pwd)/target/release/$1; fi
  case $_nf in /*) ;; *) _nf=$(pwd)/$_nf ;; esac
  [ -x "$_nf" ] || {
    echo "No $1 found. Install it (install.sh, see README.md), put it on PATH, or set NOOSPHERE_BIN_DIR." >&2
    exit 1
  }
  echo "$_nf"
}
bin=$(_nf_find noosphere)
mcp=$(_nf_find noosphere-mcp)
