import { expect, test } from "vitest";
import type { Settings } from "./bridge";
import { choose, chosen, usesClaude } from "./models";

const s: Settings = { model: "claude-opus-5-6", effort: "low", autonomy: "ask_risky", practice: false };

test("practice mode is a choice that remembers the model behind it", () => {
  const p = choose(s, "practice");
  expect(p).toEqual({ ...s, practice: true });
  expect([chosen(p), usesClaude(p)]).toEqual(["practice", false]);
  expect(choose(p, "local")).toEqual({ ...s, model: "local" });
});

test("only Claude models need a key", () => {
  expect(usesClaude(s)).toBe(true);
  expect(usesClaude(choose(s, "local"))).toBe(false);
});
