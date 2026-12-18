"""HTTP handlers for accounts.

GET  /v1/users/{user_id}       A user's profile: id, display_name, email, created_at.
                               user_id is a UUID string. Each client may make 50
                               requests per second; send If-None-Match with the ETag
                               to avoid refetching unchanged profiles.
POST /v1/password-resets       Starts a password reset: makes a single-use token,
                               valid 30 minutes, and asks notify to send the
                               `password_reset` email. Passwords and reset tokens
                               never leave accounts.
POST /v1/password-resets/{token}/complete   Sets the new password.
"""


def get_user(user_id):
    ...


def start_password_reset(email):
    ...
