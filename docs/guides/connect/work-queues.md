# Work queues: OpenRig, Beads and Claude Code tasks

A factory that keeps its work in a queue joins the mesh through a work-queue
adapter ([Pattern 2](../../concepts/factories.md#the-patterns)). The adapter sees each new piece of work
before an agent starts on it, asks whoever speaks for the factory (its
ambassador) to tell the mesh, and either holds the work with the factory's
own block or only adds a note to it. Every adapter implements
`noosphere_client::queue::WorkQueue`; what they share lives in `queue::process`
and in the `noosphere` command's driver (`crates/noosphere-cli/src/factory.rs`).

Each one is set up in the participant's `.noosphere.json`, and each has an
`on-new-work` setting: `hold` (the default) or `annotate`.

## OpenRig

`noosphere rig`, with an `openrig` section. See [OpenRig](openrig.md). It follows the daemon's event feed, gives the
ambassador seat a work item for each new piece of work, and parks the work on
it with `rig queue block --wake-after`, so OpenRig ends the hold itself.

## Beads

`noosphere beads`, with a `beads` section:

```json
{
  "participant": "my-factory",
  "repo": "example/retry",
  "settings": { "participate": true },
  "beads": {
    "ambassador": "amb",
    "dir": "/path/to/the/project",
    "actor": "noosphere",
    "hold-minutes": 15,
    "poll-secs": 30,
    "on-new-work": "hold"
  }
}
```

Every key and its default is in
[Configuration](../../reference/config.md#beads). Only `ambassador` is
required: the assignee whose issues the ambassador takes
with `bd ready --assignee amb`. That is an agent with the Noosphere tools
(the MCP server), such as a Gas Town crew member or a Claude Code session.
`dir` is where `bd` runs (`bd -C`). The adapter writes as `actor` and labels what it creates `noosphere`, so it never
raises its own issues. `$NOOSPHERE_BD_BIN` names the `bd` executable if it is
not on the PATH.

What it does:

- Every `poll-secs` it lists open and in-progress issues (`bd list --json`).
  The first list only records what is there: work open before the adapter
  started is not new.
- A new issue is a piece of work keyed by the top of its hierarchy, so an
  epic `bd-a3f8` and its children `bd-a3f8.1` are one piece. Gates,
  molecules, messages, events and convoys are Beads' machinery and are left
  alone, as are issues assigned to the ambassador.
- For new work it creates a check issue assigned to the ambassador, saying
  what the work is and how to announce it, and blocks the work on it (`bd dep
  add <work> <check>`), so `bd ready` leaves the work out. The ambassador
  releases it by closing the check (`bd close <check> --reason ...`).
- A blocking dependency never runs out, so the adapter closes the check
  itself after `hold-minutes`.
- With `on-new-work: annotate` it comments on the work instead (`bd comments
  add`) and blocks nothing: for a database other people share.
- Each message the mesh holds for the participant becomes an issue assigned
  to the ambassador, labelled `noosphere-mesh`.

Built against Beads 1.4's documented `--json` output, flat or wrapped in
`{"data": ...}`. It has been tested with a stand-in `bd`, not yet with Beads
itself.

## Claude Code tasks

The `task-created` hook, which `integrations/claude-code/setup-project.sh`
installs with the others. It covers an agent team and a single session's
task list alike. An optional [`claude-tasks`](../../reference/config.md#claude-tasks)
section sets `on-new-work`.

Claude Code documents no format for its task files and no way for another
process to change a task. Its `TaskCreated` hook is the documented gate: a
hook that refuses a task makes Claude Code delete it and hand the reason to
the model. So:

- A task list is one piece of work: the team's (`team_name`), the list named
  by `CLAUDE_CODE_TASK_LIST_ID`, or the session's.
- The first task of a list is refused, with a reason asking the session to
  announce the whole piece of work with `noosphere_publish_intent` (which asks
  the person, as every send from a session does) and create the task again.
  Later tasks of the same list pass.
- If the session's plan already went to the mesh through the plan-mode hook,
  its tasks are steps of that plan and pass.
- With `on-new-work: annotate` nothing is refused; the person is told the mesh
  has not heard of the work.

There is no separate ambassador and nothing to release: the session that
creates the tasks speaks for its team.
