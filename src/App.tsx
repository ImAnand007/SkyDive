import { type FormEvent, type KeyboardEvent, useEffect, useReducer, useRef, useState } from "react";
import { bridge, type Status } from "./bridge";
import { choose, chosen, MODELS, usesClaude } from "./models";
import { SettingsView } from "./Settings";
import { explain, initial, reduce, type State } from "./state";

export function App() {
  const [state, send] = useReducer(reduce, initial);
  const [status, setStatus] = useState<Status | null>(null);
  const [view, setView] = useState<"task" | "settings">("task");
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const panel = useRef<HTMLElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    const offs = [bridge.onEvent(send), bridge.onShown(() => input.current?.focus())];
    bridge.status().then(setStatus, (e) => setError(String(e)));
    return () => offs.forEach((off) => void off.then((f) => f()));
  }, []);

  // The window follows the panel's height.
  useEffect(() => {
    const el = panel.current!;
    const watch = new ResizeObserver(() => void bridge.fit(Math.ceil(el.getBoundingClientRect().height)).catch(() => {}));
    watch.observe(el);
    return () => watch.disconnect();
  }, []);

  const attempt = (p: Promise<unknown>) => {
    setError("");
    p.catch((e) => setError(String(e)));
  };

  const running = state.phase === "running";
  const settings = status?.settings;
  const needsKey = status !== null && usesClaude(status.settings) && !status.has_key;
  const blocked = needsKey && !running;

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const t = text.trim();
    if (!t || blocked) return;
    setText("");
    if (state.prompt?.type === "question") {
      attempt(bridge.answer(state.prompt.id, t));
      send({ type: "answered" });
    } else {
      attempt(state.phase === "running" ? bridge.correct(t) : bridge.start(t));
    }
  };

  const placeholder =
    state.prompt?.type === "question" ? "Type your answer" : running ? "Add or correct something" : "What should I do on this computer?";

  const enter = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      e.currentTarget.form?.requestSubmit();
    }
  };

  // The window grows upwards from its bottom edge. What must stay under the pointer, above all
  // Stop, is therefore at the bottom, and everything that grows is above it.
  const mood = running ? (state.prompt ? "waiting" : "working") : (state.outcome?.status ?? "idle");
  const asking = state.prompt?.type === "approval";
  const typed = text.trim() !== "";

  if (view === "settings" && !running && status) {
    return (
      <main ref={panel} className="panel">
        <header data-tauri-drag-region>
          <h1 data-tauri-drag-region>Settings</h1>
          <button className="second" onClick={() => setView("task")}>
            Done
          </button>
        </header>
        <SettingsView status={status} onChange={setStatus} onError={setError} />
        <Notice text={error} />
      </main>
    );
  }

  return (
    <main ref={panel} className="panel">
      {state.phase !== "idle" && (
        <section className="task" aria-label="Current task">
          <h1 title={state.goal} data-tauri-drag-region>
            {state.goal}
          </h1>
          {running ? (
            <Descent state={state} />
          ) : (
            <>
              <Result state={state} onContinue={() => attempt(bridge.resume(""))} />
              {state.entries.length > 0 && (
                <details>
                  <summary>What I did ({state.entries.length})</summary>
                  <Descent state={state} />
                </details>
              )}
            </>
          )}
        </section>
      )}
      {state.prompt?.type === "approval" && (
        <Approval
          key={state.prompt.id}
          prompt={state.prompt}
          onAnswer={(yes) => {
            attempt(bridge.approve((state.prompt as { id: number }).id, yes));
            send({ type: "answered" });
          }}
        />
      )}
      {state.prompt?.type === "question" && <p className="question">{state.prompt.question}</p>}
      <Notice text={error} />
      {blocked && <p className="question">This model needs a Claude API key. Add one in Settings, or pick “On this PC” below, which is free.</p>}

      <form className="deck" onSubmit={submit}>
        <div className={`orb ${mood}`} data-tauri-drag-region aria-hidden />
        {asking ? (
          <p className="hold">Waiting for you</p>
        ) : (
          <textarea ref={input} autoFocus rows={1} value={text} maxLength={2000} onChange={(e) => setText(e.target.value)} onKeyDown={enter} placeholder={placeholder} aria-label={placeholder} />
        )}
        {running && typed && !asking && <button className="second">{state.prompt ? "Answer" : "Add"}</button>}
        {running ? (
          <button type="button" className="stop" onClick={() => attempt(bridge.stop())}>
            Stop
          </button>
        ) : (
          <button className="go" aria-label="Start" disabled={!typed || blocked}>
            <svg viewBox="0 0 16 16" aria-hidden>
              <path d="M8 13V3M3.5 7.5 8 3l4.5 4.5" />
            </svg>
          </button>
        )}
      </form>

      <footer data-tauri-drag-region>
        {running ? (
          <>
            <progress max={state.maxSteps} value={state.step} aria-label="Steps used" />
            <span>
              Step {Math.max(state.step, 1)} of {state.maxSteps}
            </span>
          </>
        ) : (
          <>
            {settings && (
              <select aria-label="Model" value={chosen(settings)} onChange={(e) => attempt(bridge.save(choose(settings, e.target.value)).then(setStatus))}>
                {MODELS.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.name}
                  </option>
                ))}
              </select>
            )}
            <button className="quiet" onClick={() => setView("settings")}>
              Settings
            </button>
            <button className="quiet" onClick={() => attempt(bridge.hide())}>
              Hide
            </button>
          </>
        )}
      </footer>
    </main>
  );
}

