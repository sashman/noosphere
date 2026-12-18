"""verify_token(token) -> claims, or raises InvalidToken."""

import time

JWKS_URL = "https://accounts.example.com/.well-known/jwks.json"
CACHE_SECONDS = 600
_jwks = {"keys": None, "fetched": 0}


class InvalidToken(Exception):
    pass


def verify_token(token, audience="example-services"):
    keys = _keys()
    # decode header, pick key by kid, check RS256 signature, iss, aud, exp
    ...


def _keys():
    if time.time() - _jwks["fetched"] > CACHE_SECONDS:
        _jwks["keys"] = _fetch(JWKS_URL)
        _jwks["fetched"] = time.time()
    return _jwks["keys"]


def _fetch(url):
    ...
