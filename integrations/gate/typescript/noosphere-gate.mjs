// The Noosphere gate as a Claude Agent SDK (TypeScript) PreToolUse hook.
//
//   import { query } from "@anthropic-ai/claude-agent-sdk";
//   import { noospherePreToolUse } from "./noosphere-gate.mjs";
//   query({ prompt, options: { hooks: { PreToolUse: [{ hooks: [noospherePreToolUse] }] } } });
//
// Same answers as the Python shim: allow adds nothing, ask and deny become
// the hook's decisions, defer ends the turn so it can be resumed. Where the
// gate is: NOOSPHERE_GATE_URL (and NOOSPHERE_GATE_TOKEN), else the
// `noosphere gate` command. NOOSPHERE_GATE_ON_ERROR=deny fails closed.
import { spawnSync } from "node:child_process";

export async function askGate(request) {
  const url = process.env.NOOSPHERE_GATE_URL;
  try {
    if (url) {
      const headers = { "Content-Type": "application/json" };
      if (process.env.NOOSPHERE_GATE_TOKEN) headers.Authorization = `Bearer ${process.env.NOOSPHERE_GATE_TOKEN}`;
      const res = await fetch(url, { method: "POST", headers, body: JSON.stringify(request), signal: AbortSignal.timeout(10000) });
      if (!res.ok) throw new Error(`the gate answered ${res.status}`);
      return await res.json();
    }
    const args = process.env.NOOSPHERE_PROJECT ? ["--project", process.env.NOOSPHERE_PROJECT, "gate"] : ["gate"];
    const out = spawnSync(process.env.NOOSPHERE_BIN || "noosphere", args, { input: JSON.stringify(request), encoding: "utf8", timeout: 10000 });
    if (out.status !== 0) throw new Error(out.stderr || out.error?.message || "the gate failed");
    return JSON.parse(out.stdout);
  } catch (e) {
    console.error(`Noosphere: the gate could not be asked (${e.message}); answering ${process.env.NOOSPHERE_GATE_ON_ERROR || "allow"}.`);
    return { verdict: process.env.NOOSPHERE_GATE_ON_ERROR || "allow", reason: `Noosphere: the gate could not be asked (${e.message}).` };
  }
}

export function toHookOutput(decision) {
  const verdict = decision.verdict || "allow";
  if (verdict === "allow") return {};
  const out = { hookEventName: "PreToolUse", permissionDecision: verdict };
  const reason = decision.reason || (verdict === "defer" ? `Noosphere: held until a person answers (token ${decision.token}).` : undefined);
  if (reason) out.permissionDecisionReason = reason;
  return { hookSpecificOutput: out };
}

export async function noospherePreToolUse(input, toolUseID) {
  const decision = await askGate({ tool: input.tool_name || "", args: input.tool_input || {}, call: toolUseID, session: input.session_id });
  return toHookOutput(decision);
}
