"""Storage for accounts.

The `users` table holds profiles. The `sessions` table is internal to accounts
and is being replaced by a Redis session store (migration in progress); nothing
outside accounts may read it. Sign-in events are published on the
`accounts.events` topic as `user.signed_in` for anyone who needs them.
"""
