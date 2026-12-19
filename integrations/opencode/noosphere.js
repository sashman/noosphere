// Noosphere adapter for opencode (plugin API 1.x).
//
// opencode has no command hooks, so this plugin calls the same handlers
// Claude Code and Codex run as hooks (`noosphere hook <event> --agent
// opencode`), with the same JSON, when opencode's own events fire:
//
//   session starts (first message)  -> session-start: join; context for the model
//   the human sends a message       -> user-prompt-submit: held messages as context
//   plan agent -> another agent     -> pre-plan: publish the plan, hold for replies
//   the session goes idle           -> stop: hand over what arrived during the turn,
//                                      else watch: wake the session when something
//                                      arrives (exit code 2, text on stderr)
//   before every tool call          -> guard: refuse edits and commands in a turn
//                                      the human did not start
//
// It never breaks a session: when the project is not on the mesh, the node
// is down, or the noosphere command fails, the handlers print nothing and
// the plugin does nothing. Installed by integrations/opencode/setup-project.sh.

import { spawn } from "node:child_process";

const BIN = "NOOSPHERE_BIN";
// What every message this plugin puts in front of the session starts with,
// so it is not taken for the human's own prompt.
const MARK = "[noosphere]";

export const NoospherePlugin = async ({ client, directory }) => {
  const parents = new Map(); // child session -> parent
  const started = new Map(); // root session -> session-start promise
  const lastAgent = new Map(); // root session -> agent of its last message
  const watchers = new Map(); // root session -> watch process
  const busy = new Set(); // root sessions with a turn running
  const greeted = new Set(); // root sessions told they are on the mesh

  const rootOf = (id) => {
    let s = id;
    for (let i = 0; i < 16 && parents.has(s); i++) s = parents.get(s);
    return s;
  };

  // Runs one handler. Resolves {code, out, err}; never rejects.
  const hook = (event, input, timeoutMs = 60_000) =>
    new Promise((resolve) => {
      const env = { ...process.env };
      delete env.CLAUDE_PROJECT_DIR; // the handlers would prefer it to cwd
      let child;
      try {
        child = spawn(BIN, ["hook", event, "--agent", "opencode"], {
          env,
          cwd: directory,
          stdio: ["pipe", "pipe", "pipe"],
        });
      } catch {
        return resolve({ code: -1, out: "", err: "" });
      }
      let out = "";
      let err = "";
      const timer =
        timeoutMs > 0 ? setTimeout(() => child.kill("SIGTERM"), timeoutMs) : undefined;
      child.stdout.on("data", (d) => (out += d));
      child.stderr.on("data", (d) => (err += d));
      child.on("error", () => resolve({ code: -1, out, err }));
      child.on("close", (code) => {
        if (timer) clearTimeout(timer);
        if (watchers.get(input.session_id) === child) watchers.delete(input.session_id);
        resolve({ code, out, err });
      });
      child.stdin.on("error", () => {});
      child.stdin.end(JSON.stringify({ cwd: directory, ...input }));
      if (event === "watch") watchers.set(input.session_id, child);
    });

  const output = (out) => {
    try {
      return out.trim() ? JSON.parse(out.trim().split("\n").pop()) : {};
    } catch {
      return {};
    }
  };

  const contextOf = (out) => output(out).hookSpecificOutput?.additionalContext;
  const denialOf = (out) => {
    const h = output(out).hookSpecificOutput;
    return h?.permissionDecision === "deny" ? h.permissionDecisionReason : undefined;
  };

  let partSeq = 0;
  const textPart = (text, message) => ({
    id: `prt_noosphere${Date.now()}${partSeq++}`,
    sessionID: message?.sessionID,
    messageID: message?.id,
    type: "text",
    text,
    synthetic: true,
  });

  // Puts text in front of the session as a new turn.
  const inject = async (session, text) => {
    try {
      await client.session.promptAsync({
        path: { id: session },
        body: { parts: [{ type: "text", text: `${MARK}\n${text}` }] },
      });
    } catch (e) {
      console.error(`noosphere: could not reach the session: ${e}`);
    }
  };

  const stopWatching = (session) => {
    const w = watchers.get(session);
    if (w) {
      watchers.delete(session);
      w.kill("SIGTERM");
    }
  };

  const watch = async (session) => {
    if (watchers.has(session) || busy.has(session)) return;
    const since = Date.now();
    const r = await hook("watch", { session_id: session }, 0);
    if (r.code === 2 && r.err.trim() && !busy.has(session)) {
      await inject(session, r.err.trim());
    } else if (r.code === 0 && Date.now() - since > 600_000 && !busy.has(session)) {
      // It ran its full time without anything arriving: watch again.
      watch(session);
    }
  };

  const start = (session) => {
    if (!started.has(session)) {
      started.set(
        session,
        hook("session-start", { session_id: session, source: "startup" }).then((r) =>
          contextOf(r.out),
        ),
      );
    }
    return started.get(session);
  };

  // The text of the plan agent's last answer in this session.
  const lastPlan = async (session) => {
    try {
      const r = await client.session.messages({ path: { id: session } });
      const msgs = r.data ?? r;
      for (let i = msgs.length - 1; i >= 0; i--) {
        const { info, parts } = msgs[i];
        if (info.role !== "assistant" || (info.mode ?? info.agent) !== "plan") continue;
        const text = parts
          .filter((p) => p.type === "text" && !p.synthetic)
          .map((p) => p.text)
          .join("\n")
          .trim();
        if (text) return text;
      }
    } catch (e) {
      console.error(`noosphere: could not read the plan: ${e}`);
    }
    return undefined;
  };

  return {
    "chat.message": async (input, out) => {
      const session = input.sessionID;
      if (!session || parents.has(session)) return;
      const prompt = out.parts
        .filter((p) => p.type === "text")
        .map((p) => p.text)
        .join("\n");
      const previous = lastAgent.get(session);
      lastAgent.set(session, input.agent);
      stopWatching(session);
      const first = await start(session);
      if (first && !greeted.has(session)) {
        greeted.add(session);
        out.parts.push(textPart(first, out.message));
      }
      // A wake-up or a hand-over this plugin sent is not the human's turn.
      if (prompt.startsWith(MARK)) return;
      const r = await hook("user-prompt-submit", { session_id: session, prompt });
      const held = contextOf(r.out);
      if (held) out.parts.push(textPart(held, out.message));
      if (previous === "plan" && input.agent !== "plan") {
        const plan = await lastPlan(session);
        if (plan) {
          // Holds up to the wait window, as the plan hook does in Claude Code.
          const p = await hook("pre-plan", { session_id: session, plan }, 180_000);
          if (p.err.trim()) console.error(p.err.trim());
          const stop = denialOf(p.out);
          if (stop) out.parts.push(textPart(stop, out.message));
        }
      }
    },

    "tool.execute.before": async (input) => {
      const session = rootOf(input.sessionID);
      const r = await hook("guard", { session_id: session, tool_name: input.tool }, 10_000);
      const refused = denialOf(r.out);
      if (refused) throw new Error(refused);
    },

    event: async ({ event }) => {
      const props = event.properties ?? {};
      switch (event.type) {
        case "session.created":
        case "session.updated": {
          const info = props.info;
          if (info?.id && info.parentID) parents.set(info.id, info.parentID);
          break;
        }
        case "session.status": {
          const session = props.sessionID;
          if (!session || parents.has(session)) break;
          const kind = typeof props.status === "string" ? props.status : props.status?.type;
          if (kind === "idle") busy.delete(session);
          else if (kind) {
            busy.add(session);
            stopWatching(session);
          }
          break;
        }
        case "session.idle": {
          const session = props.sessionID;
          if (!session || parents.has(session) || !started.has(session)) break;
          busy.delete(session);
          const r = await hook("stop", { session_id: session, stop_hook_active: false });
          const o = output(r.out);
          if (o.decision === "block" && o.reason) await inject(session, o.reason);
          else watch(session);
          break;
        }
        case "session.deleted": {
          const session = props.info?.id ?? props.sessionID;
          if (!session || !started.has(session)) break;
          stopWatching(session);
          await hook("session-end", { session_id: session });
          break;
        }
        default:
          break;
      }
    },
  };
};

