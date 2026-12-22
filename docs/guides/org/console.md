# The org console

On an org node, the console ([Watch the mesh](../watch/console.md#on-an-org-node)
says what it shows) can be opened from other machines by the people your
identity provider signs in, and stays read-only. A person's own console
can't be opened this way: it refuses `--sign-in`, since it shows message
text.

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
domain or a group. Emails and domains are matched only against the token's
`email` claim, never a user name or subject, and only when the provider has not
marked it unverified. A token with no `email_verified` claim counts as
verified, because some providers leave it out for addresses they checked; if
yours lets people set an email it has not checked and omits the claim, allow
by group instead. With nothing in it, nobody gets in.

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
pages. Its sign-ins, refusals and pages opened go to the audit journal
(`"audit"`); where that file is by default is in
[Read the audit journal](../watch/audit.md#where-it-is). `"audit-split"`
(`daily` or `monthly`) gives it a file a day or a month, as
[The audit journal](../../security/audit.md) explains.

Anyone who can reach the public address can knock, so what that costs is
bounded: the same refusal is written to the audit journal once a minute and
at most 20 refusals a minute are written, the rest counted in one line; the
provider's keys are read again at most every 30 seconds, however many
tokens name a key it does not publish; and of 1,000 sign-ins under way the
oldest makes way for a new one, so a flood of starts cannot shut people
out (it can make someone start again).

## Check

- Opening the public address sends you to the provider, and someone `allow`
  doesn't name is refused.
- Each sign-in, refusal, page opened and sign-out is in `audit.jsonl`, as a
  `console` entry.

<strong class="st">Not built.</strong> Roles from groups (member, observer,
admin), with observer replacing `allow`; answering a finding from the
console. See [Not built yet and open questions](../../project/roadmap.md).
