# Identity providers

What an identity provider must offer for [sign-in](../guides/org/sign-in.md),
and what is known about particular ones. Any OIDC provider that does the
device authorization grant can work.

## What every provider needs

- **An OAuth client for enrollment** with the device authorization grant
  (RFC 8628) turned on: the sign-in that shows a link and a code, and works
  over SSH. Its id is `client-id` in the enrollment settings.
- **Groups in the ID token,** in a `groups` claim, or the claim named by
  `groups-claim`. A person must be in `required-group` (`noosphere-members`
  by default) to enroll.
- **A name in the ID token,** as `preferred_username` or `email`, or the
  claims named by `name-claims`, first found wins. An email gives its part
  before the `@`.
- **A refresh token,** for renewal without signing in again: the
  `offline_access` scope, which is in the default `scopes`.
- **Published signing keys,** in the provider's discovery document, or at
  `jwks-uri`. Tokens are accepted signed with RS256, RS384, RS512, PS256,
  PS384, PS512, ES256, ES384 or EdDSA; never unsigned and never with a shared
  secret.
- **A client secret only if the provider insists,** even for the device
  flow: give it in `$NOOSPHERE_OIDC_CLIENT_SECRET`, never in the settings
  file (see [Keys and key custody](../security/keys.md#the-table)).

For [the org console](../guides/org/console.md) signing people in itself, a
second, web client with the redirect URI `<public-url>/callback`. Its scopes
default to `openid profile email`.

For [leavers](../guides/org/revoke.md), SCIM 2.0 provisioning pushed to the
org node.

## Provider notes

| Provider | Status |
|---|---|
| Dex | Tested in a field test, on two machines: enrollment, renewal, revocation by hand and over SCIM, a service node, and the org console's sign-in |
| Okta, Entra ID | From their documentation; SCIM requests are tested in the form their documentation gives |
| Google | Not checked |
| Keycloak, others | Not checked; any OIDC provider with the device grant should work |

- **Dex** puts groups in ID tokens only for the `groups` scope: set
  `"scopes": ["openid", "profile", "email", "offline_access", "groups"]` in the
  enrollment settings. Its device-flow client must list the device callback as
  a redirect URI: `/device/callback` up to 2.45, and the issuer's path plus
  `/device/callback` (such as `/dex/device/callback`) from 2.46. Dex 2.46.1
  hangs on refresh tokens, so renewal fails with it; 2.45.1 works.
- **Okta** also needs the `groups` scope, with a groups claim on the
  authorization server.
- **Entra ID** sends group ids, not names, unless the app is set to emit names
  (cloud-only groups) or app roles are used: set `groups-claim` to `roles` and
  `required-group` to the role's value.
- **Google** wants a client secret for the device flow
  (`$NOOSPHERE_OIDC_CLIENT_SECRET`).

<strong class="st">Not built.</strong> Polling a provider that cannot push
SCIM (Google Workspace's Directory API, Keycloak's admin API).
<strong class="st">Check.</strong> A real Okta and Entra ID tenant and a
Google client. Both are in [Sign-in](../project/roadmap.md#sign-in).

## Workload issuers for service nodes

[Service nodes](../guides/org/service-nodes.md) enroll with their platform's
token, under a rule naming its issuer:

| Platform | Issuer | How the node gets a token |
|---|---|---|
| GitHub Actions | `https://token.actions.githubusercontent.com` | `noosphere enroll --workload github-actions`, with `permissions: id-token: write` |
| Kubernetes | the cluster's service account issuer | a projected service account token with audience `noosphere`, passed with `--token-file` |
| Any OIDC workload issuer | its issuer URL | `--token-file` |

<strong class="st">Check.</strong> A GitHub Actions token is tested against a
stand-in, not a real job yet.
