# The observer: what a factory was seen doing

Most factories never say what they are about to build, but many already
report what they did. Coding agents and agent frameworks export
OpenTelemetry, and CI systems and git hosts send events. `noosphere
observe` receives both and keeps only which repository and folders the
factory worked in. Every few minutes it hands that to the node as the
participant's in-flight work ([Pattern 7](../../concepts/factories.md#the-patterns)).

The node keeps each observation for a day, for its relevance check. An
intent from another factory that touches the same repository and folders
then reaches this one, though this factory never announced anything:

```text
### intent `…` from `bob` to the mesh
Matched with score 0.80: same repo: github.com/acme/payments; paths overlap: src/refunds; shared terms: refund
```

The observer never holds work. By default an observation reaches nobody
either: it only decides what reaches this factory. Set `share` to also
publish each observation to the mesh as in-flight work, so the participants
it matches see it.

## What is kept

The observer keeps three things: the folder of each file a tool read or
changed, the repository, and the branch. Prompts, code, commands, tool
output and file contents are read past and dropped. Absolute paths outside
the factory's own folders (`roots`) are dropped too.

A file counts as its folder, so work on `src/refunds/api.rs` and on
`src/refunds/handler.rs` is the same place. Each observation names the
busiest folders (up to `max-paths`), with those that were changed ahead of
those only read:

```text
Observed changing src/refunds; reading docs on refund-reasons
```

## Settings

An `observe` section in `.noosphere.json`, all optional:

```json
{
  "observe": {
    "listen": "127.0.0.1:4318",
    "token-env": "NOOSPHERE_OBSERVE_TOKEN",
    "every-minutes": 10,
    "roots": ["/work/payments"],
    "repo": "github.com/acme/payments",
    "max-paths": 12,
    "share": false
  }
}
```

Every key and its default is in
[Configuration](../../reference/config.md#observe). What the defaults mean
in practice:

- `listen` defaults to OTLP/HTTP's usual address, so an exporter left at
  its defaults reaches it.
- With `token-env`'s variable set, senders must give the token
  (`OTEL_EXPORTER_OTLP_HEADERS=Authorization=Bearer …`). Off loopback, a
  token is required.
- An observation that says nothing new is not repeated for six hours,
  however short `every-minutes` is.

## Sending to it

`noosphere observe --project <folder>` accepts:

| Path | What |
|---|---|
| `POST /v1/logs`, `POST /v1/traces` | OTLP/HTTP, in protobuf (exporters' default) or JSON. Compressed bodies are refused with a 415 that says to set `OTEL_EXPORTER_OTLP_COMPRESSION=none`. |
| `POST /v1/metrics` | accepted and ignored: metrics name no files |
| `POST /events` | CloudEvents: structured (`application/cloudevents+json`), a JSON batch, or binary mode (`ce-type` headers) |

A request a web page could send without asking first is refused, since a
page you visit could otherwise feed it made-up activity: one with an
`Origin` header or a `Content-Type` of `text/plain`, a form, or none (403
or 415), and, on a loopback address, one whose `Host` is not that address or
`localhost` on its port (403). Exporters send `application/json` or
`application/x-protobuf` and are not affected.

What it reads:

- **Claude Code** (its events): run it with `CLAUDE_CODE_ENABLE_TELEMETRY=1`,
  `OTEL_LOGS_EXPORTER=otlp` and `OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:4318`
  (`http/protobuf` or `http/json`). It also needs:
  - `OTEL_LOG_TOOL_DETAILS=1`, which puts each tool's arguments, and so its
    `file_path`, on the `claude_code.tool_result` event;
  - `OTEL_METRICS_INCLUDE_REPOSITORY=true`, which names the repository
    (`vcs.repository.url.full`, from the `origin` remote).

  Set these in the environment that starts Claude Code: it ignores
  OpenTelemetry variables in a repository's `.claude/settings.json`.
- **Agent frameworks** (spans following OpenTelemetry's GenAI conventions):
  `gen_ai.tool.name` and `gen_ai.tool.call.arguments`, and OpenInference's
  `input.value`.
- **Any span or log record** with `file_path`, `code.filepath`,
  `code.file.path`, `file.path`, `vcs.repository.url.full`,
  `vcs.repository.name` or `vcs.ref.head.name`.
- **Tool arguments** with `file_path`, `filePath`, `path`, `notebook_path`,
  `filename`, `paths` or `files`. Arguments an agent cut short are still
  searched for those keys.
- **CloudEvents**: GitHub-style pushes (`repository`, `ref`, the commits'
  added, modified and removed files) and CDEvents (`subject.content.repository`
  and `branch`).

Codex's telemetry documents no tool arguments, so from Codex the observer
gets at most the repository.

The observer says on stderr what it hands the node, and when it cannot.
