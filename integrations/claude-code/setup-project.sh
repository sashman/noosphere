#!/bin/sh
# Wires a project folder into Noosphere for Claude Code: project-level MCP
# server, hooks and the ambassador skill. Touches only files inside the
# project folder. Usage: setup-project.sh PROJECT_DIR
set -eu
here=$(cd "$(dirname "$0")" && pwd)
project=$(cd "$1" && pwd)
. "$here/../find-bins.sh"
_nf_check "The project folder" "$project"
[ -f "$project/.noosphere.json" ] || { echo "Write $project/.noosphere.json first" >&2; exit 1; }
for f in "$project/.mcp.json" "$project/.claude/settings.json"; do
  [ -e "$f" ] && { echo "$f exists; merge by hand from $here" >&2; exit 1; }
done
mkdir -p "$project/.claude/skills"
sed "s|NOOSPHERE_MCP_BIN|$mcp|; s|PROJECT_DIR|$project|" "$here/mcp.template.json" > "$project/.mcp.json"
sed "s|NOOSPHERE_BIN|$bin|g" "$here/settings.template.json" > "$project/.claude/settings.json"
cp -r "$here/skills/noosphere-ambassador" "$project/.claude/skills/"
echo "Set up $project"
