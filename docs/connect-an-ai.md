# Connect an AI

[SpaceLaunch](../README.md) · [Install](install.md) · [The orb](orb.md) · [Connect an AI](connect-an-ai.md) · [Settings](settings.md) · [Safety and limits](safety.md) · [Tested](tested.md)

SpaceLaunch works in four ways:

1. **The orb**: hold it, say "search for tides" or "scroll down", and it does that in the app in front.
2. **Inside your AI app** (Claude Code, Codex, Cursor and others): the app gets tools to see and use a window. You stay on the plan you already pay for.
3. **With a model directly**: Ollama, llama.cpp, LM Studio, DeepSeek, xAI or OpenAI, over their chat API.
4. **By name**: `spacelaunch "use gemini to prepare notes on tides"` starts that AI with your request.

SpaceLaunch never reads or reuses the sign-in of another app. With a plan, that AI's own app does the talking.

Below, `PATH` is the full path of the program.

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

## Use a model directly

```
spacelaunch run --model qwen3 "in Notepad, type a shopping list"                             # Ollama
spacelaunch run --url http://127.0.0.1:8080/v1 --model any "..."                             # llama.cpp
SPACELAUNCH_API_KEY=... spacelaunch run --url https://api.deepseek.com --model deepseek-flash "..."
```

The model gets SpaceLaunch's tools and nothing else: no shell, no files. It must support tool calls. If it refuses pictures, SpaceLaunch goes on without them; `--text` leaves them out from the start. In the settings, `"thousandths": true` is for models that give places from 0 to 999 instead of in pixels (Gemma 4 and Holo4 do), and `"think": true` lets a local model think first, which is slower. Plain `http` is only accepted for this computer.

## Pick an AI by name

```
spacelaunch "use claude to research and build a clone of XYZ"
spacelaunch "can you check with grok what was the last session it completed"
spacelaunch "use deepseek to write the reply in Slack"
```

A name counts after *use, using, ask, with, via, let, have* or *tell*. Without one, the default is used.

Known names: `claude`, `chatgpt` or `codex`, `gemini`, `grok`, `cursor`, `copilot`, `opencode` (these start that AI's own app, which must be installed and signed in) and `deepseek` (needs a key). Once you save a key for ChatGPT, Gemini or Grok, that name uses the key instead of the app.

### A plan you already pay for, behind the orb

Besides Claude Code, the orb can use any AI app that speaks the [Agent Client Protocol](https://agentclientprotocol.com). For a ChatGPT plan, run `npm install -g @agentclientprotocol/codex-acp`, sign in once with `codex login`, and say "use codex to ...". The app gets SpaceLaunch's tools only: SpaceLaunch refuses it any other tool, and closes it if it runs a command or changes a file by itself. An app that does so without a word cannot be caught. For another app, give its command: `"agents": { "mine": { "run": ["mine"], "acp": ["mine", "acp"] } }`.

With a key saved in Settings, these names work too: `openrouter` (hundreds of models with one key), `anthropic` (Claude by API), `mistral`, `kimi`, `glm`, `qwen`, `minimax`, `groq`, `cerebras`, `together` and `fireworks`. `ollama`, `llama` and `lmstudio` use models on this computer. Any other server that speaks OpenAI's chat completions with tools can be added in the settings file.

An AI started this way can only use your desktop if you also did its setup above.
