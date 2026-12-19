#!/bin/sh
# Wires an OpenRig ambassador seat's working folder into Noosphere: the MCP
# server in .mcp.json, project settings that enable it and allow the rig's
# queue commands, and the rules in CLAUDE.md. Touches only files inside the
# seat's folder; never ~/.claude. The seat's .noosphere.json, with its
# "openrig" section, must exist first. Usage: setup-seat.sh SEAT_DIR
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
seat=$(cd "$1" && pwd)
mcp="$root/target/release/noosphere-mcp"
[ -x "$mcp" ] || { echo "Build first: cargo build --release (in $root)" >&2; exit 1; }
grep -q '"openrig"' "$seat/.noosphere.json" 2>/dev/null || {
  echo "Write $seat/.noosphere.json first, with an \"openrig\" section (rig, seat, human)" >&2; exit 1; }
for f in "$seat/.mcp.json" "$seat/.claude/settings.json" "$seat/CLAUDE.md"; do
  [ -e "$f" ] && { echo "$f exists; merge by hand from $here" >&2; exit 1; }
done
mkdir -p "$seat/.claude"
cat > "$seat/.mcp.json" <<JSON
{
  "mcpServers": {
    "noosphere": {
      "command": "$mcp",
      "args": ["--project", "$seat"],
      "env": {"NOOSPHERE_HARNESS": "openrig"}
    }
  }
}
JSON
cat > "$seat/.claude/settings.json" <<'JSON'
{
  "enabledMcpjsonServers": ["noosphere"],
  "permissions": {
    "allow": [
      "mcp__noosphere__noosphere_status",
      "mcp__noosphere__noosphere_inbox",
      "mcp__noosphere__noosphere_recent",
      "mcp__noosphere__noosphere_publish_intent",
      "mcp__noosphere__noosphere_ask",
      "mcp__noosphere__noosphere_finding",
      "mcp__noosphere__noosphere_acknowledge",
      "Bash(rig queue:*)",
      "Bash(rig ask:*)",
      "Bash(rig whoami:*)",
      "Bash(rig ps:*)"
    ],
    "deny": ["Edit", "Write", "NotebookEdit"]
  }
}
JSON
cp "$here/ambassador/guidance/role.md" "$seat/CLAUDE.md"
echo "Set up $seat as the rig's ambassador seat. Run \`noosphere rig --project $seat\` beside the daemon."
