# What the field tests taught

Noosphere has been through seventeen field tests, from two sessions on one
machine to four nodes across a container boundary, laptops on other
people's networks, and nodes trusted through a real identity provider. Each
run is written up in
[FIELD-TESTS.md](https://github.com/sashman/noosphere/blob/main/FIELD-TESTS.md),
as it was recorded at the time. This page keeps the lessons. The numbers in
brackets are the field tests that taught each one.

To run one yourself, see [Running a field test](field-test.md).

## Sessions and conversations

- A reply has to come without a person (1, 4). That led to the
  [headless ambassador](../concepts/ambassadors.md) and to waking idle
  sessions.
- Stopping a plan is expensive, so reserve it (2, 3). A plan is held only
  for urgent overlap, incompatibility or reuse, and only when there is
  something to decide first.
- A permission mode is not approval (4, 5). Approval of what a session
  sends moved into the MCP server's own dialog, which no permission mode
  answers.
- Wait for every answer (6). The first answer is not always the most
  serious.
- Keywords cannot see that one service calls another (6). Dependencies
  (`uses`) now count as structural overlap.
  <strong class="st">Not built.</strong> Reverse dependencies are still
  open.
- A peer without an ambassador needs longer than 20 seconds to answer (6).
  <strong class="st">Not built.</strong> This is still open.
- An ambassador must remember what was declined (7).
- A withdrawal is not new work (13), and a note nobody acts on is noise
  (14).

## Integrating factories

- Integration bugs live in the seams (6, 11, 12, 17): environment
  variables, a schema dialect, a missing hook, a human address, a journal
  field that clashed with the entry's own. The protocol carried over
  unchanged each time.

## Across machines

- Machines add nothing to sessions (7 to 10). Topology, identity and
  sharing plans on a match needed no change to sessions, hooks or
  ambassadors.
- Laptops often cannot be reached (15, 16). A node that can only dial out
  must still be a full member, so links carry requests both ways and are
  encrypted for the tunnels people use.

## Sign-in

Field test 17 ran sign-in with a real identity provider across two
machines, with no trust list anywhere.

- Certificates alone are enough to link the mesh (17). Nodes learned each
  other's certificates through the org node, and a participant was named by
  the person in its node's certificate.
- Revocation reaches the mesh in seconds (17). Revoking a person
  closed their link within two seconds, and a user deactivated over SCIM was
  cut off within a second. Enrolling again later linked the running node
  again at once.
- Every decision about access belongs in one journal (17). Enrollments,
  refusals, revocations and console sign-ins all landed in the same
  `audit.jsonl`, which is what an organisation reviews.
- Renewing must not need the person (17). `noosphere enroll --renew` was
  added to renew on demand with the provider's refresh token, and a
  refused enrollment no longer keeps that token.
- The identity provider is part of the system under test (17). One release
  of the provider hung on a refresh token grant, and the provider needed its
  own settings (a scope for groups, a redirect address for the device flow)
  before sign-in worked. Test against the provider version you will run.
