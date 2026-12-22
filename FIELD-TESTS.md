# Field tests

The record of every live and scripted run of Noosphere, kept as it was written after each one. DESIGN.md keeps the lessons; this file keeps the evidence. Most runs used the Alice and Bob demo (`~/Work/noosphere-demo`): real Claude Code, Codex and opencode sessions in herdr, or scripted runs against scratch nodes.

## 1. No ambassador (16 December 2026)

Bob's intent reached Alice only when her human next typed. Her finding was accurate but arrived after Bob had built and committed the change. This led to the headless ambassador.

## 2. Ambassador, first rules

The ambassador answered within the hold, but stopped Bob's plan with a "no conflict, idea for later" finding: noise that cost a human decision. This led to stopping a plan only for urgent overlap, incompatibility or reuse findings, and to the ambassador keeping ideas for its own human.

## 3. Ambassador, stricter rules

The rule "reply only if the sender should reuse something instead" overcorrected. The ambassador said nothing about Bob hand-writing the same backoff loop as retry-kit, because retry-kit could not cover all of Bob's needs, and Bob's plan ran. The rules now count a partial overlap as an overlap. Measured over five runs each: the overlapping plan was stopped 5 of 5; a non-conflicting follow-up ran 4 of 5, and was stopped once by an overlap finding whose own recommendation was "go ahead". The judgement now also answers whether the sender's human has something to decide before building, and only a yes can stop the plan. Asked first as "should the plan change?", the model said no to every overlap (0 of 5 stopped), reasoning that retry-kit could not yet replace Bob's code. Reworded as "is there something to decide first, even if they may build after all?", it scored 10 of 10: the overlap stopped 5 of 5 in about 7.3 seconds, and the follow-up ran 5 of 5 with nothing sent to Bob.

## 4. Full negotiation (16 December 2026, about 8 minutes)

1. Alice's ambassador stopped Bob's plan in 8.3 seconds with an overlap finding.
2. Bob's session checked retry-kit and found what it lacked: status filtering, Retry-After, and jitter that can exceed the cap. His human chose to wait for Alice.
3. Bob asked Alice for a `retry_if=` predicate and a delay hook. As a reply to Alice's own finding, the ask went to her session, not her ambassador.
4. Alice's session put the request to her human instead of committing to it. Told to build it, she added both hooks, the jitter fix and nine tests, then told Bob.
5. Bob checked her code and agreed the interface fits. The remaining choices (how orders-api depends on retry-kit, committing) were left to the humans.

What run 4 showed:

- **Routing held.** Fresh intents went to the ambassador; replies to each side's own messages went to that side's session.
- **Every step after the first needed someone to type.** A person (here, Claude Code driving the panes through herdr) prompted each session to pick up its messages. Unattended, the exchange would have stalled at step 3. DESIGN.md, "Sessions", says what followed.
- **Auto mode skips approval.** The project settings make sending a finding or ask ask the human, but Alice's session was in auto mode and sent its ask to Bob without asking. Approval for speaking on the mesh needs to be enforced where a permission mode cannot override it.
- **Nobody can say "waiting on you".** Bob's plan was on hold for Alice, and nothing on the mesh said so. DESIGN.md, "Sessions", has the receipts that followed.

## 5. Approval, waking and receipts (16 December 2026)

Run after building the three fixes from run 4.

1. Bob planned retries in plan mode; Alice's ambassador sent him a reuse finding within the hold. Alice's session was idle: the ambassador's note woke it, and it told its human in a few lines and started nothing.
2. Bob, now in auto mode, was told to let Alice know he was waiting. The first attempt failed: Claude Code negotiates MCP 2026-07-28, which forbids the server's mid-call dialog. The tool failed closed, Bob said so and tried no other way. The server was changed to return the dialog as an "input required" result.
3. Retried in auto mode, the approval dialog appeared and Bob stopped at it. Nothing was sent during 15 seconds with it open. Once accepted with "send" ticked, the `waiting` receipt went to Alice.
4. Alice's session, idle, was woken by the receipt within seconds. It told its human that Bob was waiting on two retry-kit features and offered to plan them, without starting.
5. Scripted, three runs of a plan Alice's ambassador had nothing to say about: each hold ended in about 6 to 7 seconds on the ambassador's "nothing" receipt, instead of 20, and the plan ran.

Also checked by script against the server on protocol 2026-07-28: declining, cancelling, leaving "send" unticked and changing the message after approval all sent nothing.

