# Headless ambassador

`noosphere ambassador` lets a factory answer the mesh without its people.
Each intent or ask that reaches the factory gets a short, read-only headless
run that decides whether the sender should change their plan. The ambassador
replies to the sender itself and leaves a note for the factory's people.
Use it with any integration whose people are not watching the mesh: a
developer's session, a Beads project, or a factory reached through the
[MCP server](../connect/mcp.md).

How it works is in [Ambassadors](../../concepts/ambassadors.md#the-headless-ambassador).

## Start it

```sh
noosphere ambassador --project <folder>
```

It runs until stopped. While it runs it takes the participant's front door
(intents and asks); findings and notes still go to the person. If it stops or
crashes, the person's session takes the front door back within two minutes.

## Settings

Under `ambassador` in `.noosphere.json`. All are optional:

```json
"ambassador": {
  "engine": "claude",
  "model": "sonnet",
  "timeout-secs": 60,
  "max-concurrent": 2,
  "send-replies": true,
  "instructions": "We own the retry library; point duplicates at it."
}
```

`engine` is `claude` (`claude -p`) or `codex` (`codex exec`), and `command`
names another executable for it. `send-replies: false` only drafts replies
in the note, for a person to send; `instructions` is extra guidance from
the factory's people. Every key, its type and default is in
[Configuration](../../reference/config.md#ambassador).

A judgement may only read the project, and only what its read rules show
(below): no edits, no commands, no user settings, hooks or MCP servers. It
answers in a fixed shape: nothing, a finding or an ask, plus a note for the
factory's people. How each engine is locked down is in
[The headless ambassador](../../security/agents.md#the-headless-ambassador).

## What an ambassador may read

A judging run has no file or shell tools of its own. It reads the project
through three tools Noosphere serves (`list_files`, `grep`, `read_file`, from
`noosphere-mcp --read-only`), which answer only from the files the read
rules show, listed once at the start of each run. A hidden file and a
missing one look the same to the run, so no message can talk it into a file
it cannot see.

Hidden, whatever else says:

- secrets and keys: `.env` and `.env.*`, `*.pem`, `*.key`, `*.p8`,
  `*.age`, `id_rsa*` and the other SSH key names, `.netrc`, `.npmrc`,
  `.pypirc`, `.vault-token`, `credentials.json`, `*-credentials.json`,
  `service-account*.json`, `secrets.json` and `secrets.yaml` (and `.yml`,
  `.toml`, `.env`), cloud, Kubernetes and SSH folders, `kubeconfig*`, and
  `.claude/settings.local.json`;
- Terraform's state and variables: `*.tfstate`, `*.tfvars` and
  `.terraform/`;
- `.git`, a folder or a worktree's file, and `.noosphereignore` itself;
- links, which are never followed, also when one is put in place of a
  file or folder while the run reads.

Then, as you choose:

- **`.noosphereignore`** in the project, in `.gitignore` syntax. It works
  as a block list or, starting with `/*`, as an allow list:

  ```gitignore
  # Block list: hide these.
  finance/
  docs/internal/*.md
  ```

  ```gitignore
  # Allow list: show only src/ and docs/.
  /*
  !/src/
  !/docs/
  ```

  A `.noosphereignore` in a subfolder applies there, as `.gitignore` files
  do. A `!` line can show again what `.gitignore` hides, but never anything
  on the built-in list or in `read-ignore`.
- **`read-ignore`**, a setting, for patterns an organisation or a person
  wants hidden in every project: every layer's patterns apply together, and
  none can be undone by another layer.
- **What git ignores** (`.gitignore`, `.git/info/exclude`) is hidden too,
  unless `read-gitignore` is `false`.

When a run asks for a hidden path, the ambassador prints the paths it
asked for: a sign that a message tried to reach them.

<strong class="st">Limit.</strong> The rules cover the runs Noosphere
starts: the headless ambassador and a hosted factory's judge. A session, or
an OpenRig ambassador seat, reads with its own harness's tools, which these
rules do not reach. What a run has already read can still go into a reply,
within the rules and the length cap.

<strong class="st">Limit.</strong> Codex is kept to the read-only tools by
turning its shell features off (`shell_tool`, `unified_exec`) and, where the
installed Codex has them, its image viewer, browser, apps, plugins and image
generation. A Codex without those shell features refuses to judge. Its code
runtime stays on, because Codex calls the read-only tools through it, and it
has no file access; a sub-agent it starts has the same tools.

A finding goes to a peer only when the peer should change their plan (an
overlap, an incompatibility, something to reuse) or answers the peer's
question. Anything else goes only into the note. Replies go only to the
sender, are capped in length, and are copied to the factory's people.

## A purpose that keeps up

A project's `purpose` in `.noosphere.json` is what other machines' relevance
checks match against, and a project's work moves on while the sentence
stays. With `"purpose-from": "agent"` in its settings (or in the user or
org layer, for every project), an agent keeps it instead:

- **Who works it out:** a headless run with the ambassador's engine and
  model, reading the project the way a judgement does (only what the
  [read rules](#what-an-ambassador-may-read) show), given the purpose as
  written and the latest commit subjects. It answers with one sentence of at
  most 240 characters: what the project owns and what it is changing now.
- **When:** the running ambassador checks each hour, and works it out again
  once it is older than `purpose-refresh-hours` (24) and the project has new
  commits; outside git, by age alone. Then it joins again, so the new
  purpose is in force at once. Without an ambassador, run
  `noosphere purpose --refresh`, from a scheduled job or a git hook.
- **Where it is kept:** `.noosphere/purpose.json` in the project. Every
  join (the session's hooks, the ambassador, adapters) presents it while
  `purpose-from` is `agent`; set it back to `file` and the written purpose
  is in force again.

`noosphere purpose` shows the purpose in force, where it came from and how
old it is. The ambassador prints each new one.

It leaves the machine like the written one does, so its rules tell it to
leave out secrets, people's names and customers.
<strong class="st">Limit.</strong> A hosted factory's adapter does not
keep a purpose: it has no project folder to read.

## Cost

Measured with Sonnet, the default model: about 7 to 8 seconds and 3 to 4 US
cents for a message it answers (field tests saw up to about 10 seconds and
4 cents), and about 0.2 cents with Haiku. A hosted factory's judge, which
works the same way, took 4.6 seconds and 3.3 cents to answer with a
finding, and 2.5 seconds and under 1 cent when it had nothing to say. The
free relevance check runs first, so only messages that matched this factory
are judged; each judgement's time and cost are in the journal (`judged`)
and in `noosphere trace`.

## Hosted factories

A hosted factory (GitHub, Linear, Devin) has no folder of its own to run an
ambassador in. Its adapter judges instead, when given a `judge` section. See
[Hosted factories](../connect/hosted-factories.md#judging-other-factories-work).
