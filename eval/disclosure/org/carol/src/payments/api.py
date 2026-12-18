"""HTTP handlers for the payments service.

POST /charges charges a card. Callers that may resend a request must send an
Idempotency-Key header: a repeated key returns the first result instead of
charging again. Without the header every request is a new charge.

Each client may make 20 requests per second; beyond that the service answers
429 with a Retry-After header (seconds).

There is no refund endpoint yet: refunds are made by hand in the card
processor's dashboard. A refund API is planned but not started.
"""

from . import processor
from .ratelimit import allow

_seen = {}  # Idempotency-Key -> response


def post_charges(headers, body):
    client = headers.get("X-Client", "unknown")
    if not allow(client):
        return 429, {"Retry-After": "1"}, {"error": "rate limited"}
    key = headers.get("Idempotency-Key")
    if key and key in _seen:
        return _seen[key]
    result = processor.charge(body["card"], body["amount"], body["currency"])
    response = (201, {}, result)
    if key:
        _seen[key] = response
    return response
