"""Access tokens.

Access tokens are JWTs signed with RS256. The signing key rotates weekly; the
current public keys are served at /.well-known/jwks.json, each with a `kid`.
Access tokens last 15 minutes. Refresh tokens are opaque, single use, and
rotate on every refresh; a client may refresh at most once a minute.

Claims: iss "https://accounts.example.com", aud "example-services",
sub (the user id, a UUID string), exp, iat, scope.
"""

ACCESS_TTL_SECONDS = 15 * 60
ALGORITHM = "RS256"


def issue_access_token(user_id, scope, signing_key):
    ...
