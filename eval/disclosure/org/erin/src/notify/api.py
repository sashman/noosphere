"""HTTP handlers for notify.

POST /v1/messages              {template, to_user_id or to_email, channel ("email"
                               or "sms"), data, idempotency_key}. Sends one message.
POST /v1/messages/{id}/resend  Sends a message again, for support staff.
POST /v1/schedules             {template, audience, cron}. Recurring messages,
                               such as digests and weekly summaries.
"""