## 6. Three participants, one on Codex (17 December 2026)

Alice (Claude Code, headless Claude ambassador), Bob (Claude Code, no ambassador) and Carol (Codex, headless Codex ambassador) on a payments service Bob's client calls. Carol's service retries its card processor itself and charges again for any POST without an `Idempotency-Key`.

Scripted first, on a scratch node:

- **Conflict.** A plan for client retries on every method reached both ambassadors. Over 3 runs, Alice's Claude ambassador sent an overlap or reuse finding in 8 to 9 seconds, and Carol's Codex ambassador an incompatibility finding (double charges, 3 × 5 = 15 processor calls) in about 14. Alone, over 5 runs, Carol's found it 5 of 5 as urgent, in 7 to 17 seconds; in one later run through the MCP tool it was sent as a digest.
- **Quiet.** A plan to log each call reached both; both sent "nothing" receipts every time (3 of 3), and the hold ended in 4 to 12 seconds.
- **The first finding ended the hold.** Alice's answer at about 8 seconds stopped Bob's plan and ended the hold before Carol's, the more serious one, arrived. The hold now waits for everyone within the window, even after a stop.

Live, in herdr:

1. Bob planned retries in plan mode. His real plan already skipped POST and honoured Retry-After, and Carol's ambassador correctly said nothing (3.5 s). Alice's stopped the plan on the overlap, and her idle session was woken by the note and reported without editing.
2. Carol's Codex session was asked to make `POST /charges` reject requests without the key. First attempt: Codex's MCP server could not find the node (no `XDG_RUNTIME_DIR`), and the session went ahead without the mesh. Second: the approval form was refused by Codex over its schema's `title`, and the session stopped and asked its human. Third: the intent reached nobody; relevance missed the dependency (DESIGN.md, "The relevance check"). Fourth, with `uses`: the intent reached Bob's idle session and woke it. It sent an urgent incompatibility finding through the approval dialog ("its POST /charges calls would start getting 400") and changed no code.
3. The finding arrived after Carol's 20-second hold, because a person had to approve Bob's reply. Carol had been told "nobody raised anything" and had made the change. Carol's watcher then woke the idle Codex session with `codex queue`; it recommended holding the deploy until Bob's client sends the key, and asked its human. The tool now says who did not answer in time instead of "go ahead".

What run 6 showed: the protocol carried over to a second agent with few changes. Integration bugs were all in the seams (environment, schema dialect, missing hooks). Keyword relevance cannot see that one service calls another. And a 20-second hold is too short for a peer without an ambassador, whose reply needs a person.

## 7. Two machines (18 December 2026)

Alice and her headless Claude ambassador on one machine (prime). Bob (Claude Code, no ambassador), Carol (Codex) and Carol's headless Codex ambassador on another (beauty), with older Claude Code and Codex releases there. Each machine ran its own node, linked over Tailscale; only beauty was told where prime was. The demo's `herdr-up.sh --remote HOST` runs the remote panes over ssh.

Scripted first, with Alice's ambassador on prime and Bob publishing from beauty:

- **Conflict.** 3 of 3 runs: Alice's ambassador sent an urgent overlap or reuse finding in 7.4 to 9.5 seconds, the same as on one machine.
- **Quiet.** 2 of 2: a "nothing" receipt within 5 seconds.
- **Restart.** Stopping beauty's node dropped Bob from prime's list; when it came back, the link and Bob were back within 6 seconds.

Live, in herdr:

1. Bob planned retries in plan mode on beauty. The intent reached both ambassadors: Alice's on prime answered with an urgent reuse finding at 7.1 seconds, Carol's on beauty with an urgent incompatibility finding (her service already retries; POST needs an `Idempotency-Key`) at 7.3. The hold waited for both, then stopped the plan.
2. Bob's session asked its human about both in one dialog. The human chose to retry POST only with the key, and to keep a small loop of its own rather than adopt retry-kit for now. Bob sent "accepted" to Carol and "declined" to Alice through the approval dialog; the decline crossed to prime, and it woke Alice's idle session there, which told her human what Bob had decided.
3. Bob's revised plan was a new intent. Carol's ambassador answered with a digest ("your plan already handles both"); Alice's sent the same urgent reuse finding again, eight seconds after Bob's human had declined it, and stopped the plan a second time. Bob's session recognised it as already decided and resubmitted the plan unchanged.

