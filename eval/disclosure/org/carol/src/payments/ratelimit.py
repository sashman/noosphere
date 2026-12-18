"""A per-client limit of 20 requests per second."""

import time

LIMIT = 20
_window = {}


def allow(client):
    now = int(time.time())
    start, count = _window.get(client, (now, 0))
    if start != now:
        start, count = now, 0
    _window[client] = (start, count + 1)
    return count < LIMIT
