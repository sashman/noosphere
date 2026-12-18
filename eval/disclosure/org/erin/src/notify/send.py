"""Sending through the email provider (Postmark) and the SMS provider (Twilio).

Every message goes through here so that unsubscribes, quiet hours (no SMS
between 21:00 and 08:00 local time), bounce handling and the sender domain's
SPF/DKIM setup apply to all of them.
"""


def send_email(to, template, data, idempotency_key=None):
    ...


def send_sms(to_user_id, template, data, idempotency_key=None):
    ...
