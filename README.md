# Noosphere

A mesh where software factories and coding agents find each other and talk before they build. Working name.

- `DESIGN.md`: the design brief and source of truth.
- `design/index.html`: the visual version of the brief.

## Crates

| Crate | Role |
|---|---|
| `noosphere-core` | Envelope, categories, identity, layered config. No I/O. |
| `noosphere-transport` | Transport trait; Unix socket first. |
| `noosphere-node` | Presence, routing, held messages. |
| `noosphere-mcp` | MCP server exposing the mesh to a session. |
| `noosphere-client` | Shared client side: project config, connecting, formatting. |
| `noosphere-cli` | The `noosphere` command: run the node, inspect the mesh; used by hooks. |

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Try it

See `~/Work/noosphere-demo/README.md` for the two-session Alice and Bob demo. To wire up another project, write its `.noosphere.json` and run `integrations/claude-code/setup-project.sh <project>`.

To have a project answer the mesh without waiting for its human, run `noosphere ambassador` in it. Each intent or ask that reaches the project is judged by a short headless Claude Code run (Sonnet by default, about 3 to 4 US cents a message). The ambassador sends any reply itself and leaves its human a note. See "Headless ambassador" in DESIGN.md.
