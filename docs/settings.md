# Settings

[SpaceLaunch](../README.md) · [Install](install.md) · [The orb](orb.md) · [Connect an AI](connect-an-ai.md) · [Settings](settings.md) · [Safety and limits](safety.md) · [Tested](tested.md)

Right-click the orb and choose Settings, or run `spacelaunch settings`: connect AIs, save their keys, and choose the microphone, what it may do without asking, the folders for AI sessions, and whether it opens when you sign in. "Show me how it works" in the same menu repeats the first run.

A key you save there (Windows and macOS):

- is kept encrypted for your account on this computer, by Windows in its Credential Manager or by macOS in your keychain. It is not in the settings file.
- is never shown again, not even part of it. You can replace or remove it.
- belongs to one server, and is not sent to any other, also when the settings change.
- cannot be reached by the AI: SpaceLaunch refuses to open its own window.

What this cannot stop: a program that already runs under your account can ask the system for the key, as with any app that saves one. Use a key with a spending limit.

The same settings are in a file: `%APPDATA%\spacelaunch\config.json` on Windows, `~/.config/spacelaunch/config.json` elsewhere, or the file named in `SPACELAUNCH_CONFIG`. A misspelled setting is an error, never ignored.

```json
{
  "default": "local",
  "backup": "openai",
  "agents": {
    "local": { "url": "http://127.0.0.1:11434/v1", "model": "qwen3", "images": false },
    "openai": { "url": "https://api.openai.com/v1", "model": "MODEL", "key_env": "OPENAI_API_KEY" },
    "claude": { "run": ["claude", "--model", "opus"] }
  },
  "always_ask": ["archive", "merge"],
  "never_apps": ["slack", "outlook"],
  "mode": "ask",
  "front": true,
  "live": true,
  "speak": false,
  "voice": "mark",
  "voice_speed": "normal",
  "hotkey": "Ctrl+Space",
  "mic": "realtek",
  "languages": "english",
  "words": ["Priya", "Grafana", "kubectl"],
  "instructions": "Call me Sam. Use Outlook for mail.",
  "speech": { "url": "https://api.openai.com/v1", "model": "MODEL", "key_env": "OPENAI_API_KEY" },
  "skills": "C:/Users/me/notes/app-skills",
  "notes": "C:/Users/me/notes",
  "projects": ["C:/Users/me/code"]
}
```

- `default`: the AI the orb uses, and the one started when you name none. `none`: only what needs no AI, unless you name one.
- `hotkey`: held to talk. `mic`: part of a microphone's name; without it, the system's default.
- `speech`: an online speech service. Leave it out to keep your voice on this computer.
- `languages`: `english`, or `european` for 25 languages. For any other language, use `speech`.
- `words`: up to 50 names and terms it should expect when you speak, written as you want to see them. They count from the next recording on. List a first and a last name separately. The model on this computer skips one with a sign that it cannot write, such as "+", "#", "&" or ":". A `speech` service gets all of them with every recording.
- `repeat`: what is done again and again: AI sessions, such as `{ "when": "every weekday at 9:00", "who": "claude", "folder": "...", "task": "run the tests" }`, and tasks in an app, with `app` and the `title` of its window instead of `who` and `folder`. The titles stay on this computer. Easier by voice, see [the orb](orb.md); one that you write here yourself starts at once if its time today is over. `config.json.repeated` beside the settings holds the day each last ran.
- `instructions`: what you want every AI to know or do. They go to Claude and to models you use by key or on this computer; other AI apps have a file of their own for this.
- `skills`: the folder for what it learned; without it, a `skills` folder beside the settings. What has worked only once is in `practice.json` beside the settings.
- `notes`: a folder of your own notes the AI may search, for example an Obsidian vault. Without it, it has none.
- `projects`: folders in which AI sessions may be started, also in the folders inside them, two levels down. Without it, sessions are off.
- `always_ask`: controls whose name contains one of these always need your yes.
- `never_apps`: apps that can never be shared, by the name `apps` lists.
- `front`: bring an app to the front when starting to use it. Windows and macOS.
- `live`: with Claude, start on clear parts of a request at a short pause, before you let go. It is told to leave sending, buying and deleting until you are done. This is not the [Live](orb.md#live) in the orb's menu, which has no setting of its own: it uses the keys for ChatGPT (OpenAI) and Gemini from the page AIs, or `OPENAI_API_KEY` and `GEMINI_API_KEY`, and your `mode`, `never_apps`, `mic` and `instructions`.
- `updates`: ask GitHub for the number of the newest version when the orb starts and once a day, and tell you when there is a newer one. `false` turns it off. Nothing is installed until you say so.
- `backup`: the AI that takes over a request when the default one is down or its quota is used up. It then gets your request and, like any AI, asks before it sees an app. It does not take over once something was done in an app, when you named an AI, or when the request was started while you were still speaking. It does not know the talk so far.
- `speak`: read the AI's answers aloud with the voice of the system. It stops when you speak to the orb, type to it, or press Esc twice. Windows and macOS. `voice`: part of the name of a system voice, or the whole name of a natural one, such as `Kokoro Heart`; without it, the system's default. `voice_speed`: `slow`, `normal` or `fast`. The Voice page of the settings lists the voices on your computer and plays a sample.
- `mode`: how much it asks. `--no-ask` and `--dry-run` on the command line set it for one run.

| Mode | What it does |
|---|---|
| `ask` | The default: asks before sharing an app and before risky actions |
| `no-ask` | Asks nothing. **It can then send, buy and delete on its own**, so use it only where a mistake costs nothing. Clicking a control named in `always_ask` still asks, but keys and drags do not; passwords, password managers, `never_apps` and dangerous shell text stay blocked; Esc twice still stops it |
| `dry-run` | Asks before sharing an app, looks at it and says what it would do and where it would ask, but sends nothing to it |
| `guide` | Asks before sharing an app, looks at it and shows you where to click, but presses, types and opens nothing and starts no AI session. It brings the app to the front, so that you see the place |

- On Windows, when anything but SpaceLaunch changes the file, the new settings count only after you press "Use these settings" in the settings window, also when you edited it yourself. A file named by `SPACELAUNCH_CONFIG` is not checked.
- The file never holds a key, only the name of an environment variable that can. A key saved in the window comes first.
