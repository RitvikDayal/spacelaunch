# SpaceLaunch

**Get the most out of your computer.** Talk to it. SpaceLaunch works in your apps, keeps track of your AI sessions and repeats what you teach it.

[![Watch the film: one spoken sentence travels through SpaceLaunch, from the orb to the finished form](https://ritvikdayal.github.io/spacelaunch/spacelaunch-intro-play.jpg)](https://ritvikdayal.github.io/spacelaunch/intro/)

[Watch how it works, 86 seconds with sound](https://ritvikdayal.github.io/spacelaunch/intro/)

A free, open source [alternative to OpenAI Skydive for Windows and Mac](https://ritvikdayal.github.io/spacelaunch/skydive-alternative/). It can also run with [a local AI model](https://ritvikdayal.github.io/spacelaunch/local-skydive/). It also helps you [manage multiple Claude Code sessions](https://ritvikdayal.github.io/spacelaunch/claude-code-sessions/) by voice.

Computer use for Windows, macOS and Linux, by voice or from the AI app you already have. You approve each app, and SpaceLaunch asks again before anything risky. One Rust program: no background service, no account, no telemetry.

It works in four ways:

1. **The orb**: hold it, say "search for tides" or "scroll down", and it does that in the app in front.
2. **Inside your AI app** (Claude Code, Codex, Cursor and others): the app gets tools to see and use a window. You stay on the plan you already pay for.
3. **With a model directly**: Ollama, llama.cpp, LM Studio, DeepSeek, xAI or OpenAI, over their chat API.
4. **By name**: `spacelaunch "use gemini to prepare notes on tides"` starts that AI with your request.

SpaceLaunch never reads or reuses the sign-in of another app. With a plan, that AI's own app does the talking.

What is new in each version: [CHANGELOG.md](CHANGELOG.md).

## Install

**On Windows**, download `spacelaunch-setup-x64.exe` from [Releases](https://github.com/RitvikDayal/spacelaunch/releases/latest) and open it. It installs for you only, needs no administrator, and adds SpaceLaunch to the Start menu. It is not signed, so Windows may warn you the first time: "More info", then "Run anyway". The first time, the orb shows you around: it tries your microphone, asks which AI to use and when to ask you, and has you practise in Notepad. Uninstalling keeps your settings, saved keys and the speech model.

Or install it from PowerShell, which also checks the download:

```
irm https://ritvikdayal.github.io/spacelaunch/install.ps1 | iex
```

**On a Mac** (macOS 14 or newer, Apple silicon): download `spacelaunch-macos-arm64.zip` from the [latest release](https://github.com/RitvikDayal/spacelaunch/releases/latest), unpack it, move SpaceLaunch to Applications and open it. It is not signed by Apple, so macOS stops it the first time: allow it in System Settings, under Privacy & Security. The first run then asks for two things there: **Accessibility**, to press and type for you and to hear Esc, and **Screen & System Audio Recording**, to see the app you use. The microphone is asked for when you first speak. macOS can forget these after an update; turn SpaceLaunch off and on again in both lists then. When an AI app or a terminal starts SpaceLaunch, macOS asks for that app instead.

**On Linux**, or on Windows without installing, download the archive and unpack it. You can check that a download was built here, from this code:

```
gh attestation verify spacelaunch-windows-x64.zip --repo RitvikDayal/spacelaunch
```

**Or build it** with [Rust](https://rustup.rs) 1.89 or newer:

```
cargo install --locked --git https://github.com/RitvikDayal/spacelaunch
```

Below, `PATH` is the full path of the program.

The tools for an AI app start in about 30 ms and take 3 MB of memory before they use an app (0.6.0 on a Windows 11 laptop, median of 15 starts).

| System | State |
|---|---|
| Windows 11 | Works; see "Tested" |
| Linux, X11 | Works through controls only, no clicks by coordinates. Needs `zenity`. The orb opens and takes requests, but needs the AI for each of them |
| Linux, Wayland | Not tested. Build with `--features wayland` |
| macOS 14 or newer, Apple silicon | New. Tried on macOS 27 with Safari, Zen, Finder, TextEdit, Calculator and System Settings, and few others yet. To build the app yourself: `cargo build --release && sh installer/macos.sh` |

## The orb

```
spacelaunch orb
```

Hold the orb or **Ctrl+Space**, say what you want, and let go. A short click opens a text box instead. It works on the app that is in front. "Open ..." and "scroll ..." happen at the first short pause, while you are still speaking.

| Request | How it is done |
|---|---|
| "scroll down a bit", "again", "go back", "click Settings", "open Calculator" | At once, without an AI (Windows and macOS) |
| "undo that", right after it typed or drew something | At once, without an AI |
| "dictate thanks, see you tomorrow" | Types those words where your cursor is, without an AI |
| "open YouTube", "search Amazon for a desk lamp", "google how to tie a tie", "go to example.com", "open the downloads folder" | At once: it opens the address, in the browser you are in |
| "next tab", "mute", "new slide", "go to cell C7", "open file notes.txt" | At once, by a skill that came with it |
| Something it learned before, such as "search for tides" | At once, when the saved steps are only lines to send |
| "tell me when this is done", "let me know when it says Build succeeded" | It watches that window without an AI and without a picture, for up to 12 hours, and speaks when the progress bar, the percentage, the Stop button or your words say so. It tells you what it waits for, or that it found nothing; if you named something, such as "the download", your AI gets the request then. In a browser, only while that tab is on show and a part of the window is in view. "Forget what waits" drops it. Not in a terminal. Windows only so far |
| "when this is done, mail it to Anna", "when it says Build succeeded, start codex in api to update the client" | It waits in the same way, brings that window to the front and does it, also when you are in another app by then. If the window closes or 12 hours pass, it does nothing and says so. It sees that the work ended, not whether it went well. Pause or say "then" between the two parts |
| "where do I save this?", "how do I turn on captions?" | By your AI, which points: a ring around the place and a few words, with more circles, boxes and arrows when several places matter, until you click. It presses nothing |
| Anything else | By your AI: `claude` unless the settings name another |

**Your other AI sessions.** One place for the Claude Code, Codex and OpenCode sessions on your computer, by voice, by typing or with `spacelaunch sessions`. It is off until you name the folders they may work in, on the page Sessions of the settings.

| Say | What happens |
|---|---|
| "what's running", "who needs me" | Every Claude Code session on the computer, and the Codex and OpenCode ones started here; those that need you come first |
| "start claude in money manager to fix the login test" | It works without a window. The orb tells you when it is done or needs you. Add "in a terminal" for a window |
| "tell the money manager session to add a test" | It goes on, and still knows the talk |
| "when the money manager session is done, tell it to run the tests", "after the web session is done, start codex in api to update the client" | It waits for that session, also for hours, and says what it did. "What's running" lists what waits, "forget what waits" drops it. The orb has to stay open |
| "in 2 hours, start claude in web to run the tests" | It waits that long, in minutes or hours, and then does it; good for when a limit resets. If the computer was asleep, it does it on waking. Say the time first. "Forget what waits" drops it too |
| "how much quota is left" | What is left of your Claude and Codex plans, and when they are full again. It says what Claude told SpaceLaunch with its last answer and what Codex last noted on this computer, and how old that is. Without an AI |
| "every weekday at 9, refresh my report" | It repeats a task it has learned in that app, without an AI, so nothing is asked of your plan or key. Say it in the window it is for. Then that window has to be open with the same title, so a browser has to show the same page; if not, it says that it was not done. If SpaceLaunch is closed at that time, it does it later that day. If a step does not work, it stops there and no AI steps in. Windows only so far |
| "every weekday at 9, start claude in web to run the tests", "every Monday and Thursday at 5 pm, ..." | It starts a new session at that time, also after a restart. If the computer was asleep or the orb closed, it does it later the same day, and never twice. Claude Code has to trust the folder already, or it opens and asks you first. Say the days and the time first. "What's running" lists it, "forget what repeats" drops all of them |
| "what did the money manager session say", "open the ... session", "stop the ... session" | Its last answer; the talk in a terminal; the end of it |

None of this needs an AI of its own. Your AI can do the same for you, but only in the folders you named, and you are asked before it starts, tells, opens or stops one. It reads their answers without asking. While hands-free is on, only the questions work by voice, because a video could say the rest. Each session uses the plan or key of its own app, with that app's own rules on what it may do; without a window, Codex may only change files in its folder. Claude Code sessions that ask for a permission wait until you open them.

**Skills that come with it** are in [`skills/apps`](skills/apps): browsers, YouTube, Netflix, Prime Video, Gmail, Google Docs, File Explorer, Finder, Safari, Notepad, TextEdit, Word, Excel, PowerPoint, VS Code, Slack, Discord, Teams, Zoom, Spotify, VLC and Obsidian, and about 50 websites it can open or search by name ([`src/sites.rs`](src/sites.rs)). They use shortcuts, names and addresses, never places on the screen, so the size of the window does not matter. They need Windows or macOS. Does your app do it another way? Tell it once: "no, press Library first". The AI saves your way in your own skills folder, and yours is used before the one that came with it.

**It learns, whichever AI does the work.** SpaceLaunch keeps the steps that worked for a request, with what you said as a blank: "search for tides" becomes "search for ...". The next time, the AI gets them as a hint. When the same steps have worked twice, or at once when you add "and remember how to do this", they are saved in a small text file per app that you can read and change, and from then on the task runs without an AI. The orb tells you when it could not save one: that happens when a request has two different values ("replace red with blue"), goes through several apps, or uses a button named after your words. If it stops working, the AI takes over, and its new way replaces the old one once it has worked twice. On a website it does not know by name, this starts once there is a file for that site; the AI can write the first one. Requests with "this" or "again", places on the screen, and text the AI made up are not kept. When it is stuck it asks you how you do it, and remembers the answer.

**Your voice** is turned into text on this computer by NVIDIA's [Parakeet](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) model (CC BY 4.0). It knows English; `"languages": "european"` in the settings picks the version for 25 European languages, such as French, German, Italian, Polish, Portuguese and Spanish, which hears by itself which one you speak. Commands that need no AI, such as "scroll down", are English only. Names it gets wrong go under "Your words" in the settings: in our test with 24 names in 144 sentences from computer voices, it got 119 right with them and 47 without. Understanding then takes up to a third longer, and in minutes of dictation a few more small words can be wrong. The first time, it downloads about 660 MB and checks it. It takes about 800 MB of memory while you talk, and lets go of it after five minutes. The microphone is open only while you hold, on the first run's page that tries it, and while hands-free is on. With `speech` in the settings, the audio goes to the service you name instead.

**A message on your phone** when you are away from the computer: a question waits, a request is done, or an AI session needs you. It is off until you create an address under Phone in the settings and add it in [ntfy](https://ntfy.sh), a free and open source app, or use a server of your own. A message goes out only when nobody has touched the mouse or keyboard for two minutes after it happened, or 20 seconds when SpaceLaunch asks for your yes. What was done within 5 seconds sends nothing. It says only that something happened, never what you asked, what was answered, or any name. Anyone who knows the address can read the messages, so it is random and kept like a key. Windows only so far.

**The voice that answers** is one of your system's, if you switch reading aloud on. On Windows and macOS you can also pick a natural one, [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) (Apache 2.0). It runs on your computer and sounds much more like a person, but it downloads 360 MB, starts one to four seconds later, takes about 550 MB of memory while it reads, and knows English only. The Voice page of the settings says so before it downloads anything, and can delete it again.

**What Claude costs.** The orb starts your own Claude Code, signed in as you left it. If `ANTHROPIC_API_KEY` is set, Claude Code bills that key and not your plan. Check that your plan's terms allow this use.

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

**Hands-free.** With "Hands-free" in the settings, one press of the shortcut or a long press on the orb starts listening, and the next one stops it, as does saying "stop listening". A request ends when you pause for about a second and a half. While the microphone is open the orb is blue, or has a blue dot at its side when it shows something else. It takes what anyone near it says as a request, also in a call or a video, and single words are ignored, except "stop": alone, it ends the running work, whoever says it, and the orb goes on listening. A "no" to a question counts, but a "yes" takes a click. Esc twice also stops the listening, and so do 25 seconds without a pause. While it reads an answer aloud it does not listen, unless you use a natural voice and the microphone does not hear it, as with a headset or quiet speakers. Then you can talk over it: it gets quieter, stops once it understood you, and takes what you said as your next request. It finds out by itself, while it reads, whether the microphone hears its voice.

**How it looks.** In the settings under Orb: small, medium or large, with or without movement, and whether it shrinks to a small dot while idle.

**More than one request.** Ask again while the orb is working: Claude Code takes it in at once, and AIs used with a key or an address before their next step. With other apps, such as Cursor, it waits its turn, up to five. A waiting request is about the app you were in when you said it. Esc twice drops them all, and so does one that fails, because the next can depend on it.

**A plan you already pay for, behind the orb.** Besides Claude Code, the orb can use any AI app that speaks the [Agent Client Protocol](https://agentclientprotocol.com). For a ChatGPT plan, run `npm install -g @agentclientprotocol/codex-acp`, sign in once with `codex login`, and say "use codex to ...". The app gets SpaceLaunch's tools only: SpaceLaunch refuses it any other tool, and closes it if it runs a command or changes a file by itself. An app that does so without a word cannot be caught. For another app, give its command: `"agents": { "mine": { "run": ["mine"], "acp": ["mine", "acp"] } }`.

With a key saved in Settings, these names work too: `openrouter` (hundreds of models with one key), `anthropic` (Claude by API), `mistral`, `kimi`, `glm`, `qwen`, `minimax`, `groq`, `cerebras`, `together` and `fireworks`. `ollama`, `llama` and `lmstudio` use models on this computer. Any other server that speaks OpenAI's chat completions with tools can be added in the settings file.

An AI started this way can only use your desktop if you also did its setup above.

## Settings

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
- `repeat`: what is done again and again: AI sessions, such as `{ "when": "every weekday at 9:00", "who": "claude", "folder": "...", "task": "run the tests" }`, and tasks in an app, with `app` and the `title` of its window instead of `who` and `folder`. The titles stay on this computer. Easier by voice, see above; one that you write here yourself starts at once if its time today is over. `config.json.repeated` beside the settings holds the day each last ran.
- `instructions`: what you want every AI to know or do. They go to Claude and to models you use by key or on this computer; other AI apps have a file of their own for this.
- `skills`: the folder for what it learned; without it, a `skills` folder beside the settings. What has worked only once is in `practice.json` beside the settings.
- `notes`: a folder of your own notes the AI may search, for example an Obsidian vault. Without it, it has none.
- `projects`: folders in which AI sessions may be started, also in the folders inside them, two levels down. Without it, sessions are off.
- `always_ask`: controls whose name contains one of these always need your yes.
- `never_apps`: apps that can never be shared, by the name `apps` lists.
- `front`: bring an app to the front when starting to use it. Windows and macOS.
- `live`: with Claude, start on clear parts of a request at a short pause, before you let go. It is told to leave sending, buying and deleting until you are done.
- `backup`: the AI that takes over a request when the default one is down or its quota is used up. It then gets your request and, like any AI, asks before it sees an app. It does not take over once something was done in an app, when you named an AI, or when the request was started while you were still speaking. It does not know the talk so far.
- `speak`: read the AI's answers aloud with the voice of the system. It stops when you speak to the orb, type to it, or press Esc twice. Windows and macOS. `voice`: part of the name of a system voice, or the whole name of a natural one, such as `Kokoro Heart`; without it, the system's default. `voice_speed`: `slow`, `normal` or `fast`. The Voice page of the settings lists the voices on your computer and plays a sample.
- `mode`: how much it asks. `--no-ask` and `--dry-run` on the command line set it for one run.

| Mode | What it does |
|---|---|
| `ask` | The default: asks before sharing an app and before risky actions |
| `no-ask` | Asks nothing. **It can then send, buy and delete on its own**, so use it only where a mistake costs nothing. Clicking a control named in `always_ask` still asks, but keys and drags do not; passwords, password managers, `never_apps` and dangerous shell text stay blocked; Esc twice still stops it |
| `dry-run` | Asks before sharing an app, looks at it and says what it would do and where it would ask, but sends nothing to it |

- On Windows, when anything but SpaceLaunch changes the file, the new settings count only after you press "Use these settings" in the settings window, also when you edited it yourself. A file named by `SPACELAUNCH_CONFIG` is not checked.
- The file never holds a key, only the name of an environment variable that can. A key saved in the window comes first.

## What it does to stay safe

In the default mode:

- You approve each app in a system dialog before the AI sees it. Only that app's windows are captured. No answer in 40 seconds is a no, and a no holds for two minutes. What runs without an AI, such as "scroll down" or a task it has learned, does not ask this: you just said it, or said when to repeat it, and no screenshot goes to a model. Risky steps in it still ask.
- It asks again before a control that may send, delete, pay, sign in or close, before one it cannot read, and before Enter or a drag. Typing asks when the keyboard is not in a text field.
- Password fields are never read or typed into. Password managers are not listed. Dangerous shell text is refused, also when typed in pieces.
- Your pointer is left alone, with one exception on Windows and macOS: when an app takes a drag or a drawing only from the real mouse, SpaceLaunch uses yours for that moment. It stops as soon as you move or press anything, and puts the pointer back when done. Drawing with the pen moves the pointer too, and puts it back. There an app comes to the front when the AI starts to use it; set `"front": false` to leave it where it is and never use your mouse; shortcuts then do not work. In the app you are using, filling a field also puts the cursor there. You can also answer a question by voice: hold and say "yes" or "no"; anything unclear changes nothing. Esc twice stops everything until you share the app again.
- It refuses to press a control that moved, changed or now belongs to another question.
- After typing or scrolling it checks that something changed, and says so when nothing did.
- A model that gets no picture cannot click by coordinates, only by name. After four failed tries in a row it asks you.

**This is not a guarantee.** The risk check goes by names, mostly in English: a harmless-looking button can still do harm. Do not leave it alone with anything you cannot undo.

Screenshots go to the AI you use, and that app may keep copies.

In `no-ask` mode on Windows, the names of the controls that your pointer rests on or clicks while you speak (hands-free: in the last 20 seconds) go there too, so that "move this one there" means something. Never those of password managers, password fields, `never_apps` or private browser windows (known by their English titles).

## Limits

- No shortcuts that reach beyond the app, such as Win keys, Alt+Tab, Cmd+Tab or Cmd+Space. Other shortcuts need the app in front.
- Drawing with the pen (`draw`, `curve`) works on Windows and macOS, and the app has to be in front while it draws. Word keeps only the rough shape of a stroke, so use Paint for pictures.
- One app and one request at a time. Other AI sessions run beside it, as many as you start.
- Edge, Chrome and apps built on them ignore keys while another window is in front of them, and their drop-down lists may not open there. It says so.
- It cannot use Windows Terminal, or apps running as administrator. A minimized window has to be opened by you on Linux, or with `"front": false`.
- On macOS it does nothing in an app while a password field or Terminal's Secure Keyboard Entry holds the keyboard, because Esc twice could not stop it then.
- If the app moves to another monitor, share it again.
- On Windows each share leaves one small system handle open until the program ends.
- Some AI apps shrink large screenshots, so clicks by coordinates can be off. Controls by number are not affected.

## Tested

On one Windows 11 laptop with two monitors, unless it says otherwise.

| What | Result |
|---|---|
| Claude Code on a Max plan, one task each in Calculator, a web form in Edge, File Explorer, Settings and Notepad | 5 of 5 done, 6 to 15 seconds each, checked in the app itself |
| Filling in and saving a form in Edge without an AI, 0.11.2 | 40 of 40 right. Median 0.70 seconds, with a long text 1.12. [How it was measured](BENCHMARKS.md) |
| The orb on a video site in Edge | A learned search about 2 to 4 seconds, a scroll 1 to 2 |
| A web form (five steps) and a web list, two runs each | Claude Sonnet 5.5, Claude Haiku 5.5, gpt-6-luna and gpt-6.1-terra: 16 of 16 right. gpt-6-luna took 2 to 5 seconds, the others 4 to 15 |
| llama.cpp with local models | Gemma 4 26B did 4 of the same 5 tasks right, 3 times out of 3, and Notepad 2 out of 2 on the build before. Others did worse. Only tried on these tasks |
| "Draw me a picture of Mona Lisa" in Paint, with Claude | A simple but recognisable picture in 101 seconds, one run |
| Speech | A computer voice was understood; tests with people are still to come |
| Asking first | A "Send order" button asked; a no blocks; Esc twice stops (0.1) |
| 600 screenshots, then 30 shares | About 60 MB throughout, no growth (0.1) |
| Linux X11 (Debian 12 container) | The orb opens and takes typed text; typing and pressing arrive in a GTK app (0.1) |

Of the services in Settings only OpenAI was used with a real key. Behind the orb, a ChatGPT plan through Codex filled in a form, and OpenCode answered; Gemini, Grok, Cursor and Copilot were not tried. Not tested: other Mac apps and macOS before 27, Ollama, LM Studio, the other services, online speech, Wayland, and most everyday apps. Reports are welcome.

## Code

| File | Job |
|---|---|
| `src/mcp.rs` | The tools, and the protocol AI apps speak |
| `src/agent.rs` | The loop for using a model directly |
| `src/config.rs` | Settings, and picking an AI by name |
| `src/hand.rs` | Looks at the app and acts on it |
| `src/risk.rs` | Decides what needs your yes |
| `src/orb/` | The orb: drawing, microphone, speech, and the AI behind it |
| `src/instant.rs` | Requests that need no AI |
| `src/practice.rs` | Turns steps that worked twice into a task |
| `src/skills.rs` | What it learned about each app and what came with it (`skills/apps/`); the AI's guide is `skills/computer-use/` |
| `src/sites.rs` | Websites and folders it opens and searches by name |
| `src/platform/` | What differs per system |
| `crates/` | Screen capture, input and control lists, see `NOTICE` |

`cargo test` runs on a fake desktop: it never touches your screen. Changes need `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and a test that fails without them.

MIT, see `LICENSE` and `NOTICE`. Not affiliated with OpenAI, Anthropic or any AI named here.

[![As seen on Open Source Alternatives](https://www.opensourcealternatives.to/badge-osa.svg)](https://www.opensourcealternatives.to)
[![Indexed on TensorBlock MCP Index](https://mcp-index.tensorblock.co/v1/servers/github-ritvikdayal-spacelaunch-bbdf96a3/badge.svg)](https://www.tensorblock.co/mcp/servers/github-ritvikdayal-spacelaunch-bbdf96a3)

