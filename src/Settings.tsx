import { type FormEvent, useState } from "react";
import { bridge, type Settings, type Status } from "./bridge";
import { choose, chosen, MODELS, usesClaude } from "./models";

type Props = { status: Status; onChange: (s: Status) => void; onError: (e: string) => void };

export function SettingsView({ status, onChange, onError }: Props) {
  const [key, setKey] = useState("");
  const s = status.settings;
  const run = (p: Promise<Status>) => {
    onError("");
    p.then(onChange, (e) => onError(String(e)));
  };
  const save = (next: Settings) => run(bridge.save(next));
  const saveKey = (e: FormEvent) => {
    e.preventDefault();
    run(bridge.saveKey(key.trim()));
    setKey("");
  };

  return (
    <div className="settings">
      <fieldset>
        <legend>What does the thinking</legend>
        {MODELS.map((m) => (
          <label key={m.id} className="choice">
            <input type="radio" name="model" checked={chosen(s) === m.id} onChange={() => save(choose(s, m.id))} />
            <span>{m.name}</span>
            <small>{m.note}</small>
          </label>
        ))}
      </fieldset>

      {usesClaude(s) && (
        <>
          <form onSubmit={saveKey}>
            <label htmlFor="key">Claude API key</label>
            <div className="row">
              <input id="key" type="password" autoComplete="off" value={key} onChange={(e) => setKey(e.target.value)} placeholder={status.has_key ? "Saved. Paste to replace" : "Paste your key"} />
              <button disabled={!key.trim()}>Save</button>
              {status.has_key && (
                <button type="button" className="quiet" onClick={() => run(bridge.saveKey(""))}>
                  Remove
                </button>
              )}
            </div>
            <small>Kept in Windows Credential Manager. While a task runs, screenshots of the current monitor are sent to Anthropic.</small>
          </form>
          <Segments
            name="effort"
            legend="Thinking per step"
            value={s.effort}
            options={[["low", "Quick"], ["medium", "Balanced"], ["high", "Careful"]]}
            onPick={(effort) => save({ ...s, effort })}
          />
        </>
      )}

      <Segments
        name="autonomy"
        legend="Ask me before"
        value={s.autonomy}
        options={[["ask_risky", "Risky actions"], ["ask_always", "Every action"]]}
        onPick={(autonomy) => save({ ...s, autonomy })}
      />

      <dl>
        <dt>Show Tiller</dt>
        <dd>{status.shortcuts.show ?? "Tray icon"}</dd>
        <dt>Stop at once</dt>
        <dd>{status.shortcuts.stop ?? "Stop button"}</dd>
        <dt>Take over</dt>
        <dd>Use your mouse or keyboard</dd>
      </dl>
    </div>
  );
}

type SegmentsProps<T extends string> = { name: string; legend: string; value: T; options: [T, string][]; onPick: (v: T) => void };

function Segments<T extends string>({ name, legend, value, options, onPick }: SegmentsProps<T>) {
  return (
    <fieldset>
      <legend>{legend}</legend>
      <div className="segments">
        {options.map(([id, label]) => (
          <label key={id}>
            <input type="radio" name={name} checked={value === id} onChange={() => onPick(id)} />
            <span>{label}</span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}
