import type { Settings } from "./bridge";

/** Practice mode is stored as its own flag, but to the person it is one more choice of brain. */
export const PRACTICE = "practice";

export const MODELS = [
  { id: "local", name: "On this PC", note: "Free. Slower, and best for short tasks. Screenshots stay here." },
  { id: "claude-opus-5-6", name: "Claude Opus 5.6", note: "Paid. Most capable." },
  { id: "claude-sonnet-5-6", name: "Claude Sonnet 5.6", note: "Paid. Half the price of Opus." },
  { id: "claude-haiku-5-5", name: "Claude Haiku 5.5", note: "Paid. Cheapest Claude model." },
  { id: PRACTICE, name: "Practice", note: "No AI. Only opens apps and types, like “open Notepad and type hello”." },
];

export const chosen = (s: Settings) => (s.practice ? PRACTICE : s.model);
export const choose = (s: Settings, id: string): Settings => (id === PRACTICE ? { ...s, practice: true } : { ...s, practice: false, model: id });
export const usesClaude = (s: Settings) => chosen(s).startsWith("claude");