function Notice({ text }: { text: string }) {
  return text ? (
    <p className="notice" role="alert">
      {text}
    </p>
  ) : null;
}

/** What was done, falling down one line to what is happening now. */
function Descent({ state }: { state: State }) {
  const list = useRef<HTMLOListElement>(null);
  useEffect(() => {
    list.current?.scrollTo(0, list.current.scrollHeight);
  }, [state.entries.length, state.phase]);
  const live = state.phase === "running" && !state.prompt;
  if (state.entries.length === 0 && !live) return null;
  return (
    <div className="descent">
      {state.entries.length > 0 && (
        <ol ref={list} tabIndex={0} aria-label="What SkyDive did">
          {state.entries.map((e) => {
            // That the screen changed is the normal case, so only say when it did not.
            const odd = e.detail && !e.detail.startsWith("the screen changed");
            return (
              <li key={e.id} className={e.kind === "did" && odd ? "unsure" : e.kind} title={e.text}>
                <span>{e.text}</span>
                {odd && <small>{e.detail}</small>}
              </li>
            );
          })}
        </ol>
      )}
      {live && (
        <p role="status" className="now">
          <span>{state.status}</span>
        </p>
      )}
    </div>
  );
}

type ApprovalPrompt = Extract<NonNullable<State["prompt"]>, { type: "approval" }>;

function Approval({ prompt, onAnswer }: { prompt: ApprovalPrompt; onAnswer: (yes: boolean) => void }) {
  // A short hold on both levels, so a click meant for something else cannot approve.
  const [ready, setReady] = useState(false);
  const critical = prompt.risk === "critical";
  useEffect(() => {
    const t = setTimeout(() => setReady(true), critical ? 2000 : 600);
    return () => clearTimeout(t);
  }, [critical]);
  return (
    <section className={`approval ${prompt.risk}`} role="alertdialog" aria-labelledby="approval-title" aria-describedby="approval-why">
      <h3 id="approval-title">{prompt.description}</h3>
      <p id="approval-why">
        {prompt.reason}. In “{prompt.window || "the current window"}”.{critical && " This may not be reversible."}
      </p>
      <div className="choices">
        <button className="second" autoFocus onClick={() => onAnswer(false)}>
          Don’t allow
        </button>
        <button disabled={!ready} onClick={() => onAnswer(true)}>
          Allow once
        </button>
      </div>
    </section>
  );
}

function Result({ state, onContinue }: { state: State; onContinue: () => void }) {
  const r = explain(state.outcome!);
  return (
    <section className={`result ${state.outcome!.status}`}>
      <h3>{r.title}</h3>
      <p>{r.body}</p>
      {state.tokens > 0 && (
        <small>
          {state.step} steps, {state.tokens.toLocaleString()} tokens
        </small>
      )}
      {r.canContinue && <button className="second" onClick={onContinue}>Continue</button>}
    </section>
  );
}
