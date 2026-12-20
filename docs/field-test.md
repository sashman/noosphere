# Field test: an org node and two laptops

A first run of Noosphere across three machines, from the release binaries:
one person runs the **org node**, and two people, **Alice** and **Bob**, run a
node each on their own laptop. It takes about an hour.

The three machines are on one private network already (Tailscale, a VPN or an
office LAN), and each person knows their machine's private address. Nodes
listen only on that address.

Each person needs only their own column: the org host does the steps marked
**Org**, Alice and Bob the steps marked **Laptop**.

## What to fill in

| Placeholder | What it is |
|---|---|
| `ORG_IP` | the org host's private address |
| `MY_IP` | the private address of the laptop you are on |
| `YOU` | the org host's name, such as `platform` |
| `ME` | your own name on a laptop: `alice` or `bob` |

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
line, and send that file to Alice and Bob.

**Org and Laptop:** save it as `~/.config/noosphere/trusted-nodes`.

Every line must be in every copy before any node starts: a node reads the
list only when it starts, and refuses a link from a key that is not on it.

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

**Check:** `noosphere ping` on each laptop answers, and the org node's
terminal logs `link accepted` for each laptop.

## 5. One project each · Laptop

Both projects name the same repository, so their work overlaps.

**Alice:**

```sh
mkdir -p ~/nsp-test/payments && cd ~/nsp-test/payments
cat > .noosphere.json <<'EOF'
{ "participant": "payments", "purpose": "Payments service: refunds and retries",
  "repo": "acme/demo", "settings": { "participate": true } }
EOF
noosphere join
```

**Bob:**

```sh
mkdir -p ~/nsp-test/checkout && cd ~/nsp-test/checkout
cat > .noosphere.json <<'EOF'
{ "participant": "checkout", "purpose": "Checkout web app: cart and payment pages",
  "repo": "acme/demo", "settings": { "participate": true } }
EOF
noosphere join
```

**Check:** within about five seconds, `noosphere participants` on each laptop
lists both projects, the other one by its full name
(`bob/bob-laptop/checkout` on Alice's laptop).

## 6. Send a message across · Laptop

**Bob**, in `~/nsp-test/checkout`:

```sh
noosphere intent "Add retry with backoff to refund calls" --path src/refunds --topic refund
```

It prints the intent's id and how many participants it reached (at least 1).

**Alice**, in `~/nsp-test/payments`:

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

**Both**, wiring the project to Claude Code (this writes `.mcp.json`,
`.claude/settings.json` and a skill inside the project folder only):

```sh
~/.local/share/noosphere/integrations/claude-code/setup-project.sh ~/nsp-test/payments   # Alice
~/.local/share/noosphere/integrations/claude-code/setup-project.sh ~/nsp-test/checkout   # Bob
```

**Alice**, in `~/nsp-test/payments`, leaves this running:

```sh
noosphere ambassador
```

**Bob** opens `claude` in `~/nsp-test/checkout` and asks it to plan a change
that touches refunds, for example: "Plan adding retry with backoff to the
refund calls in src/refunds." When Claude Code asks to approve the
`noosphere` MCP server, Bob answers it.

**Check:**

- Alice's ambassador terminal shows it judging Bob's plan and answering.
- Bob's session shows the answer at its next pause.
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
reported. It never shows a message's text. Counts arrive within a minute of
activity.

## 9. Catch-up after time away · Laptop

1. **Alice** stops her node (Ctrl-C).
2. **Bob** sends another intent, as in step 6.
3. **Alice** starts her node again with the same command as in step 4, then
   runs `noosphere inbox --wait 10` in `~/nsp-test/payments`.

**Check:** Alice gets the intent she missed.

## 10. Clean up · Org and Laptop

Stop the nodes, the ambassador and the consoles (Ctrl-C), then:

```sh
rm -rf ~/nsp-test
```

To remove Noosphere entirely, also delete `~/.local/bin/noosphere`,
`~/.local/bin/noosphere-mcp`, `~/.local/share/noosphere` and
`~/.config/noosphere`.

## Report back

Each person notes:

- their operating system, and whether every check passed;
- any step that needed something not written here;
- how long the links took to appear;
- **Org:** whether the console's counts matched what the laptops saw.
