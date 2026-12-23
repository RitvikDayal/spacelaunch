# SpaceLaunch

**Your AI sees one app. Not your screen.**

Computer use for Claude Code and other AI apps on Windows and Linux. You pick the app, approve it, and SpaceLaunch asks again before anything risky. One Rust program: no background service, no account, no telemetry.

It works in three ways:

1. **Inside your AI app** (Claude Code, Codex, Cursor and others): the app gets tools to see and use a window. You stay on the plan you already pay for.
2. **With a model directly**: Ollama, llama.cpp, LM Studio, DeepSeek, xAI or OpenAI, over their chat API.
3. **By name**: `spacelaunch "use gemini to prepare notes on tides"` starts that AI with your request.

SpaceLaunch never reads or reuses the sign-in of another app. With a plan, that AI's own app does the talking.

## Install

**Download** the file for your system from [Releases](https://github.com/RitvikDayal/spacelaunch/releases/latest) and unpack it. The Windows program is not signed, so Windows may warn you the first time. You can check that a download was built here, from this code:

```
gh attestation verify spacelaunch-windows-x64.zip --repo RitvikDayal/spacelaunch
```

**Or build it** with [Rust](https://rustup.rs) 1.88 or newer:

```
cargo install --locked --git https://github.com/RitvikDayal/spacelaunch
```

Below, `PATH` is the full path of the program.

| System | State in 0.1 |
|---|---|
| Windows 11 | Works; see "Tested" |
| Linux, X11 | Works through controls only, no clicks by coordinates. Needs `zenity` |
| Linux, Wayland | Not tested. Build with `--features wayland` |
| macOS | Not written yet; it says so and exits |

## Use it inside your AI app

| App | Set up | Tested |
|---|---|---|
| Claude Code | `claude mcp add --scope user spacelaunch -- PATH` | yes |
| OpenCode | `opencode mcp add spacelaunch --global -- PATH` | started once |
| Codex, ChatGPT desktop | `codex mcp add spacelaunch -- PATH` | no |
| Grok CLI | `grok mcp add spacelaunch -- PATH` | no |
| Cursor | the block below in `~/.cursor/mcp.json` | no |
| Claude Desktop | the block below in `claude_desktop_config.json` | no |
| LM Studio | the block below in its `mcp.json` | no |

```json
{ "mcpServers": { "spacelaunch": { "command": "PATH", "args": [] } } }
```

"no" means the setup follows that app's documentation and has not been run by us. For a model that cannot read images, add `--text` after `PATH`.

Then ask: "use spacelaunch to fill in the form open in Chrome".

**Talking instead of typing** is up to your AI app; SpaceLaunch never opens the microphone. In Claude Code, `/voice tap` turns it on (needs a claude.ai sign-in; the audio goes to Anthropic).

## Use a model directly

```
spacelaunch run --model qwen3 "in Notepad, type a shopping list"                             # Ollama
spacelaunch run --url http://127.0.0.1:8080/v1 --model any "..."                             # llama.cpp
SPACELAUNCH_API_KEY=... spacelaunch run --url https://api.deepseek.com --model deepseek-flash "..."
```

The model gets SpaceLaunch's tools and nothing else: no shell, no files. It must support tool calls. Add `--text` if it cannot read images. Plain `http` is only accepted for this computer.

## Pick an AI by name

```
spacelaunch "use claude to research and build a clone of XYZ"
spacelaunch "can you check with grok what was the last session it completed"
spacelaunch "use deepseek to write the reply in Slack"
```

A name counts after *use, using, ask, with, via, let, have* or *tell*. Without one, the default is used.

Known names: `claude`, `chatgpt` or `codex`, `gemini`, `grok`, `cursor` (these start that AI's own app, which must be installed and signed in) and `deepseek` (reads `DEEPSEEK_API_KEY`). An AI started this way can only use your desktop if you also did its setup above.

## Settings

Optional. `%APPDATA%\spacelaunch\config.json` on Windows, `~/.config/spacelaunch/config.json` elsewhere, or the file named in `SPACELAUNCH_CONFIG`. A misspelled setting is an error, never ignored.

```json
{
  "default": "local",
  "agents": {
    "local": { "url": "http://127.0.0.1:11434/v1", "model": "qwen3", "images": false },
    "openai": { "url": "https://api.openai.com/v1", "model": "MODEL", "key_env": "OPENAI_API_KEY" },
    "claude": { "run": ["claude", "--model", "opus"] }
  },
  "always_ask": ["archive", "merge"],
  "never_apps": ["slack", "outlook"],
  "mode": "ask"
}
```

- `always_ask`: controls whose name contains one of these always need your yes.
- `never_apps`: apps that can never be shared, by the name `apps` lists.
- `mode`: how much it asks. `--no-ask` and `--dry-run` on the command line set it for one run.

| Mode | What it does |
|---|---|
| `ask` | The default: asks before sharing an app and before risky actions |
| `no-ask` | Asks nothing. **It can then send, buy and delete on its own**, so use it only where a mistake costs nothing. Clicking a control named in `always_ask` still asks, but keys and drags do not; passwords, password managers, `never_apps` and dangerous shell text stay blocked; Esc twice still stops it |
| `dry-run` | Asks before sharing an app, looks at it and says what it would do and where it would ask, but sends nothing to it |

- Keys stay in the environment; the file only names the variable.

## What it does to stay safe

In the default mode:

- You approve each app in a system dialog before the AI sees it. Only that app's windows are captured. No answer in 40 seconds is a no, and a no holds for two minutes.
- It asks again before a control that may send, delete, pay, sign in or close, before one it cannot read, and before Enter or a drag.
- Password fields are never read or typed into. Password managers are not listed. Dangerous shell text is refused, also when typed in pieces.
- Your pointer and focus are left alone. Esc twice stops everything until you share the app again.
- It refuses to press a control that moved, changed or now belongs to another question.
- After typing it checks that new text arrived, and says so when it did not.

**This is not a guarantee.** The risk check goes by names, mostly in English: a harmless-looking button can still do harm. Do not leave it alone with anything you cannot undo.

Screenshots go to the AI you use, and that app may keep copies.

## Limits

- No Ctrl/Alt/Shift/Win shortcuts, and it cannot start apps.
- `type #N` adds to a field; it cannot replace what is there.
- It cannot use Windows Terminal, apps running as administrator, or minimized windows.
- If the app moves to another monitor, share it again.
- On Windows each share leaves one small system handle open until the program ends.
- Some AI apps shrink large screenshots, so clicks by coordinates can be off. Controls by number are not affected.

## Tested

| What | Result |
|---|---|
| Windows 11, a Win32 test app, two monitors | Typing, pressing and clicking arrive; pointer and focus unchanged; a no blocks; Esc twice stops |
| Windows 11, a web page in Edge | Two fields filled, a button pressed, "Send order" asked first |
| 600 screenshots, then 30 shares | About 60 MB throughout, no growth |
| Linux X11 (Debian 12 container), a GTK app | Typing and pressing arrive |
| Claude Code on a Max plan | Completed a small task |
| llama.cpp with a 35B Qwen model | Completed a small task, with and without images |

Not tested: Ollama, DeepSeek, xAI, OpenAI, Gemini, Codex, Cursor, Grok, Wayland, and most everyday apps. Reports are welcome.

## Code

| File | Job |
|---|---|
| `src/mcp.rs` | The tools, and the protocol AI apps speak |
| `src/agent.rs` | The loop for using a model directly |
| `src/config.rs` | Settings, and picking an AI by name |
| `src/hand.rs` | Looks at the app and acts on it |
| `src/risk.rs` | Decides what needs your yes |
| `src/platform/` | What differs per system |
| `vendor/freefall/` | Screen capture, input and control lists, from [Freefall](https://github.com/walidboulanouar/freefall) (MIT) with fixes from its open pull requests, credited in [its README](vendor/freefall/README.md) |

`cargo test` runs on a fake desktop: it never touches your screen. Changes need `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and a test that fails without them.

MIT, see `LICENSE` and `NOTICE`. Not affiliated with Freefall, OpenAI, Anthropic or any AI named here.
