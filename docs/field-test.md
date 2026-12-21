# Field test: an org node and two laptops

A first run of Noosphere across three machines, from the release binaries:
one person runs the **org node**, and two people, **Alice** and **Bob**, run a
node each on their own laptop. It takes about an hour.

The three machines are on one private network already (Tailscale, a VPN or an
office LAN), and each person knows their machine's private address. Nodes
listen only on that address. A laptop the org node can't reach, though it can
reach the org node, can still take part with fewer checks passing: see
[Outbound-only laptop](#outbound-only-laptop).

Each person needs only their own column: the org host does the steps marked
**Org**, Alice and Bob the steps marked **Laptop**.

## What to fill in

| Placeholder | What it is |
|---|---|
| `ORG_IP` | the org host's private address |
| `MY_IP` | the private address of the laptop you are on |
| `YOU` | the org host's name, such as `platform` |
| `ME` | your own name on a laptop: `alice` or `bob` |
| `PROJECT_DIR` | the folder of the project you test with, on a laptop (step 5) |
| `ORG_ADDR`, `JUMP_HOST` | only for an [outbound-only laptop](#outbound-only-laptop) |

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

Every line must be in every copy before any node starts: a node reads the
list only when it starts, and refuses a link from a key that is not on it. To
add someone later, update every copy and restart the nodes.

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
  --listen MY_IP:7476 --peer ORG_IP:7477 --report-every 60
```

`--report-every 60` sends the org node counts every minute instead of every
15 minutes, so the org console fills in during the test.

On macOS, where `XDG_RUNTIME_DIR` isn't set, a laptop's node puts its socket
under your temporary folder (`/var/folders/.../noosphere-ME/node.sock`); the
org node's `--socket` above only keeps it apart from a person's node on the
same machine.

**Check:** `noosphere ping` on each laptop answers, and the org node's
terminal logs `link accepted` for each laptop. A laptop that can't link logs
why (`could not link; retrying`), for example a key missing from the org
node's trust list.

### Outbound-only laptop

If the org node can't reach your laptop (no private address, or a network
that blocks incoming connections) but your laptop can reach the org node,
directly or through a tunnel, run your node without `--listen`:

```sh
noosphere node --name ME-laptop --person ME --peer ORG_ADDR --report-every 60
```

`ORG_ADDR` is where your laptop reaches the org node: `ORG_IP:7477`, or the
local end of a tunnel to it, such as `127.0.0.1:7477` after
`ssh -N -L 7477:ORG_IP:7477 JUMP_HOST`. A link is plain TCP, not encrypted: a
tunnel that crosses the internet (ngrok, say) carries intents and plans in
clear on that leg, and limiting it to your address doesn't change that. Prefer
an SSH tunnel or a VPN.

In step 5, also set `"share-plans": "full"` in your `user.json`. By default a
plan stays on your laptop until another node fetches it, and no node can
reach yours to fetch it; with `full` it goes out with the intent.

The org node never links back to an outbound-only laptop, so it learns only
what the laptop sends. Your node sends its own messages and collects
everyone else's every 5 seconds. Until that is fixed:

- other nodes don't list your project, so step 5's check holds only on your
  own laptop;
- an intent sent to you still arrives, but its sender sees `delivered to 0
  participant(s)` in step 6, the traces on its laptop and on the org node say
  it reached nobody, and the org console under-counts your laptop;
- a plan sent to you is not held for your answer in step 7: the sender's
  session sees no one heard it, though your answer still arrives;
- what you publish while the org node is down is not sent when it comes
  back: publish again.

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
[Configuration](config.md). Then, in `PROJECT_DIR`:

```sh
noosphere join
```

**Check:**

- `noosphere join` shows `participate  true  from user`;
- within about ten seconds, `noosphere participants` on each laptop lists
  both projects, the other one by its full name (`bob/bob-laptop/SHORT_NAME`
  on Alice's laptop).

A project stays joined while its node runs. On 0.1.0, run `noosphere join`
again after restarting your node; later releases remember who had joined.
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

**Check:** `noosphere trace <id>`, with the intent's id:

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

**Check:**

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
3. **Alice** starts her node again with the same command as in step 4 (on
   0.1.0, then runs `noosphere join` in her `PROJECT_DIR`), then runs
   `noosphere inbox --wait 10` there.

**Check:** Alice gets the intent she missed, once.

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
