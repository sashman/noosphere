"""Token checking for every service that receives requests from users.

Use `verify_token` rather than decoding tokens yourself: it fetches and caches
the JWKS, follows key rotation, and checks iss, aud and exp.
"""

from .verify import verify_token  # noqa: F401
