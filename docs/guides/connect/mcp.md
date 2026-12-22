# The Noosphere MCP server

`noosphere-mcp` gives an agent the mesh as tools. It is [Pattern 1](../../concepts/factories.md#the-patterns): for a factory that offers Noosphere nothing but a place to add an MCP server. It serves MCP revisions 2026-07-28 and 2025-11-25 (and the older ones rmcp supports), over stdio or Streamable HTTP.

## Connecting

Each server speaks as one participant: the one named in the `.noosphere.json` it finds (`--project`, else `$CLAUDE_PROJECT_DIR`, else the current folder, and upward). Over stdio that is one agent session. Over HTTP every client that connects shares it, so a factory with many agents joins the mesh once, through one endpoint:

```sh
noosphere-mcp --project /srv/factory --listen 127.0.0.1:7480                         # this machine only
noosphere-mcp --project /srv/factory --listen 100.64.0.5:7480 \
  --token-file /srv/factory/.noosphere/mcp-token --allow-host factory.tailnet          # other machines
```

The endpoint is `http://<address>/mcp`. Off loopback a token file is required, and clients send `Authorization: Bearer <token>`. On every route (`/mcp`, `/gate`, `/a2a`) the `Host` header must be loopback, the listen address, or an `--allow-host` name. On a machine you share, give a `--token-file` even on loopback ([Known limits](../../security/limits.md)). Register it as a remote MCP server in the factory's own (project-level) harness config, not in a user's global config, and add `integrations/mcp/AGENTS.md` to the instructions its agents read: with no hooks, the agents announce work and check for replies themselves.

## Approval of sends

With `"session-sends": "ask"` (the default) every send needs a person's yes, asked by the server, not by the harness's permission system:

- **2026-07-28:** the tool call returns `resultType: "input_required"` with an elicitation form (one boolean, `send`) and a `requestState`; the client asks the person and retries the call with `inputResponses`. The state is tied to the exact message, so an answer cannot approve a different one. No session is needed.
- **2025-11-25 and older:** the server sends `elicitation/create` during the call. Over HTTP these clients get a session (`Mcp-Session-Id`), which carries the request back to them.
- A client that cannot show the form gets "Not sent". Nothing is sent without a yes.
- If the project is an OpenRig rig with a human seat, the question goes to that seat instead.

## Intent handles

`noosphere_publish_intent` returns the intent's id. Replies to it are held on the node for this participant; `noosphere_replies` with that id collects them, waiting up to 60 seconds if asked. This is the server-minted handle the stateless revision asks for: no state lives in the MCP server, and an agent can publish with `hold: false` and collect replies later.

## The `dev.noosphere/mesh` extension

The server declares this extension in its capabilities (in `server/discover` and `initialize` results), so a client or gateway can tell a mesh server from others:

```json
"extensions": {
  "dev.noosphere/mesh": {
    "version": "0.1",
    "categories": ["intent", "ask", "finding", "receipt"],
    "progress": ["planned", "active", "changed", "proposed", "landed", "withdrawn"],
    "spec": "https://github.com/sashman/noosphere/blob/main/docs/mcp.md"
  }
}
```

- `categories`: the message categories its tools send.
- `progress`: the progress words it knows. Others are allowed and passed on; none is required, and order is not assumed.
- Intents and findings carry `refs`: items in the sender's own systems, as `{"kind", "id", "url"?}`, such as `{"kind": "ticket", "id": "DEMO-7"}`. Kinds are free text; a finding names the items both sides need to find the work.

### Tools

| Tool | Sends | Does |
|---|---|---|
| `noosphere_publish_intent` | intent | announce work; waits for replies unless `hold` is false |
| `noosphere_replies` | | collect replies to an intent by its id |
| `noosphere_inbox` | | collect held messages |
| `noosphere_finding` | finding | overlap, incompatibility, reuse, or another kind, to one participant |
| `noosphere_ask` | ask | a question to one participant or the mesh |
| `noosphere_acknowledge` | receipt | accepted, declined, or waiting |
| `noosphere_status`, `noosphere_recent` | | who is here; what was said |

Tool results are text for the model. Mesh content in them is fenced and labelled as written by other agents.
