# The org console

`noosphere console` serves on 127.0.0.1 only, behind a token in its address.
On an org node, it can instead be opened from other machines, by the people
your identity provider signs in. It shows what crossed the org node (plans'
summaries, repos and paths, the kinds of findings, counts from people's
nodes), never a finding's text or a plan itself, and stays read-only. A person's own console can't
be opened this way: it refuses `--sign-in`, since it shows message text. The
views themselves are described in [Watch the mesh](../watch/console.md).

Write the console's sign-in settings, for example
`/etc/noosphere/console.json`, and pick one way to sign people in.

## Option 1: the console signs people in itself

Register a web client at the provider
with the redirect URI `https://noosphere.example.com/callback`:

```json
{
  "listen": "127.0.0.1:7720",
  "public-url": "https://noosphere.example.com",
  "oidc": {
    "issuer": "https://login.example.com/realms/acme",
    "client-id": "noosphere-console",
    "client-secret-file": "console-secret"
  },
  "allow": { "groups": ["platform"], "domains": [], "emails": [] }
}
```

It uses the authorization code flow with PKCE and checks the ID token's
signature, issuer, audience, expiry and nonce. A sign-in lasts 8 hours
(`session-hours`), in memory: restarting the console signs everyone out.
`/sign-out` ends it early. Leave out `client-secret-file` for a public client,
or set `$NOOSPHERE_CONSOLE_CLIENT_SECRET`.

## Option 2: a sign-in proxy signs people in

If the organisation already puts internal
tools behind a proxy, let it do the sign-in. The console checks the signed
token the proxy attaches to every request, against the proxy's published keys.
An identity header on its own (an email in a header) is never trusted.

```json
{
  "listen": "127.0.0.1:7720",
  "public-url": "https://noosphere.example.com",
  "proxy": {
    "header": "Cf-Access-Jwt-Assertion",
    "issuer": "https://acme.cloudflareaccess.com",
    "audience": "<the application's AUD tag>",
    "jwks-uri": "https://acme.cloudflareaccess.com/cdn-cgi/access/certs"
  },
  "allow": { "domains": ["acme.example"] }
}
```

| Proxy | `header` | `issuer` | `jwks-uri` |
|---|---|---|---|
| Cloudflare Access | `Cf-Access-Jwt-Assertion` | `https://<team>.cloudflareaccess.com` | `https://<team>.cloudflareaccess.com/cdn-cgi/access/certs` |
| Google IAP | `X-Goog-Iap-Jwt-Assertion` | `https://cloud.google.com/iap` | `https://www.gstatic.com/iap/verify/public_key-jwk` |
| Pomerium | `X-Pomerium-Jwt-Assertion` | your Pomerium address | `<address>/.well-known/pomerium/jwks.json` |
| oauth2-proxy (`--pass-authorization-header`) | `Authorization` | your provider's issuer | from the provider's discovery |

AWS's load balancer signs its header in a form of its own, and Tailscale Serve
sends unsigned headers, so neither works yet.

Both ways take `groups-claim` (default `groups`) and `jwks-uri` if the keys are
not in the issuer's discovery document; the built-in sign-in also takes
`scopes` (default `openid profile email`).

## Who may look

`allow` admits anyone matching one entry: an email, an email
domain (an email counts unless the provider marks it unverified) or a group. With
nothing in it, nobody gets in.

## Run it

On the org node's machine:

```sh
noosphere console --sign-in /etc/noosphere/console.json
# The org console is at https://noosphere.example.com (listening on 127.0.0.1:7720).
```

If the org node runs on a socket of its own, add the same `--socket`. On a
node not run with `--hub`, `--sign-in` is refused.

Put your TLS proxy in front of `listen`. The console answers only requests
whose `Host` is the public address's, and refuses requests from other sites'
pages. Its audit entries go to `audit.jsonl` next to this file by default
(`"audit"`), which is the org node's own when both settings files sit in the
same folder. See [Read the audit journal](../watch/audit.md).

## Check

- Opening the public address sends you to the provider, and someone `allow`
  doesn't name is refused.
- Each sign-in, refusal, page opened and sign-out is in `audit.jsonl`, as a
  `console` entry.

<strong class="st">Not built.</strong> Roles from groups (member, observer,
admin), with observer replacing `allow`; answering a finding from the
console. See [Not built yet and open questions](../../project/roadmap.md).
