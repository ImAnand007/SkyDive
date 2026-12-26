import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AgentEvent } from "./state";

export type Settings = {
  model: string;
  effort: "low" | "medium" | "high";
  autonomy: "ask_always" | "ask_risky";
  practice: boolean;
};
export type Status = { settings: Settings; has_key: boolean; shortcuts: { show: string | null; stop: string | null } };

export const bridge = {
  status: () => invoke<Status>("status"),
  start: (goal: string) => invoke<void>("start", { goal }),
  resume: (note: string) => invoke<void>("resume", { note }),
  correct: (text: string) => invoke<void>("correct", { text }),
  stop: () => invoke<void>("stop"),
  approve: (id: number, yes: boolean) => invoke<void>("approve", { id, yes }),
  answer: (id: number, text: string) => invoke<void>("answer", { id, text }),
  save: (settings: Settings) => invoke<Status>("save_settings", { settings }),
  saveKey: (key: string) => invoke<Status>("save_key", { key }),
  fit: (height: number) => invoke<void>("fit", { height }),
  hide: () => invoke<void>("hide"),
  onEvent: (f: (e: AgentEvent) => void) => listen<AgentEvent>("agent", (e) => f(e.payload)),
  onShown: (f: () => void) => listen("shown", f),
};
