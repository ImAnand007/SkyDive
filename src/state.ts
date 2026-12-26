export type Risk = "low" | "moderate" | "high" | "critical";

export type Outcome =
  | { status: "completed"; summary: string }
  | { status: "gave_up"; reason: string }
  | { status: "stopped"; reason: "user" | "takeover" | "shutdown" }
  | { status: "limit_reached"; reason: string }
  | { status: "failed"; error: string };

/** Mirrors AgentEvent in crates/core/src/ports.rs, plus the two prompts the app adds. */
export type AgentEvent =
  | { type: "started"; goal: string }
  | { type: "looking" }
  | { type: "thinking" }
  | { type: "acting"; description: string }
  | { type: "action_done"; description: string; result: string }
  | { type: "rejected"; description: string; reason: string }
  | { type: "said"; text: string }
  | { type: "usage"; input_tokens: number; output_tokens: number; step: number; max_steps: number }
  | { type: "finished"; outcome: Outcome }
  | { type: "approval"; id: number; description: string; reason: string; risk: Risk; window: string }
  | { type: "question"; id: number; question: string };

export type Entry = { id: number; kind: "did" | "blocked" | "said"; text: string; detail?: string };

export type State = {
  phase: "idle" | "running" | "finished";
  goal: string;
  status: string;
  entries: Entry[];
  step: number;
  maxSteps: number;
  tokens: number;
  prompt: Extract<AgentEvent, { type: "approval" | "question" }> | null;
  outcome: Outcome | null;
};

export const initial: State = {
  phase: "idle",
  goal: "",
  status: "",
  entries: [],
  step: 0,
  maxSteps: 40,
  tokens: 0,
  prompt: null,
  outcome: null,
};

const add = (s: State, e: Omit<Entry, "id">): Entry[] => [...s.entries, { ...e, id: (s.entries.at(-1)?.id ?? 0) + 1 }].slice(-60);

export function reduce(s: State, e: AgentEvent | { type: "answered" }): State {
  switch (e.type) {
    case "started":
      return { ...initial, phase: "running", goal: e.goal, status: "Getting ready", entries: s.goal === e.goal ? s.entries : [] };
    case "looking":
      return { ...s, status: "Looking at the screen" };
    case "thinking":
      return { ...s, status: "Deciding what to do" };
    case "acting":
      return { ...s, status: e.description };
    case "action_done":
      return { ...s, entries: add(s, { kind: "did", text: e.description, detail: e.result }) };
    case "rejected":
      return { ...s, entries: add(s, { kind: "blocked", text: `Not done: ${e.description}`, detail: e.reason }) };
    case "said":
      return { ...s, entries: add(s, { kind: "said", text: e.text }) };
    case "usage":
      return { ...s, step: e.step, maxSteps: e.max_steps, tokens: e.input_tokens + e.output_tokens };
    case "approval":
      return { ...s, prompt: e, status: "Waiting for your approval" };
    case "question":
      return { ...s, prompt: e, status: "Waiting for your answer" };
    case "answered":
      return { ...s, prompt: null, status: "Continuing" };
    case "finished":
      return { ...s, phase: "finished", outcome: e.outcome, prompt: null, status: "" };
  }
}

export function explain(o: Outcome): { title: string; body: string; canContinue: boolean } {
  switch (o.status) {
    case "completed":
      return { title: "Done", body: o.summary, canContinue: false };
    case "gave_up":
      return { title: "Could not finish", body: o.reason, canContinue: false };
    case "failed":
      return { title: "Something went wrong", body: o.error, canContinue: true };
    case "limit_reached":
      return { title: "Paused at a limit", body: `${o.reason}. Continue to allow more.`, canContinue: true };
    case "stopped":
      return o.reason === "takeover"
        ? { title: "You took over", body: "Tiller let go when you used the mouse or keyboard.", canContinue: true }
        : { title: "Stopped", body: "Steps already done were not undone.", canContinue: true };
  }
}