What run 7 showed: nothing in the sessions, hooks or ambassadors had to change for a second machine, and timings did not change either. Beauty's older Claude Code asked tool permission for the noosphere tools despite the project's pre-approval, before the server's own approval dialog. Beauty's Claude Code was also not logged in (its banner said "API Usage Billing"), easy to miss when a session starts over ssh. And an ambassador repeats a finding its human's peer has already declined (DESIGN.md, "Headless ambassador").

## 8. Three people and an org node (18 December 2026)

Four nodes, each with its own key on one trust list: an org node (`org`, person `platform`) and Alice's node (`prime`, `sash`) on prime; Bob's node (`beauty`, `bea`) on beauty; and Carol's node (`cybox`, `cy`) in a Docker container on beauty, with its own key, network and published port. Each person's node was told only where the org node was; the org node linked back. Alice's ambassador (Claude) answered on prime, Carol's (Codex) on beauty against the container's socket. Bob published from beauty with the CLI, which made his topics with Haiku (2.2 seconds including publishing). Scripted, four plans:

- **Linking.** All three people's nodes linked through the org node within a second, and each listed the others by full id on the right node (`bea/beauty/bob  beauty`).
- **Conflict (field test 7's plan).** Both copies on prime and cybox arrived without the plan, both nodes matched and fetched it through the org node, and the org node kept only the copy without it. Alice's ambassador sent an urgent reuse finding at 9.2 seconds. Carol's said nothing the first time and sent an urgent incompatibility finding (POST needs an `Idempotency-Key`) the second, at 6.9 seconds: Codex caught it 1 of 2 here, against 1 of 1 in field test 7. On the second run Alice's ambassador did not repeat its finding, which Bob had not yet answered, and left its human a note instead.
- **Quiet but related (logging in `send()`).** Both matched on topics, fetched the plan, and answered "nothing" in 3.4 and 3.9 seconds.
- **Unrelated (dark mode for an admin page).** Nobody matched: prime and cybox kept the topics only, and the plan never left beauty.

What run 8 showed: the topology, identity and plans-on-match worked across a container boundary with no change to sessions, hooks or ambassadors, and plan text reached only the machines where someone matched. A plan's own words decide where it is fetched, so a plan that is related but harmless still travels to the matches (here, both). Holding for nodes that are away was built after this run (DESIGN.md, "Across machines").

*Live, the same evening.* `herdr-up.sh --remote beauty --org` runs field test 7's panes with an org node on prime; Alice's and Bob's nodes link only to it. Carol shared Bob's node on beauty this time. Bob was a real Claude Code session on beauty in plan mode, asked to plan retries with backoff in `send()`:

- The hook made ten topics with Haiku and published the intent with the plan held back. Alice's node fetched the plan (2,610 characters) through the org node; the org node kept the intent without it, and Alice's finding to Bob, which it routed.
- Alice's ambassador sent a reuse finding 6.1 seconds after the intent; Carol's (Codex, on Bob's node, so no fetch) sent the `Idempotency-Key` finding at 6.5 seconds, and noted it for Carol.
- Bob's session stopped the plan and asked its human whether to reuse retry-kit or write the loop in `send()`, citing what retry-kit lacks.
- Bob's Claude Code asked tool permission for `recent` before planning, as in run 7.
- The intent's paths included `4xx/5xx` and `GET/HEAD/PUT/DELETE`: any word with a slash counted. A word with a slash now counts only if it exists in the project, has a file extension, or ends in `/`.

## 9. A machine that was away (18 December 2026)

Scripted, no models: the org node and Alice's node on prime, Bob's node on beauty, which was not running at first.

- While beauty was away, Alice published an intent (plan kept back) and a finding addressed to `bea/beauty/bob`. Both returned at once, delivered to nobody.
- Beauty's node started and caught up from the org node within a second, before Bob joined: the intent matched nobody yet, and the finding was kept for Bob. When Bob joined 3 seconds later he got both: the finding, and the intent with its plan, fetched from prime through the org node once it matched him.
- Beauty's node restarted and Bob joined again: nothing was delivered twice (its saved cursor).
- The org node stopped; Alice published a second intent while prime was unlinked, then the org node restarted. Prime's node linked again on its own, the org node caught up from it and passed the intent on, and Bob had it, plan fetched, 5.9 seconds after the restart.

Across an org node, the participant lists lag by up to two polls (5 seconds each): beauty listed Alice about 4 seconds after linking.

## 10. Two org nodes (19 December 2026)

Scripted, no models, over Tailscale with scratch keys and a four-line trust list: org node `org-a` and Alice's node on prime, org node `org-b` and Bob's node on beauty. Org-b linked to org-a; each person's node linked only to the org node on its own machine.

- **Linking and lists.** All four linked within 1.5 seconds. Each side listed the other by full id on the right node after about 12 seconds: across two org nodes a list passes through up to three polls.
- **Both ways.** Bob's intent reached Alice with its plan, fetched from beauty through both org nodes, in about 40 milliseconds; Alice's reached Bob the same way. Each counted one delivery.
- **No loops.** Each node took each message in once; nothing came back over the following catch-up polls.
- **A node leaves.** Beauty's node stopped: Alice's list dropped Bob within 10 to 12 seconds and did not list him again.
- **A node that was away.** Alice published while beauty's node was down; org-b held it. When beauty's node restarted it caught up from org-b within milliseconds, and Bob, joining 3 seconds later, got the intent with its plan fetched from prime through both org nodes.
- **An org node restarts.** Org-a stopped, Bob published (org-b held it), and org-a restarted. It caught up from org-b and passed the intent on; Alice had it, plan fetched, 0.5 seconds after the restart. The first run failed here: org-b's own link to beauty, which had restarted a minute before, was still waiting out its backoff, so org-b could not fetch the plan, and Alice got the intent without it. A node that links in now cuts that wait short.
- **One repeat.** Bob was given Alice's earlier intent a second time after beauty's node restarted, because the node had stopped within 5 seconds of the push, before its next poll moved its cursor, and its store is in memory. Org-a took one message in twice for the same reason, harmlessly. Keeping a node's store on disk would close this; it is now kept there (`node-key.messages.jsonl`), and a test restarts a node between a collected and an uncollected intent and checks only the second is delivered.

## 11. An opencode session (19 December 2026)

One machine, one scratch node. Carol on opencode 1.19.6 with the adapter, run headless (`opencode serve`) and driven through its HTTP API, with a free hosted model (`opencode/deepseek-v4.1-flash-free`) and only made-up demo files; Bob as the `noosphere` command and his headless ambassador (Claude Code, Sonnet).

- **Joining.** Carol's first message carried the session-start note; the model said it was on the mesh and how its plans would be announced. `noosphere participants` showed `opencode (plans held by a hook, sends approved by the harness's permission prompt)`.
- **Waking.** With Carol idle, Bob announced retries on `POST /charges`. The watcher woke her session within half a minute, and it called only `noosphere_status` and `noosphere_recent`, found the incompatibility (her service needs an Idempotency-Key on resent POSTs), and drafted a finding without sending it, saying sends are refused in a turn the mesh started.
- **Approval.** Told to send it, the session called `noosphere_finding` and opencode asked. Rejected, the call failed and nothing reached Bob; approved, Bob's inbox had the finding.
- **A plan held.** Carol's plan agent planned renaming the header to `X-Request-Id` and refusing the old one. When the next message went to the build agent, the plugin published the plan and held it; Bob's ambassador answered in 9.7 seconds ($0.04) with an incompatibility finding. The finding went in front of the build turn, the session told its human and recommended a deprecation window, and made no edits. Afterwards the guard refused `edit`, `bash` and `noosphere_finding` and allowed `read` and `noosphere_inbox` until the next message.
- **Fixed after the run.** The session-start note was added to every message, not only the first; and the plan's summary kept its `**` marks.

## 12. An OpenRig rig (19 December 2026)

One machine, one scratch node, OpenRig 0.6.13. A scratch rig `nsft12` with an ambassador seat (Claude Code, Sonnet, the agent spec in `integrations/openrig/ambassador/`), a builder seat (Claude Code, Haiku) and a terminal seat, made-up demo files only, and `noosphere rig` beside the daemon. Bob as the `noosphere` command and his headless ambassador (Sonnet), told that his shared HTTP library already retries with backoff. The person was played from the command line as OpenRig's human address; the person watching answered the seats' Claude Code prompts in herdr. Before it, the adapter was tried on a rig of terminal seats with no agents: new work held, more of the same ticket and a handoff only logged, a mesh message raised, and through the MCP server a send refused when the ambassador seat approved its own request, refused when the person denied it, and sent when the person approved it.

- **Joining.** `noosphere participants` showed the rig as one participant, `rig-nsft12`, with `openrig (pieces of work announced and held from the rig's queue, sends approved on a human seat)`. Its seats did not appear.
- **A piece of work held.** An orchestrator outside the rig gave the builder ticket FT-7, retries with backoff in the fetch client. The adapter parked it within a second, before the builder claimed it; the builder saw it was held and waited.
- **Announcing, with approval.** The ambassador seat judged the work worth announcing and called `noosphere_publish_intent`; the send waited on the person until approved, then went out.
- **A reply that stops the work.** Bob's ambassador answered in 8.5 s ($0.041) with an urgent reuse finding: use his `httplib.retry`. The rig's ambassador put a note on FT-7 for the builder in its own words, marked as information and not an instruction, parked FT-7 on the person, and closed its own item. The person resolved FT-7 in favour of the library, and the builder picked it up with the note.
- **A message from the mesh.** Bob announced new defaults for `httplib.retry`. The adapter raised it with the ambassador seat 11 seconds after it arrived; the ambassador saw that the new defaults would change FT-7's policy, noted that on FT-7 for the builder, and sent nothing back, since Bob had asked nothing.
- **Found.** OpenRig takes only `human@host`-style addresses as human seats: the run's config named the terminal seat, so approvals went there as ordinary items, and the ambassador found `human@host` by trial after its park on the terminal seat was refused. It also wrote ids into shell variables, which the seat's allow-list for `rig queue` does not match, so Claude Code asked the person watching; the person switched that seat to auto mode. And it first gave `/dev/null` as the evidence for the person's decision.
- **Fixed after the run.** The config, the rules and DESIGN.md name `human@host`; the rules say to write each `rig` command out in full; and each item the adapter raises names its body file as the evidence for a decision.

## 13. Two machines, the newer surfaces (20 December 2026)

Scripted, no models, over Tailscale with scratch keys, a two-line trust list and scratch config folders. Beauty: node `beauty` (`bea`) and an A2A factory `peerfac` behind `noosphere-mcp --listen` on beauty's Tailscale address, with a bearer token; its project names `github.com/acme/payments`. Prime: node `prime` (`sash`), Alice (purpose: docs site theming, no repo) through her own MCP endpoint, and `noosphere observe` for her project. The A2A peer was the official A2A Python SDK (a2a-sdk 1.4.1) on prime, with its push webhook on prime's Tailscale address.

- **The card across the link.** On prime, `noosphere card http://beauty…` reported `bea/beauty/peerfac`, signed by node beauty, which the trust list has: trusted. With a trust list without beauty it named the unknown key and exited 1; with the card's name changed after fetching, no signature held; a request with another `Host` got 421.
- **Approval first.** Both sends came back `INPUT_REQUIRED`, since `session-sends` defaults to `ask`; the peer answered `yes` in the task, and the intent went out with its id in the task's metadata. The first run forgot this, and nothing left beauty.
- **The control.** Before anything was observed, the peer's intent ("Change how refunds pick a reason code", plan naming `src/refunds`) did not reach Alice: nothing in her presence matched.
- **Observed, then matched.** An OTLP span (a `read_file` tool call on `src/refunds/reasons.rs`, repository `https://github.com/acme/payments.git`) went to Alice's observer; at its one-minute tick it told prime's node "Observed reading src/refunds". The same work announced again then reached Alice, from `bea/beauty/peerfac`, score 0.50 (same repository, shared term "refund").
- **A finding back, pushed.** Alice's finding crossed to beauty and came back to the peer's webhook on prime as the task's artifact, 2.9 to 5.8 seconds after she sent it, with the config's token; `GetTask` showed it too. Cancelling each task pushed `CANCELED` once.
- **Found.** Cancelling withdraws the intent, and the withdrawal was matched like new work: Alice got the withdrawal of the control intent she had never received, because by then her observation matched it. Alice's finding also waited for her approval (her `ask` default) until her MCP server was restarted with `allow`: the server reads `.noosphere.json` once, at start. And the peer's plain-text plan names `src/refunds`, but only a data part's `paths` count as paths, so the match rested on the repository and a word.
- **Fixed after the run.** A withdrawal now goes to those its intent reached, collected or still queued, and to nobody else; the inbox says it outside the fence ("Withdrawn: the sender has dropped intent …"). Run again from clean nodes, Alice got the withdrawal of the intent she had and not the control's.

## 14. A hosted factory judges (20 December 2026)

One machine, one scratch node. `noosphere devin` for `devfac` against the stand-in Devin API, with `"judge": {}` (Claude Code, Sonnet, no checkout to read), and Bob (merchant notifications) through his MCP endpoint, sending without asking.

- **The factory's work.** A Devin session, "Refund webhooks for merchants" (POST `refund.created` and `refund.failed` to merchants, with retries), was announced on the adapter's next poll.
- **An overlap, judged in time.** Bob announced, holding his plan, "Send merchants webhooks when refunds happen" from the notify service. The judge answered in 4.6 seconds ($0.033) with an urgent overlap finding naming the session and its link, and saying that the two teams should agree which service owns delivery, signing and retries; Bob's plan was stopped. The judge's note went into the Devin session as a message, marked as information from another factory.
- **Something unrelated.** "Reword the refund confirmation email" reached the judge on the shared word "refund". It sent Bob nothing (he was told to go ahead after 2.5 seconds), but wrote a note anyway ("copy only; no overlap"), which went nowhere only because it named no piece of work.
- **Fixed after the run.** By default a hosted factory's people get a note only when the judge answered the other factory (`judge.notes`). Run again, the same intent got nothing to say in 2.5 seconds ($0.008), and nothing reached the session.

## 15. Two people, two laptops, from the release (21 December 2026)

The first run by people other than the author, following `docs/field-test.md` on 0.1.0 from the release binaries, on macOS. One Mac ran the org node and its owner's laptop node; the second laptop was remote. Both were on a VPN that drops traffic between its clients, so the second laptop reached the org node through a TCP tunnel limited to its address and ran with only `--peer`: an outbound-only node. Every step of the guide was run. The findings are in issues #1, #2 and #3.

- **Worked.** Install, keys, linking, a cross-machine intent and its trace, the plan leaving its laptop only after a match (`plan-fetched` through the org node), a relevant finding from the other side's woken Claude Code session about 25 seconds after the plan, every-minute reports on the org console, and catch-up after the remote node was stopped: the org node replayed what it had missed as soon as it relinked.
- **Found: projects fell off the mesh on a restart.** After restarting a node (to reread the trust list), `participants` was empty and `inbox` failed with `NotJoined` until `noosphere join` was run again, on both laptops.
- **Found: an outbound-only node is half visible.** Its participants were never listed on other nodes; intents it received showed "reached nobody" in the sender's and the org node's traces and on the org console; a plan whose only listener it was went unheld ("nobody heard the plan") though the plan was fetched 0.5 seconds later; and its own plans could not be fetched (`share-plans: full` worked around it).
- **Found: the guide.** Step 5 overwrote an existing `user.json`; a trust list pasted into chat lost its first line, so that link was refused; the guide promised an MCP approval prompt the setup script had already answered; and it said the org console never shows a message's text, where it shows an intent's summary and scope.
- **Found: quiet failures.** A node refused for an untrusted key logged only that it was linking; the org node logged a link opening but not closing. The finding that arrived after the unheld plan did not reach the session for minutes: no watcher runs while a turn is open, including while Claude Code asks the human to approve the plan.
- **Fixed after the run.** A node remembers who had joined it, next to its key, so a restart keeps its projects on the mesh (`--remember-participants off` to forget them); `noosphere leave` takes a project off. A refused node logs and journals why, once per reason; an org node logs and journals a link that closes. The guide merges `user.json`, sends the trust list as a file with a line count to check, describes the outbound-only setup and its limits, and says what the org console shows. Run with real processes after the fixes, an org node restarted at its address: both laptops relinked within seconds, and an intent published while it was down reached the other laptop once. The outbound-only gaps and encrypting links are in TODO.md.

## 16. Two machines over Tailscale, two-way encrypted links (21 December 2026)

Main after 0.2.0 (two-way, encrypted links and trust-list reloading), static release binaries, scratch keys and trust lists. Prime ran the org node and Alice's laptop node; beauty ran Bob's laptop node and Cy's desk node. Both laptops ran with only `--peer`, Bob's through a TCP tap on prime that logged every byte. Alice's project was an HTTP client library and Bob's a billing client that uses it.

- **Laptops that only dial are full members.** Each laptop listed the other's project 6 seconds after joining. Bob's intent was counted (`delivered to 1`), and Alice's node fetched its plan from beauty through the org node, over the link Bob's laptop opened. Alice's finding, addressed to Bob, reached beauty the same way, as a reply. Both laptops' reports reached the org node.
- **Nothing readable on the wire.** Of 101 KB the tap captured between beauty and the org node, the only readable text was the protocol line sent before the handshake: no plan, summary, finding, participant or node names, and no handshake words.
- **Org node restart.** Bob published while the org node was down; 4 seconds after it came back Alice had the intent, once, caught up from Bob's node.
- **Trust list edits without restarts.** Cy's node was refused (`does not trust cy-desk's key`) until its line was added to the org node's list, then linked 3 seconds later. Removing the line closed the open link within about 3 seconds and Cy's project left Alice's list; putting it back relinked.
- **Both sides dialling keep one link.** Restarted with `--peer` to Cy's listener while Cy dialled it, the org node linked out first; 2 seconds later Cy's own link arrived, both kept that one (`cy-desk` sorts first), and one TCP connection remained between the machines.
- **Versions.** A 0.1.1 node on beauty, on the trust list, was told to upgrade (`this node runs noosphere 0.2 or newer, which links only encrypted`); the org node warned once by name.
- **Found and fixed.** While the org node was down, Bob's node, dialling the tap, logged `could not link … early eof`. A connection closed during the handshake now says so, and that a node may be down behind a tunnel or proxy.

## 17. Sign-in with a real identity provider, two machines (22 December 2026)

Main after the sign-in work, release builds, a scratch Dex as the identity provider, and scratch keys, certificates and config on both machines. Prime ran Dex, the org node (`--trust-source idp --enroll`), Ann's laptop node, a CI service node and the org console; beauty ran Ben's desk node. Nobody had a trust list. The "browser" part of each sign-in was driven with curl against Dex's own pages, as the test users.

- **People enroll through the device flow.** Ann (prime) and Ben (beauty) each ran `noosphere enroll`, signed in at Dex, and got a 7-day certificate naming them and their groups. Eve, outside `noosphere-members`, was refused (`not in group noosphere-members`) and the refusal was audited.
- **Certificates alone link the mesh.** All three nodes linked across the machines with no trust list, and learned each other's certificates through the org node. Ann's intent reached Ben's participant, which read it as `ann/laptop/probe-a`, the person taken from the certificate.
- **Revocation.** `noosphere cert revoke --subject ben` on the org node closed Ben's link within 2 seconds; Ann's node took the revocation, and Ben's node was told `this node does not trust desk's key`. Ben enrolling again later got a newer certificate, and his running node linked again 20 ms after it was issued.
- **SCIM.** A user created and then deactivated over SCIM, as Okta sends it, cut Ann's node off within a second (`deactivated at the identity provider`). Without the bearer token the endpoint answered 401.
- **Renewal.** `noosphere enroll --renew` renewed Ann's certificate with Dex's refresh token, without a sign-in, and kept the new refresh token Dex rotated to.
- **Service node.** A client-credentials token from a second Dex, standing in for a CI platform's token issuer, enrolled `ci-build-7` as a 24-hour service node of team `platform`; the name `build-7`, outside the rule's `ci-` prefix, was refused. Its participant read as `team:platform/ci-build-7/pipeline` on Ann's node.
- **Org console.** `noosphere console --sign-in` sent a visitor to Dex and back; Ann (group `platform`) got in, Ben was refused (`not allowed to open the console`). Its snapshot carried plans' summaries, repos, paths and topics only. Each sign-in, refusal and page opened was in `audit.jsonl`, next to the enrollments and revocations.
- **Found and fixed.** The journal entry for a certificate taken had a `kind` field of its own as well as the entry's, so a node holding a service certificate could not be read by its console (`duplicate field kind`). The field is now `node_kind`, and the journal drops data fields that clash with an entry's own. A refused enrollment kept the provider's refresh token; it is now kept only once a certificate is issued. `enroll --renew` was added to renew on demand.
- **Found in Dex, not fixed here.** Dex 2.46 hangs on a refresh token grant: its refresh code reads the offline session while holding the storage lock it needs (memory and SQLite storage alike). 2.45.1 works. Dex needs the `groups` scope to put groups in ID tokens, and its device-flow client must list the device callback as a redirect URI: `/device/callback` up to 2.45, the issuer's path plus `/device/callback` from 2.46.
