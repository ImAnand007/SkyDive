# Tiller

A Windows desktop agent. You type a request; it looks at the screen, chooses one action at a time, checks it against the live desktop, and performs it with the real mouse and keyboard. It is an independent project and uses no OpenAI code or services.

## Run it

Needs Rust (MSVC), the Visual Studio C++ Build Tools and Node.

```powershell
npm install
npm run tauri dev
```

`npm run tauri build` makes an installer in `target/release/bundle`.

Then pick a model at the bottom of the panel:

- **On this PC** is free and keeps screenshots on the computer. It needs [Ollama](https://ollama.com) and one download, `ollama pull qwen3.5:4b` (3.3 GB, for a graphics card with about 6 GB). It is slower and makes more mistakes, and the first task after a break can take a minute to start.
- **Claude** is paid. Paste an API key in Settings, or set `ANTHROPIC_API_KEY`.
- **Practice** uses no AI and only understands "open Notepad and type hello".

| Control | Effect |
|---|---|
| Ctrl+Alt+Space | Show the panel (if another app uses it: Ctrl+Shift+Space, then Ctrl+Alt+S) |
| Ctrl+Alt+Backspace | Stop at once (otherwise Ctrl+Alt+End) |
| Your mouse or keyboard | Takes over; press Continue to hand back |

## How it is put together

| Part | Job |
|---|---|
| `crates/core` | Agent loop, risk rules, action checks, stop. No Windows, network or UI code |
| `crates/windows` | Screen capture, UI Automation, input, takeover hooks |
| `crates/claude` | Turns a screen into a request and a reply into an action |
| `crates/local` | The same, for a small model run by Ollama |
| `src-tauri`, `src` | The app shell and the panel |

## Safety rules

They live in `crates/core/src/risk.rs` and `broker.rs`, and the model cannot change them.

- Before each action the target is looked up again. If the window, the control or the pixels around it changed, nothing is clicked.
- Sending, publishing, installing, running commands, paying, deleting and similar actions need your approval, based on what the control really says. An approval covers one action.
- Password fields, password managers, Windows security prompts and card numbers are refused.
- There is no "run a command" action.

These are word and context rules, so they can miss a risky button with an unusual or non-English name. Set "Ask me before" to "Every action" for anything that matters.

## Data

While a task runs, screenshots of the monitor in use and the names of its controls go to Anthropic if a Claude model is chosen. With "On this PC" they stay on the computer. Tiller keeps none of them on disk. The API key is in Windows Credential Manager. The app used to be called SkyDive, and its saved key, settings folder and code packages still use that name.

## Tests

```powershell
cargo test --workspace
npm test
```

One more test drives a real window with your real mouse and keyboard, so leave them alone while it runs:

```powershell
cargo test -p skydive-windows --test live -- --ignored --nocapture
```

## Not built yet

Voice, drawing on the screen, streaming screen capture, macOS and Linux, automatic updates. Windows running as administrator cannot be controlled unless Tiller is too.
