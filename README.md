<div align="center">

<img src="https://ritvikdayal.github.io/spacelaunch/icon.png" width="96" alt="">

# SpaceLaunch

An open source AI agent for your computer, and a free alternative to OpenAI Skydive.

**Get the most out of your computer. Talk to it.**

SpaceLaunch works in your apps, keeps track of your AI sessions and repeats what you teach it.<br>
For Windows and Mac, with the AI you choose.

[**Download for Windows**](https://github.com/RitvikDayal/spacelaunch/releases/latest/download/spacelaunch-setup-x64.exe) &nbsp;·&nbsp; [**Download for Mac**](https://github.com/RitvikDayal/spacelaunch/releases/latest/download/spacelaunch-macos-arm64.zip) &nbsp;·&nbsp; [Linux](docs/install.md) &nbsp;·&nbsp; [Website](https://ritvikdayal.github.io/spacelaunch/)

[![Watch the film: one spoken sentence travels through SpaceLaunch, from the orb to the finished form](https://ritvikdayal.github.io/spacelaunch/spacelaunch-intro-play.jpg)](https://ritvikdayal.github.io/spacelaunch/intro/)

[Watch how it works](https://ritvikdayal.github.io/spacelaunch/intro/), 86 seconds with sound

</div>

## Say it

Hold the orb or **Ctrl+Space**, speak, and let go. Or click the orb and type.

| You say | What happens |
|---|---|
| "Scroll down", "open YouTube", "next tab" | Done at once, without an AI |
| "Fill in this form and save it" | Your AI does it in the app in front of you |
| "Where do I save this?" | Your AI points at the place and presses nothing |
| "Email bob@example.com, saying see you at noon" | A draft opens in your mail app. It is never sent for you |
| A pasted list, "1. ... 2. ..." | Up to 20 tasks, done one after another |
| "When this is done, mail it to Anna" | It waits for that window, then does it (Windows) |
| "Who needs me?" | It names the AI sessions that wait for you |
| "Every weekday at 9, start claude in web to run the tests" | A new session starts on time |
| "... and remember how to do this" | It saves the steps and repeats them without an AI |
| "Every weekday at 9, refresh my report" | A task it has learned repeats by itself, without an AI (Windows) |
| "What did you do today?" | A page with what you asked and what it did, deleted the next day |
| "How much quota is left?" | What is left of your Claude and Codex plans |

## Simple things need no AI

<picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/media/fast-still.webp"><img src="docs/media/fast.webp" width="100%" alt="Scroll down, open Calculator and mute light up one after the other as they are said"></picture>

Scrolling, tabs, opening apps, and searching about 50 websites by name run on your computer. Your voice becomes text there too.

## Computer use with the AI you pick

<picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/media/ai-still.webp"><img src="docs/media/ai.webp" width="100%" alt="The request can go to Claude, ChatGPT, Gemini or a model on your own graphics card"></picture>

Use the plan you already pay for, your own key, or [a local AI model](https://ritvikdayal.github.io/spacelaunch/local-skydive/) with Ollama, llama.cpp or LM Studio. [Connect your AI](docs/connect-an-ai.md).

## It waits for your yes

<picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/media/ask-still.webp"><img src="docs/media/ask.webp" width="100%" alt="The request stops at a gate until Allow is pressed: first to use the app, then before Place order"></picture>

You allow each app before your AI sees it. It asks again before a button that may send, pay or delete, and Esc twice stops everything. Or choose "Only show me where to click": then it points and explains, and you do the clicking.

## Teach it once

<picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/media/learn-still.webp"><img src="docs/media/learn.webp" width="100%" alt="The steps for sorting an Excel table are saved in a text file. The AI is unplugged, and the table is still sorted"></picture>

Add "and remember how to do this", or let it work twice. The steps go into a small text file that you can read and change, and from then on the task runs without an AI. [How it learns](docs/orb.md#it-learns-whichever-ai-does-the-work).

## Manage your Claude Code sessions by voice

<picture><source media="(prefers-reduced-motion: reduce)" srcset="docs/media/crew-still.webp"><img src="docs/media/crew.webp" width="100%" alt="Three AI sessions, and the Claude Code session that needs you lights up. Then a clock reaches nine on a weekday"></picture>

Claude Code, Codex and OpenCode in one place. See who needs you, tell a session what to do next, or queue work for later. [What you can say](docs/orb.md#your-other-ai-sessions), and [more about AI sessions](https://ritvikdayal.github.io/spacelaunch/claude-code-sessions/).

## Timed on everyday tasks

38 of 39 runs were right with version 0.15.1. Times are medians of three runs, from the request to the result, on one Windows 11 PC:

| Task | Time |
|---|---:|
| Without an AI: open an app, a folder or a site, search Amazon, dictate, start a Claude Code session | 0.8 to 2.8 s |
| Sort an Excel table, taught once, then without an AI | 6.0 s |
| Sort the same table the first time, with Claude | 8.5 s |
| Replace a word everywhere in Word, with Claude | 28.7 s |
| Sort 12 files into three folders, with Claude (version 0.15.2) | 47.3 s |

[Watch every task at real speed](https://ritvikdayal.github.io/spacelaunch/#tests). [Every task, what went wrong and how it was measured](BENCHMARKS.md), and [what else was tested](docs/tested.md).

**Without the time an AI needs to think,** SpaceLaunch fills in and saves a form in about a second. Our own test with one form in Edge, version 0.11.2:

<img src="docs/media/speed.webp" width="100%" alt="All 40 runs of our test as dots. The short form took 0.70 seconds and the long form 1.12 seconds in the middle, and 40 of 40 were right">

## Get started

1. **Install it.** Download it for [Windows](https://github.com/RitvikDayal/spacelaunch/releases/latest/download/spacelaunch-setup-x64.exe) or [Mac](https://github.com/RitvikDayal/spacelaunch/releases/latest/download/spacelaunch-macos-arm64.zip), or run this in PowerShell:
   ```
   irm https://ritvikdayal.github.io/spacelaunch/install.ps1 | iex
   ```
   If Windows warns you the first time, choose "More info", then "Run anyway". On a Mac, allow it in System Settings, under Privacy & Security. [All systems, and building it yourself](docs/install.md).
2. **Follow the orb.** It tries your microphone, asks which AI to use, and has you practise once.
3. **Say something.** "Scroll down" is a good start.

Something does not work? [One command](docs/install.md#something-does-not-work) says what is missing and how to fix it.

**Or let your AI agent set it up.** Paste this into Claude Code, Codex or Cursor:

```
Set up SpaceLaunch from https://ritvikdayal.github.io/spacelaunch/llms.txt
```

The guide has it ask you before it installs anything, then connect SpaceLaunch to that AI app.

**Already installed?** Give Claude Code hands, with the full path of the program:

```
claude mcp add --scope user spacelaunch -- PATH
```

Then ask: "use spacelaunch to fill in the form open in Chrome". It is an MCP server, so [Codex, Cursor, Claude Desktop and others](docs/connect-an-ai.md#use-it-inside-your-ai-app) can use it too.

## Good to know

- One Rust program: no account, no telemetry, no background service.
- Screenshots of an app you allowed go to the AI you use. With a local model, they stay on your computer.
- When the orb starts and once a day it asks GitHub for the number of the newest version. You can turn that off.
- The risk check goes by names and is **not a guarantee**. Do not leave it alone with anything you cannot undo. [Safety and limits](docs/safety.md)

## Read more

| | |
|---|---|
| [The orb](docs/orb.md) | Everything you can say, voice, hands-free, skills |
| [Connect an AI](docs/connect-an-ai.md) | Claude, ChatGPT, Gemini, local models, MCP |
| [Settings](docs/settings.md) | Every setting, and how keys are kept |
| [What is new](CHANGELOG.md) | Each version |
| [Compared with OpenAI Skydive](https://ritvikdayal.github.io/spacelaunch/skydive-alternative/) | An open source Skydive alternative, side by side |
| [Contribute](CONTRIBUTING.md) | Reports from Macs and from everyday apps help most |

If SpaceLaunch saves you time, a star helps others find it.

MIT, see [LICENSE](LICENSE) and [NOTICE](NOTICE). Not affiliated with OpenAI, Anthropic or any AI named here.

[![As seen on Open Source Alternatives](https://www.opensourcealternatives.to/badge-osa.svg)](https://www.opensourcealternatives.to)
[![Indexed on TensorBlock MCP Index](https://mcp-index.tensorblock.co/v1/servers/github-ritvikdayal-spacelaunch-bbdf96a3/badge.svg)](https://www.tensorblock.co/mcp/servers/github-ritvikdayal-spacelaunch-bbdf96a3)
