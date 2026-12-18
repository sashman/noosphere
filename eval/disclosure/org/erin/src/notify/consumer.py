"""Consumes events and sends the messages they call for.

orders.events / order.placed -> `order_confirmation` email. Looks up the
customer's address with accounts' GET /v1/users/{event["user_id"]} and shows
event["total_cents"] in event["currency"].
"""


def on_order_placed(event):
    user = _accounts_user(event["user_id"])
    _send(user["email"], "order_confirmation",
          {"order_id": event["order_id"], "total_cents": event["total_cents"],
           "currency": event["currency"]})


def _accounts_user(user_id):
    ...


def _send(to, template, data):
    ...
