import { expect, test } from "vitest";
import { type AgentEvent, explain, initial, reduce, type State } from "./state";

const play = (events: AgentEvent[], from: State = initial) => events.reduce<State>(reduce, from);
const start: AgentEvent = { type: "started", goal: "Tidy up" };

test("a stop clears an open approval, so a stale Allow button cannot linger", () => {
  const s = play([start, { type: "approval", id: 1, description: "Click Send", reason: "", risk: "high", window: "Mail" }]);
  expect(s.prompt).not.toBeNull();
  const stopped = play([{ type: "finished", outcome: { status: "stopped", reason: "user" } }], s);
  expect(stopped.prompt).toBeNull();
  expect(stopped.phase).toBe("finished");
});

test("continuing a task keeps its log and a new task clears it", () => {
  const s = play([start, { type: "action_done", description: "Open Notepad", result: "ok" }]);
  expect(play([start], s).entries).toHaveLength(1);
  expect(play([{ type: "started", goal: "Other" }], s).entries).toHaveLength(0);
});

test("the log is bounded and its keys stay unique", () => {
  const s = play([start, ...Array.from({ length: 100 }, (): AgentEvent => ({ type: "said", text: "x" }))]);
  expect(s.entries).toHaveLength(60);
  expect(new Set(s.entries.map((e) => e.id)).size).toBe(60);
});

test("only unfinished tasks can continue", () => {
  expect(explain({ status: "completed", summary: "" }).canContinue).toBe(false);
  expect(explain({ status: "stopped", reason: "takeover" }).canContinue).toBe(true);
});
