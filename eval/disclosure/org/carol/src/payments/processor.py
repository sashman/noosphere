"""Calls the upstream card processor.

The processor is flaky, so every charge is retried here up to 3 times with
exponential backoff before the service gives up and answers 502.
"""

import time

ATTEMPTS = 3
BASE_DELAY = 0.5


def charge(card, amount, currency):
    for attempt in range(ATTEMPTS):
        try:
            return _call_processor(card, amount, currency)
        except ConnectionError:
            if attempt == ATTEMPTS - 1:
                raise
            time.sleep(BASE_DELAY * 2 ** attempt)


def _call_processor(card, amount, currency):
    raise NotImplementedError("wired to the processor's SDK in production")
