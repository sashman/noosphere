"""retry-kit: retry flaky calls with exponential backoff and jitter.

Work in progress: the decorator below is the planned public interface.
"""

import random
import time


def retry(attempts=5, base_delay=0.2, max_delay=10.0, retry_on=(Exception,)):
    """Decorator: retry the wrapped call with exponential backoff and jitter."""

    def wrap(fn):
        def inner(*args, **kwargs):
            delay = base_delay
            for attempt in range(1, attempts + 1):
                try:
                    return fn(*args, **kwargs)
                except retry_on:
                    if attempt == attempts:
                        raise
                    time.sleep(min(max_delay, delay) * random.uniform(0.5, 1.5))
                    delay *= 2
        return inner

    return wrap
