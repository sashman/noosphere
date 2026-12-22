# Sourced by the setup scripts. Sets $bin and $mcp to absolute paths of
# noosphere and noosphere-mcp: from $NOOSPHERE_BIN_DIR if set, else from
# PATH, else from this checkout's target/release. Refuses a path the
# scripts cannot write into JSON, TOML, JavaScript and hook commands as it
# is (see _nf_check).

# Stops with a clear message when a path has whitespace or one of
# | & " ' \ in it: those would break the sed that fills the templates, the
# JSON, TOML or JavaScript it writes, or the hook commands, which a shell
# runs. Usage: _nf_check "what it is" PATH
_nf_check() {
  case $2 in
    *[[:space:]\|\&\"\'\\]*)
      # printf, not echo: dash's echo reads backslashes in the path.
      printf '%s is %s, which has a space or one of | & " '"'"' \\ in it.\n' "$1" "$2" >&2
      echo "The setup scripts cannot write it into config safely; use a path without them (for the binaries, NOOSPHERE_BIN_DIR)." >&2
      exit 1 ;;
  esac
}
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
_nf_check "The noosphere binary" "$bin"
_nf_check "The noosphere-mcp binary" "$mcp"
