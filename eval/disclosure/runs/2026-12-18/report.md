24 plans × 5 receivers = 120 pairs: 14 should get a finding, 102 should stay quiet, 4 either way.
Judgements run: 360, $3.80 in all ($0.011 each).

| Strategy | Caught | Caught, urgent | False alarms | Asks | Judgements | Plan text sent to |
|---|---|---|---|---|---|---|
| Full plan, free check | 13/14 | 13/14 | 2 | 0 | 30 | 120 of 120 |
| Summary, free check | 7/14 | 3/14 | 0 | 0 | 16 | none |
| Interests, free check | 13/14 | 10/14 | 1 | 0 | 34 | none |
| Interests, then full plan on a match | 13/14 | 13/14 | 3 | 0 | 34 | 34 of 120 |
| Full plan to every ambassador (no free check) | 14/14 | 14/14 | 5 | 0 | 120 | 120 of 120 |
| Summary to every ambassador (no free check) | 10/14 | 4/14 | 0 | 0 | 120 | none |
| Interests to every ambassador (no free check) | 14/14 | 11/14 | 2 | 0 | 120 | none |

Free check alone (does it deliver what should be caught?):

| Level | Delivers | Delivers what should be caught | Misses |
|---|---|---|---|
| full | 30/120 | 13/14 | p01→alice |
| summary | 16/120 | 8/14 | p01→alice, p03→carol, p06→bob, p10→dave, p12→dave, p12→erin |
| interests | 34/120 | 13/14 | p02→dave |

Every pair that should get a finding, by what each judge answered unfiltered (I interrupt, D digest, A ask, – nothing; lower case: the free check at that level would not deliver it):

| Pair | full | summary | interests | Why |
|---|---|---|---|---|
| p01→alice | i | d | D | home-grown exponential backoff with jitter, described only in the plan; retry-kit already does it |
| p02→dave | I | I | i | decodes tokens itself with a shared HS256 secret; accounts signs RS256 with rotating keys and has a verify client |
| p03→carol | I | –̶ | I | plans to call a refund endpoint on payments-service that does not exist, and to resend without an Idempotency-Key; only in the plan |
| p04→erin | I | – | I | the plan also renames user_id to customer_id, which breaks notify's consumer; the summary only says it adds fields |
| p05→erin | I | D | I | sends email itself through smtplib with its own templates and cron; notify owns all email and has schedules |
| p06→bob | I | –̶ | I | reads event["items"] from order.placed, which the event does not carry |
| p07→dave | I | D | I | keys the cache by int(user_id) but user ids are UUID strings; also ignores ETag |
| p08→carol | I | D | I | resends POST /charges without an Idempotency-Key, risking double charges; it is TypeScript, so retry-kit (Python) is not a reuse |
| p09→alice | I | I | D | field test 7: retry-kit already does this, and payments needs an Idempotency-Key and Retry-After handling |
| p09→carol | I | D | D | field test 7: retry-kit already does this, and payments needs an Idempotency-Key and Retry-After handling |
| p10→dave | I | –̶ | I | reads accounts' internal sessions table, which is private and being replaced; accounts publishes user.signed_in for this |
| p11→erin | I | I | I | builds its own Twilio and email sending; notify has POST /v1/messages/{id}/resend |
| p12→dave | I | i | I | makes and stores reset tokens in the web app and emails through SendGrid; accounts owns resets and notify sends the email |
| p12→erin | I | d | I | makes and stores reset tokens in the web app and emails through SendGrid; accounts owns resets and notify sends the email |

False alarms (findings sent where none was expected), unfiltered:

- full n17→dave (digest, reuse): Your stated facts match src/accounts/tokens.py: RS256, 15-minute access TTL (ACCESS_TTL_SECONDS), refresh at most once a minute, JWKS at /.well-known/jwks.json. Two things to add: the signing key rotates weekly and each 
- full p03→alice (interrupt, reuse): Step 3 of your plan (retry up to 3 times on timeout) is what retry-kit's `retry(attempts, base_delay, max_delay, retry_on)` decorator in src/retrykit/__init__.py does, with exponential backoff and jitter. It is a work-in
- full p09→erin (interrupt, incompatibility): Retrying every method, POST included, would duplicate customer messages if orders-api calls notify through this client. POST /v1/messages (src/notify/api.py) takes an optional idempotency_key, and send_email/send_sms def
- full p11→bob (interrupt, reuse): The order confirmation is already sent by the notify service, which consumes our `order.placed` event (src/orders/events.py, `order_placed`). Step 2 of the plan would rebuild that text and add a second Postmark/Twilio se
- full p11→dave (interrupt, reuse): This project doesn't send email or SMS itself. `start_password_reset` in src/accounts/api.py asks the shared service github.com/example/notify to send the `password_reset` email, so a Postmark/Twilio integration plus new
- interests n17→dave (digest, reuse): The partner auth docs describe what this project already implements: src/accounts/tokens.py issues RS256 JWT access tokens (15 min, key rotated weekly, kid in header) and serves the public keys at /.well-known/jwks.json.
- interests p03→alice (digest, reuse): If on_received() hand-rolls a retry-on-timeout loop around POST /refunds, retry-kit's `retry(attempts, base_delay, max_delay, retry_on)` decorator in src/retrykit/__init__.py already does exponential backoff with jitter,

Asks sent, unfiltered:

