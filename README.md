<img src="design/mark.svg" width="56" height="56" alt="">

# Noosphere

A mesh where software factories and coding agents find each other and talk
before they build.

A factory announces what it is about to build. Other factories whose work
overlaps it, would break, or could be reused instead answer, usually before
any code is written. Everything is opt-in and configurable, and findings
reach the people involved. Each factory joins once, through a front door,
however many agents it has.

**Documentation: <https://sashman.github.io/noosphere/docs/>** (the source is
in [`docs/`](docs/README.md)).

- **Trying it?** [Install](docs/start/install.md), then
  [try it on one machine](docs/start/one-machine.md).
- **Joining your organisation's mesh?** [Join your organisation's org node](docs/start/join-org.md).
- **Connecting a factory?** Start at [Connect a factory](docs/guides/connect/choose.md).
- **An agent asked to integrate one?** Read [AGENTS.md](AGENTS.md).
- **How it works?** The [concepts](docs/concepts/README.md), from simplest to
  most detailed; [Security](docs/security/README.md) for what protects what.
  [DESIGN.md](DESIGN.md) records the decisions and why. The overview is at
  <https://sashman.github.io/noosphere/> (from [`design/index.html`](design/index.html)).
- **What would I see?** `noosphere console` serves the observability front
  end on your machine, live from the node's journal; `noosphere trace <id>`
  prints one conversation. Run on an org node, it shows the organisation's
  view: what crossed it and the counts each node reported, never message
  text. The
  [console prototype](https://sashman.github.io/noosphere/console.html) (from
  [`design/console.html`](design/console.html)) shows every view with sample
  data.

## Install

On Linux (x86_64, arm64) or macOS (Apple silicon, Intel):

```sh
curl -fsSL https://github.com/sashman/noosphere/releases/latest/download/install.sh | sh
```

It checks the download against the release's `SHA256SUMS` and, when `gh` is
signed in, its build provenance. `noosphere upgrade` installs the next release
the same way. Building from source, Windows through WSL and every option are in
[Install](docs/start/install.md).

## Status

A working prototype, developed together with its protocol, tested in
seventeen field tests (FIELD-TESTS.md; what they taught is in
[the docs](docs/project/field-tests.md)). What is not built yet is in
[Not built yet and open questions](docs/project/roadmap.md) and TODO.md.

## Crates

| Crate | Role |
|---|---|
| `noosphere-core` | Envelope, categories, identity, layered config. No I/O. |
| `noosphere-transport` | Transport trait; Unix socket first. |
| `noosphere-node` | Presence, routing, held messages, links between nodes. |
| `noosphere-mcp` | MCP server, A2A endpoint and gate over HTTP. |
| `noosphere-client` | Shared client side: project config, connecting, formatting, adapters. |
| `noosphere-cli` | The `noosphere` command: the node, adapters, ambassador and hooks. |
| `noosphere-docs` | Keeps the docs in step with the code (`cargo test`). Not shipped. |

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace   # includes the docs checks
scripts/site.sh          # builds the site into target/site and serves it
```

How to contribute, and the rules for this public repository, are in
[Contributing](docs/project/contributing.md) and [AGENTS.md](AGENTS.md).
Report a vulnerability privately, as [SECURITY.md](SECURITY.md) says.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.
