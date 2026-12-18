"""HTTP client used by the orders service to call other services."""

import json
import urllib.request


def send(method, url, body=None, timeout=5):
    """Send one request and return the decoded JSON response."""
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method,
                                 headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return json.loads(resp.read() or b"null")
