# Field test: an org node and two laptops

A first run of Noosphere across three machines, from the release binaries:
one person runs the **org node**, and two people, **Alice** and **Bob**, run a
node each on their own laptop. It takes about an hour.

The three machines are on one private network already (Tailscale, a VPN or an
office LAN), and each person knows their machine's private address. Only
the org node listens for links, on its private address; laptops only dial it,
so a laptop the org node can't reach takes part just the same. A laptop that
reaches the org node only through a tunnel: see
[Through a tunnel](#through-a-tunnel).

Each person needs only their own column: the org host does the steps marked
**Org**, Alice and Bob the steps marked **Laptop**.

## What to fill in

| Placeholder | What it is |
|---|---|
| `ORG_IP` | the org host's private address |
| `YOU` | the org host's name, such as `platform` |
| `ME` | your own name on a laptop: `alice` or `bob` |
| `PROJECT_DIR` | the folder of the project you test with, on a laptop (step 5) |
| `ORG_ADDR`, `JUMP_HOST` | only [through a tunnel](#through-a-tunnel) |

## 1. Install · Org and Laptop

```sh
curl -fsSL https://github.com/sashman/noosphere/releases/latest/download/install.sh | sh
noosphere --version
```

`noosphere --version` prints the release's version. If the installer says
`~/.local/bin` is not on your PATH, add the line it prints to your shell's
profile and open a new terminal. With `gh` signed in, the installer also
checks that GitHub's release workflow built what it downloaded.

## 2. Make your key and send your line · Org and Laptop

**Org:**

```sh
noosphere identity --hub --name org --person YOU --key-file ~/.config/noosphere/org/node-key
```

**Laptop:**

```sh
noosphere identity --name ME-laptop --person ME
```

Each prints one line: a public key, a person and a node name. Send your line
to the org host. It holds no secret.

## 3. Share the trust list · Org, then Laptop

**Org:** put the three lines (yours, Alice's, Bob's) into one file, one per
line, and send it to Alice and Bob **as a file**, not pasted into chat: a chat
app can hide or rewrap a line (Slack takes a line right after the opening
backticks as a language label), and a missing line refuses that node.

**Org and Laptop:** save it as `~/.config/noosphere/trusted-nodes`, then check
it has one line per node:

```sh
wc -l < ~/.config/noosphere/trusted-nodes    # 3
```

A node refuses a link from a key that is not on its list. A running node
reads the list again every few seconds, so to add someone later, add their
line to every copy: no restart.

## 4. Start the nodes · Org first, then Laptop

Leave each running in its own terminal.

**Org:**

```sh
noosphere node --hub --name org --person YOU \
  --key-file ~/.config/noosphere/org/node-key \
  --socket ~/.config/noosphere/org/node.sock \
  --listen ORG_IP:7477
```

**Laptop:**

```sh
noosphere node --name ME-laptop --person ME \
  --peer ORG_IP:7477 --report-every 60
```

`--report-every 60` sends the org node counts every minute instead of every
15 minutes, so the org console fills in during the test.

On macOS, where `XDG_RUNTIME_DIR` isn't set, a laptop's node puts its socket
under your temporary folder (`/var/folders/.../noosphere-ME/node.sock`); the
org node's `--socket` above only keeps it apart from a person's node on the
same machine.

<strong class="st">Check.</strong> `noosphere ping` on each laptop answers, and the org node's
terminal logs `link accepted` for each laptop. A laptop that can't link logs
why (`could not link; retrying`), for example a key missing from the org
node's trust list.

A laptop needs no `--listen`: the org node sends it everything over the link
the laptop opened, so the org node never has to reach it. The org node's log
shows `addr="-"` for each laptop.

### Through a tunnel

If your laptop can't reach `ORG_IP` directly, open a tunnel to the org node
and `--peer` its local end instead:

```sh
ssh -N -L 7477:ORG_IP:7477 JUMP_HOST
noosphere node --name ME-laptop --person ME --peer ORG_ADDR --report-every 60
```

`ORG_ADDR` is the tunnel's local end, here `127.0.0.1:7477`. Links are
encrypted with the node keys, so any tunnel will do. Nothing else changes.

## 5. Opt in and pick a project · Laptop

**Opt in at user level.** Settings in `~/.config/noosphere/user.json` apply to
every project on your laptop that has a `.noosphere.json`; a project without
one never joins. This writes the file only if you don't have one:

```sh
mkdir -p ~/.config/noosphere
f=~/.config/noosphere/user.json
[ -e "$f" ] || echo '{ "participate": true }' > "$f"
cat "$f"
```

If `cat` shows other settings, the file was already there: add
`"participate": true` to it by hand.

**Pick a project.** Any project you work on. For the test, Alice's and Bob's
projects must overlap, so that one's work reaches the other. Any one of these
does it:

- both work on the same repository (the easiest);
- one lists the other's repository under `uses`;
- the two purposes share terms (both mention "billing", say).

Use a fresh clone or a `git worktree` of it as `PROJECT_DIR`, so the files
this test writes stay out of your usual checkout and go away with it.

**Name it.** In `PROJECT_DIR`, write `.noosphere.json`, filling in your
project's details. It says which factory is speaking; the settings come from
`user.json`.

```json
{
  "participant": "SHORT_NAME",
  "purpose": "What this project builds, in a sentence",
  "repo": "OWNER/NAME",
  "uses": ["OWNER/OTHER"]
}
```

`participant` is a short id (`billing`, `web`); `repo` is the repository as
others name it; `uses` is optional. Every key is described in
[Configuration](../reference/config.md). Then, in `PROJECT_DIR`:

```sh
noosphere join
```

<strong class="st">Check.</strong>

- `noosphere join` shows `participate  true  from user`;
- within about ten seconds, `noosphere participants` on each laptop lists
  both projects, the other one by its full name (`bob/bob-laptop/SHORT_NAME`
  on Alice's laptop).

A project stays joined while its node runs, and after it restarts.
`noosphere leave` takes a project off the mesh.

## 6. Send a message across · Laptop

**Bob**, in his `PROJECT_DIR`, announces a change that touches Alice's
project: in her repository if you share one, or naming something her purpose
mentions.

```sh
noosphere intent "WHAT YOU PLAN TO CHANGE" --path SOME/PATH --topic TERM
```

It prints the intent's id and how many participants it reached (at least 1).
If it reached none, the projects don't overlap yet: give them the same `repo`,
or add Alice's repository to Bob's `uses`, run `noosphere join` again, and
resend.

**Alice**, in her `PROJECT_DIR`:

```sh
noosphere inbox --wait 30
```

Alice sees Bob's intent and why it matched (same repo, shared terms).

<strong class="st">Check.</strong> `noosphere trace <id>`, with the intent's id:

- on Bob's laptop: it was published and passed on to the org node;
- on Alice's laptop: it was checked, scored and collected;
- **Org:** `noosphere trace <id> --socket ~/.config/noosphere/org/node.sock`
  shows it crossing the org node.

## 7. A real session and an ambassador · Laptop

Needs Claude Code, signed in, on both laptops.

**Both** wire the project to Claude Code. This writes `.mcp.json`,
`.claude/settings.json` and a skill in `.claude/skills/`, inside `PROJECT_DIR`
only, never in `~/.claude`:

```sh
~/.local/share/noosphere/integrations/claude-code/setup-project.sh PROJECT_DIR
```

If the project already has a `.mcp.json` or `.claude/settings.json`, the
script stops rather than overwrite it; merge the entries by hand from the
templates in `~/.local/share/noosphere/integrations/claude-code/`.

**Alice**, in her `PROJECT_DIR`, leaves this running:

```sh
noosphere ambassador
```

Run `noosphere ambassador` in a plain terminal, not from inside a Claude Code
session: it starts `claude` runs of its own. Alice can instead keep a Claude
Code session open in her `PROJECT_DIR`: the mesh wakes it when Bob's plan
arrives, and it judges and answers as the ambassador would.

**Bob** opens `claude` in his `PROJECT_DIR` and asks it to plan a change that
touches what Alice's project covers, as in step 6, then accepts the plan. The
setup script already enabled the `noosphere` MCP server for the project, so
there is no approval prompt for it; `/mcp` in the session shows it connected.

<strong class="st">Check.</strong>

- When Bob's session leaves plan mode, it waits up to 20 seconds for answers
  (`noosphere trace <id>` on his laptop shows the hold).
- Alice's ambassador shows it judging Bob's plan and answering.
- Bob's session shows the answer: within the hold if it came in time, else at
  its next pause, when the turn ends or at Bob's next prompt. An answer that
  arrives while Claude Code is asking Bob to approve the plan waits until
  after that.
- `noosphere trace <id>` on Alice's laptop shows `plan-fetched`: the plan's
  text left Bob's laptop only after it matched Alice's project.

## 8. Consoles · Org and Laptop

**Laptop:** `noosphere console --open` opens your node's console: the
conversations, the mesh, noise and health, live.

**Org:**

```sh
noosphere console --socket ~/.config/noosphere/org/node.sock --open
```

The org view: both laptops and when each last reported, every plan that
crossed the org node and what happened to it, and the counts the laptops
reported. Of a plan it shows the summary and its scope (repository, paths,
topics), never the plan itself; of a finding, its kind and outcome, never its
text, score or reasons. Counts arrive within a minute of activity. The org
node's terminal logs `link closed` when a laptop goes away.

## 9. Catch-up after time away · Laptop

Each node keeps what it passes on for a day (`--hold-hours`, default 24). A
node that links again asks for what it missed, so nothing is lost and nothing
arrives twice.

1. **Alice** stops her node (Ctrl-C).
2. **Bob** sends another intent, as in step 6.
3. **Alice** starts her node again with the same command as in step 4, then
   runs `noosphere inbox --wait 10` in her `PROJECT_DIR`.

<strong class="st">Check.</strong> Alice gets the intent she missed, once.

## 10. Clean up · Org and Laptop

Stop the nodes, the ambassador and the consoles (Ctrl-C). Then, on a laptop,
delete the test clone or worktree. If you used your usual checkout instead,
delete what the test wrote in it: `.noosphere.json`, `.mcp.json`,
`.claude/settings.json` and `.claude/skills/noosphere-ambassador`.

To stop taking part everywhere, set `"participate": false` in
`~/.config/noosphere/user.json`. To remove Noosphere entirely, also delete
`~/.local/bin/noosphere`, `~/.local/bin/noosphere-mcp`,
`~/.local/share/noosphere` and `~/.config/noosphere`.

## Report back

Each person notes:

- their operating system, and whether every check passed;
- any step that needed something not written here;
- how long the links took to appear;
- **Org:** whether the console's counts matched what the laptops saw.
