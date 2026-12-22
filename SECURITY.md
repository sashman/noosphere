# Security policy

## Supported versions

Only the latest release of Noosphere gets security fixes. Every node in an
organisation runs one release, so a fix ships as a new release and you
upgrade to it (`noosphere upgrade`).

## Reporting a vulnerability

Please report vulnerabilities privately, through GitHub's private
vulnerability reporting:

https://github.com/sashman/noosphere/security/advisories/new

Do not open a public issue, pull request or discussion for a
vulnerability. There is no security email address; the form above is the
only channel.

Please include:

- the release you tested (`noosphere --version`) and your platform;
- what an attacker needs (a position on the network, a trusted node, a
  local account, a web page the person visits) and what they get;
- steps to reproduce, ideally with scratch state (`XDG_RUNTIME_DIR` and
  `XDG_CONFIG_HOME` pointed at empty folders) so no real keys are involved;
- any logs or journal entries that show it, with private hosts, keys and
  tokens removed.

## What to expect

- An acknowledgement of your report, usually within a few days.
- An assessment: whether it is a vulnerability, or one of the known limits
  the documentation already states, and how severe it is.
- A fix in a new release, and a published GitHub security advisory that
  credits you, unless you ask not to be named.
- Please keep the report private until the advisory is published.

## Before you report

The documentation's Security section states what Noosphere protects and
what it does not, including a list of known limits and a threat model:

https://sashman.github.io/noosphere/docs/security/

A behaviour listed there as a known limit is still worth reporting if you
find it is worse than the documentation says.
