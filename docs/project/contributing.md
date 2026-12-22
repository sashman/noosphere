# Contributing

This page is for changing Noosphere itself. To connect a factory to it, see
[Connect a factory](../guides/connect/choose.md).

## Before you start

Read [DESIGN.md](https://github.com/sashman/noosphere/blob/main/DESIGN.md)
first. It is the source of truth for what Noosphere does and why (see
[Design record](design-record.md)).
[FIELD-TESTS.md](https://github.com/sashman/noosphere/blob/main/FIELD-TESTS.md)
has the evidence behind it, and
[TODO.md](https://github.com/sashman/noosphere/blob/main/TODO.md) lists
deferred work.

## Rules for the code

- Rust only. There are three exceptions:
  - a thin shim in a framework's own language, where the framework's hook
    can only be written in that language (`integrations/gate/`), and the
    example bridge (`integrations/bridge/`);
  - the console page, `design/console.html`, which `noosphere console`
    serves, and the overview page, `design/index.html`;
  - the setup scripts and templates under `integrations/` that write a
    project's own harness config.
- New behaviour gets a default and a config point, layered org, user,
  instance (see [Configuration](../reference/config.md)). Don't make the
  person choose between behaviours.
- Tests generate any keys they need at run time. Never commit a private
  key, even a test one.
- A new integration gets a guide under `docs/guides/connect/`, a row in
  [Connect a factory](../guides/connect/choose.md), and an entry under
  "Integration patterns for other factories" in DESIGN.md.

## Checks to run before committing

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`scripts/release.sh` runs the same checks before it tags a release (see
[Releases](releases.md)).

## The documentation

The docs live in `docs/`, as an mdBook. Every page is listed in
`docs/SUMMARY.md`; a page that is not listed there is not part of the site.
To build the whole site as GitHub Pages publishes it (the overview, the
console and the docs) and look at it:

```sh
scripts/site.sh           # builds into target/site, serves http://127.0.0.1:8000
scripts/site.sh --build   # builds only
```

The docs go to `target/site/docs`; the
[Pages workflow](https://github.com/sashman/noosphere/blob/main/.github/workflows/pages.yml)
runs the same script. Pages follow the
[Visual language](visual-language.md).

`cargo test -p noosphere-docs` checks the docs. It checks:

- that every link resolves;
- that every page is in `SUMMARY.md`;
- that the [Configuration](../reference/config.md) and
  [Command line](../reference/cli.md) references match the code;
- that the colour tokens match the console's.

`cargo test --workspace` runs it too, so a change to a setting or a flag
fails the checks until its reference page is updated.

## This repository is public

- Keep private hosts, addresses and factory details out of it, including
  out of examples and test fixtures.
- Examples use fictional people (alice, bob, carol), the org node
  `org.example.com`, and repositories such as `acme/payments`.
- Secrets stay out of committed files. Tokens and webhook secrets go in
  environment variables or token files, never in `.noosphere.json`.
