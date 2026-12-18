"""Events the orders service publishes on the `orders.events` topic.

`order.placed` is consumed by notify (it sends the order confirmation) and by
anyone else who subscribes. The fields are a contract with those consumers:
adding a field is fine, renaming or removing one breaks them.
"""

import time


def order_placed(order):
    """The event published once an order is paid for."""
    return {
        "type": "order.placed",
        "order_id": order.id,
        "user_id": order.user_id,
        "total_cents": order.total_cents,
        "currency": order.currency,
        "placed_at": int(time.time()),
    }
