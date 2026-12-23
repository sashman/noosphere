# Join your organisation's org node

Your organisation runs an org node: one node that links everyone's machines,
so your projects hear your colleagues' factories and theirs hear yours. This
page links the node on your machine to it. Your projects don't change: they
still talk only to the node on your own machine.

There are two ways your node can be trusted, and your admin tells you which:

- **Sign-in** (Path A). You sign in with your organisation's identity
  provider, and the org node gives your node a certificate.
- **Trust list** (Path B). You and the org node list each other's keys in a
  file.

## What you need from your admin

- **The org node's address**, as `host:port`, such as `org.example.com:7477`.
  It is on a private network; you may need the VPN or tailnet it is on.
- With sign-in: **the organisation's public key**, one line ending in
  `organisation`. Your node uses it to tell the real org node from an
  impostor before it sends your sign-in to it.
- Without sign-in: **the trust list**, a file with one line per node (the
  org node's line ends in `org`). Your admin will also want your node's line
  in return.

## 1. Install

Follow [Install](install.md), then check:

```sh
noosphere --version
```

Ask your admin which version the org node runs. Yours need not match
([Which versions link](../guides/nodes/upgrade.md#which-versions-link)), but
you get the fewest surprises on the same one.

## 2. Path A: sign in

Save the organisation's key where every `noosphere` command looks for it:

```sh
mkdir -p ~/.config/noosphere
echo '<the line from your admin>' > ~/.config/noosphere/org-ca
```

(To keep it elsewhere, add `--org-ca <file>` to both commands below.)

Enroll your node. It is named after your machine's host name unless you give
`--name`:

```sh
noosphere enroll --org org.example.com:7477 --name alice-laptop
```

It opens your browser at the provider's sign-in page; over SSH, add
`--no-browser` and open the link yourself:

```
Sign in at https://login.example.com/device
and enter the code ABCD-EFGH if asked. Waiting…
Saved the certificate in /home/alice/.config/noosphere/node-key.cert.
Node alice-laptop (belongs to alice), key ImSUwcPG/17c4TzRong9+ZOc8iZwBQVbs3lh2+Ng7v4
Groups: noosphere-members
Its participants read as alice/alice-laptop/<participant>.
Valid for 7 days more.
Signed by an organisation key in /home/alice/.config/noosphere/org-ca.
Run the node with --trust-source idp (restart it if it runs) to link with it.
```

Then run the node, linked to the org node:

```sh
noosphere node --name alice-laptop --peer org.example.com:7477 --trust-source idp
```

The node logs `linked` with the org node's name. Your name on the mesh comes
from the certificate, not from `--person`. The node renews its certificate by
itself, without signing in again, while it keeps running. More in
[Sign-in and enrollment](../guides/org/sign-in.md).

## 2. Path B: trust list

Make your node's key and print its line:

```sh
noosphere identity --name alice-laptop --person alice
# ImSUwcPG/17c4TzRong9+ZOc8iZwBQVbs3lh2+Ng7v4 alice alice-laptop
```

The key pair is in `~/.config/noosphere/node-key`; only the public half is in
the line. Names use ASCII letters, digits, `-`, `_` and `.`: an email address
is not a person name, so `--person alice@example.com` is refused. Without
`--person` your login name is used, up to any `@`, and the command says if
it had to change it. The node name must be unique across your organisation's
whole list, so put your name in it, as in `alice-laptop`, rather than a bare
`laptop` someone else may also use. Send the line to your admin, who adds it to the org node's list.

Save the trust list your admin sent you as `~/.config/noosphere/trusted-nodes`.
It holds every node's line, not only the org node's
([why](run-org-node.md#3-collect-the-trust-list)). Count the lines against
what your admin says; a line lost in copying is a node you won't hear.

Then run the node, linked to the org node:

```sh
noosphere node --name alice-laptop --person alice --peer org.example.com:7477
```

Your node only dials out; it needs no `--listen`. If the org node does not
list your key yet, your node logs that the link was refused (`untrusted
key`) and links by itself as soon as the org node's list changes. When your
admin sends a new list, replace the file: the node reads it again every 5
seconds. More in [Run nodes](../guides/nodes/linking.md).

## 3. Keep the node running

The node runs in the foreground until you stop it. To have it start with your
session, run it under your own service manager.

<strong class="st">Not built.</strong> A service unit the node installs for
itself (systemd, launchd).

On Linux, a systemd user unit, saved as
`~/.config/systemd/user/noosphere-node.service`:

```ini
[Unit]
Description=Noosphere node
After=network-online.target

[Service]
ExecStart=%h/.local/bin/noosphere node --name alice-laptop --peer org.example.com:7477 --trust-source idp
Restart=on-failure

[Install]
WantedBy=default.target
```

Use the `noosphere node` command from your path, A or B. Then:

```sh
systemctl --user daemon-reload
systemctl --user enable --now noosphere-node
journalctl --user -u noosphere-node -f      # its log
```

[`noosphere upgrade`](../guides/nodes/upgrade.md) works under systemd too.

On macOS, write a launchd agent that runs the same command, with `KeepAlive`
set. <strong class="st">Check.</strong> The node's socket is found through
`$XDG_RUNTIME_DIR` or, without it, the temporary folder and `$USER`; if
`noosphere ping` in a terminal can't find a node started by launchd, set
`NOOSPHERE_SOCKET` to the same path for both.

## 4. Opt a project in

In each project that should take part, write a `.noosphere.json` with
`"settings": { "participate": true }`, as in
[Try it on one machine](one-machine.md), then run `noosphere join` there. To
wire in a coding session, see [Connect a factory](../guides/connect/choose.md).

A project that does not opt in sends and receives nothing. Your node still
links, and the org console lists it as linked with nobody taking part.

## 5. Check it worked

```sh
noosphere ping
# node is running at /run/user/1000/noosphere/node.sock (noosphere 0.6.0, protocol 1)
noosphere participants
```

Within about ten seconds of linking, `participants` lists your colleagues'
projects with their full names, `person/node/participant`, such as
`bob/desk/checkout`.

Then send a probe that reaches the org node without bothering anyone. In a
scratch folder, give it a purpose and repo nobody else has:

```sh
mkdir -p /tmp/probe && cd /tmp/probe
cat > .noosphere.json <<'EOF'
{ "participant": "probe", "purpose": "Link check, ignore", "repo": "alice/link-check",
  "settings": { "participate": true } }
EOF
noosphere intent "Link check, ignore"
noosphere trace <the intent's id>
noosphere leave
```

The trace should include `passed on to org`: the org node took it, and each
node it passed it to ran its own check. `reached nobody` is what you want
here. To see a probe arrive on another machine, publish it with a colleague's
repo and ask them to run `noosphere inbox` in their project.

## What leaves your machine

By default another machine receives an intent's summary, repo, paths and
topics. The plan itself is fetched only by a machine where someone matched,
and `"share-plans": "never"` keeps it home. Every 15 minutes in which your
projects did something, your node sends the org node counts from its
journal, with no message ids and no text. The full account is in
[What leaves your machine](../security/what-leaves.md).

## When it goes wrong

- **The link is refused with `untrusted key`** (in your node's log, and as
  `link refused: untrusted key` in the org node's). Path B: the org node does not list your key yet, or lists it under another
  name; check that `--name` and `--person` match the line you sent. Path A:
  your certificate expired or was revoked.
- **`noosphere cert show ~/.config/noosphere/node-key.cert` says `Expired`,
  or the node stops linking after a week.** The certificate ran out because the node was not running to renew it.
  `noosphere enroll --renew` renews it with the saved refresh token, without
  signing in. If that fails, run `noosphere enroll --org org.example.com:7477`
  again and restart the node.
- **`enroll` says `the org node's certificate: not signed by the
  organisation's key`, or `the org node shows no certificate of its own`.** `org-ca` doesn't hold your organisation's key, or
  the org node isn't set up for sign-in yet. Ask your admin.
- **`node name laptop belongs to bob`.** Someone else enrolled that name. Pick
  another `--name` and enroll again.
- **`node name laptop is listed twice`.** Path B: two lines in the trust list
  use one node name, even for different people. A node refuses to start with
  that list, and a running node keeps the list it had until it is fixed (it
  says so in `noosphere participants` and the console's Health view). One of
  the two nodes needs another `--name` and a new line; `noosphere trust check
  <file>` checks the list.
- **The org node logs that your node needs `noosphere 0.2 or newer`.** Run
  `noosphere upgrade`; see [Upgrade](../guides/nodes/upgrade.md).

## Before you go wider

Before you opt in projects that hold anything sensitive, read
[What leaves your machine](../security/what-leaves.md) and, for a team, the
[Security review checklist](../security/checklist.md).
