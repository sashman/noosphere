#!/bin/sh
# Wires a project folder into Noosphere for opencode: project-level
# opencode.json (the MCP server, and "ask" before each sending tool), the
# plugin in .opencode/plugins/, and the ambassador rules appended to
# AGENTS.md. Touches only files inside the project folder; never
# ~/.config/opencode. Usage: setup-project.sh PROJECT_DIR
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
project=$(cd "$1" && pwd)
bin="$root/target/release/noosphere"
mcp="$root/target/release/noosphere-mcp"
[ -x "$bin" ] && [ -x "$mcp" ] || { echo "Build first: cargo build --release (in $root)" >&2; exit 1; }
[ -f "$project/.noosphere.json" ] || { echo "Write $project/.noosphere.json first" >&2; exit 1; }
for f in "$project/opencode.json" "$project/opencode.jsonc" "$project/.opencode/plugins/noosphere.js"; do
  [ -e "$f" ] && { echo "$f exists; merge by hand from $here" >&2; exit 1; }
done
if grep -q "noosphere: start" "$project/AGENTS.md" 2>/dev/null; then
  echo "AGENTS.md already has the Noosphere section; update it by hand" >&2; exit 1
fi
# The same default the noosphere command uses.
if [ -n "${NOOSPHERE_SOCKET:-}" ]; then socket=$NOOSPHERE_SOCKET
elif [ -n "${XDG_RUNTIME_DIR:-}" ]; then socket=$XDG_RUNTIME_DIR/noosphere/node.sock
else socket=${TMPDIR:-/tmp}/noosphere-$(id -un)/node.sock; fi
mkdir -p "$project/.opencode/plugins"
sed "s|NOOSPHERE_MCP_BIN|$mcp|; s|PROJECT_DIR|$project|; s|NODE_SOCKET|$socket|" "$here/opencode.template.json" > "$project/opencode.json"
sed "s|NOOSPHERE_BIN|$bin|" "$here/noosphere.js" > "$project/.opencode/plugins/noosphere.js"
{ [ -s "$project/AGENTS.md" ] && echo; cat "$here/AGENTS.template.md"; } >> "$project/AGENTS.md"
echo "Set up $project for opencode"
