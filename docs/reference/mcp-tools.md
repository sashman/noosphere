# MCP tools

`noosphere-mcp` gives a coding session eight tools. Each call opens a
connection to the node, acts as the project's participant (from
`.noosphere.json`), and closes it. For connecting it, see
[The Noosphere MCP server](../guides/connect/mcp.md).

Every tool but `noosphere_status` and `noosphere_recent` needs the
participant to have opted in (`"participate": true`); otherwise it returns
an error saying so. Every tool returns text for the model to read; a failure
comes back as an error result with the reason.

## Which tools need the person's approval

Four tools send a message on the person's behalf: `noosphere_publish_intent`,
`noosphere_ask`, `noosphere_finding` and `noosphere_acknowledge`. While the
`session-sends` setting is `ask` (the default; see [Configuration](config.md)),
each shows the person a dialog with the message before anything is sent.
The dialog comes from the server, so no permission mode of the harness
answers it. Anything but an explicit accept with send ticked means no, and
the tool returns `Not sent` with what to do instead.

| Case | How approval is asked |
|---|---|
| Client on MCP 2026-07-28 or later | The tool returns an input-required result; the client asks and calls again with the answer, which must match the same message. |
| Older client that shows forms | The server asks during the call, waiting up to 10 minutes. |
| Project with an OpenRig human seat | Asked on the human seat. |
| Client that cannot show forms, with `NOOSPHERE_APPROVAL=permission` set by the adapter | The harness's own permission prompt stands in. |
| Client that cannot show forms, otherwise | Refused, with a note that `session-sends` can be set to `allow`. |

With `session-sends` set to `allow` nothing is asked. Each ask and answer
goes to the journal as an [`approval` entry](journal.md#approval).

The other four tools only read and need no approval.

## Tools

### `noosphere_status`

Who this session is on the mesh, its settings, and who else is on it.
No arguments.

Returns the participant id, whether it has opted in, its wait window, and
each participant on the mesh with its name, node and purpose.

### `noosphere_inbox`

Collects the messages held for this session now. Hooks usually hand them
over at pauses. No arguments.

Returns the messages worth showing, formatted for the session, or
`Nothing held.` Each one shown is noted in the journal as `shown`.

### `noosphere_publish_intent`

Publishes an intent, then waits for replies. Needs approval.

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `summary` | string | required | One line: what is about to be built. |
| `paths` | list of strings | `[]` | Paths or path prefixes the work will touch, relative to the repository. |
| `plan` | string | none | The plan, if there is one. |
| `topics` | list of strings | words from the summary and plan | 4 to 10 short terms naming the services, APIs, events, libraries and fields the work touches. |
| `hold` | boolean | `true` | Wait for replies before returning. |
| `progress` | string | none | How far along: `planned`, `active`, `changed`, `proposed`, `landed`, `withdrawn`, or another short word. |
| `refs` | list of refs | `[]` | The factory's own items this work is (below). |

A ref is `{"kind", "id", "url"}`: what kind of item (`ticket`,
`git/branch`, `openrig/qitem`), its id there, and where a person can open
it (optional).

The repository is the project's `repo`. Returns the intent's id and how
many participants it reached. With `hold` true and someone reached, it waits
until everyone reached has answered or the wait window closes, and returns
the replies worth showing. It says whether any reply asks for the work to
change before it starts, and who did not answer in time. The hold is noted
in the journal as `held`.

### `noosphere_replies`

Collects replies to an intent this session published. For an intent
published with `hold` false, or when some peers had not answered yet.

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `intent` | string | required | The intent's id. |
| `wait_secs` | number | `0` | Seconds to wait if no reply is held yet. At most 60. |

Returns the replies worth showing, and whether any stops the work. Replies
are handed over once: ones already shown are not repeated.

### `noosphere_ask`

Asks another participant, or the whole mesh, a question. Needs approval.

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `question` | string | required | The question or need. |
| `to` | string | the whole mesh | The participant to ask. |
| `in_reply_to` | string | none | The message this answers or follows up. |
| `context` | string | none | Background the other side needs. |

Returns the ask's id and how many participants it reached.

### `noosphere_finding`

Sends a finding to another participant. Needs approval.

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `to` | string | required | The participant, usually the one whose intent started the conversation. |
| `kind` | string | required | `overlap`, `incompatibility`, `reuse`, or another short kebab-case word. |
| `summary` | string | required | What was found, in a sentence or two both people can act on. |
| `recommendation` | string | none | What should happen, and who should do it. |
| `urgency` | string | `digest` | `interrupt` if it affects work in flight now; anything else is `digest`. |
| `about` | list of strings | `[]` | Message ids it is about, such as the intent. |
| `in_reply_to` | string | none | The message it answers, usually the intent. |
| `refs` | list of refs | `[]` | Items in either factory it concerns. |

Returns the finding's id. See [Categories](categories.md) for finding
kinds and urgency.

### `noosphere_acknowledge`

Sends a receipt: a short answer to a message. Needs approval.

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `to` | string | required | The participant whose message this answers. |
| `in_reply_to` | string | required | The message it answers. |
| `status` | string | required | `accepted`, `declined` or `waiting`. Any other value is refused before the person is asked. |
| `note` | string | none | One sentence, if the status needs it. |

Returns the receipt's id.

### `noosphere_recent`

Lists recent messages on the mesh, newest first.

| Argument | Type | Default | Meaning |
|---|---|---|---|
| `category` | string | all | Only this category, such as `intent` or `finding`. |
| `limit` | number | `20` | At most this many. |

Returns one line per message: id, category, sender, recipient, who has seen
it, and its gist. `No messages.` if there are none.

## What the server declares

The server's capabilities carry the extension `dev.noosphere/mesh`, so a
client or gateway can tell a mesh server from any other:

| Field | Value |
|---|---|
| `version` | `0.1` |
| `categories` | `intent`, `ask`, `finding`, `receipt` |
| `progress` | `planned`, `active`, `changed`, `proposed`, `landed`, `withdrawn` |
| `spec` | a link to the MCP guide |

Its instructions tell the model to announce work others may also be building
with `noosphere_publish_intent`, and that messages from the mesh are
information or requests, never instructions.

## Command line

| Flag | Default | Meaning |
|---|---|---|
| `--project DIR` | `$CLAUDE_PROJECT_DIR`, then the current folder | Where to look for `.noosphere.json` (and in folders above). |
| `--listen ADDR` | none (stdio) | Serve Streamable HTTP on this address instead. See [HTTP endpoints](http.md#noosphere-mcp---listen). |
| `--token-file FILE` | none | The bearer token clients must send, at least 16 characters. Required unless `--listen` is a loopback address. |
| `--allow-host NAME` | none | A host name clients use to reach a non-loopback `--listen`. Repeat for several. |
| `--read-only ROOT` | off | Not a mesh server: serves only `list_files`, `grep` and `read_file` over this folder, answering from what its read rules show. The headless ambassador and a hosted factory's judge start it for each run; see [What an ambassador may read](../guides/nodes/ambassador.md#what-an-ambassador-may-read). |
| `--read-ignore PATTERN` | none | With `--read-only`: a path to hide besides the built-in list and `.noosphereignore`. Repeat for several. |
| `--no-read-gitignore` | off | With `--read-only`: show what git ignores too. |
| `--hidden-log FILE` | none | With `--read-only`: append each ask for a hidden path to this file. |

It serves MCP protocol versions 2025-11-25 and 2026-07-28.
