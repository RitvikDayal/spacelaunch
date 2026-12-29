# The orb

[SpaceLaunch](../README.md) · [Install](install.md) · [The orb](orb.md) · [Connect an AI](connect-an-ai.md) · [Settings](settings.md) · [Safety and limits](safety.md) · [Tested](tested.md)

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
| "email bob@example.com", "..., subject lunch, saying see you at noon" | At once: it opens a draft in your mail app and does not send it |
| "next tab", "mute", "new slide", "go to cell C7", "open file notes.txt" | At once, by a skill that came with it |
| Something it learned before, such as "search for tides" | At once, when the saved steps are only lines to send |
| "tell me when this is done", "let me know when it says Build succeeded" | It watches that window without an AI and without a picture, for up to 12 hours, and speaks when the progress bar, the percentage, the Stop button or your words say so. It tells you what it waits for, or that it found nothing; if you named something, such as "the download", your AI gets the request then. In a browser, only while that tab is on show and a part of the window is in view. "Forget what waits" drops it. Not in a terminal. Windows only so far |
| "when this is done, mail it to Anna", "when it says Build succeeded, start codex in api to update the client" | It waits in the same way, brings that window to the front and does it, also when you are in another app by then. If the window closes or 12 hours pass, it does nothing and says so. It sees that the work ended, not whether it went well. Pause or say "then" between the two parts |
| "where do I save this?", "how do I turn on captions?" | By your AI, which points: a ring around the place and a few words, with more circles, boxes and arrows when several places matter, until you click. It presses nothing |
| Anything else | By your AI: `claude` unless the settings name another |

## Your other AI sessions

One place for the Claude Code, Codex and OpenCode sessions on your computer, by voice, by typing or with `spacelaunch sessions`. It is off until you name the folders they may work in, on the page Sessions of the settings.

| Say | What happens |
|---|---|
| "what's running", "who needs me" | Every Claude Code session on the computer, and the Codex and OpenCode ones started here; those that need you come first |
| "start claude in money manager to fix the login test" | It works without a window. The orb tells you when it is done or needs you. Add "in a terminal" for a window |
| "tell the money manager session to add a test" | It goes on, and still knows the talk |
| "when the money manager session is done, tell it to run the tests", "after the web session is done, start codex in api to update the client" | It waits for that session, also for hours, and says what it did. "What's running" lists what waits, "forget what waits" drops it. The orb has to stay open |
| "in 2 hours, start claude in web to run the tests" | It waits that long, in minutes or hours, and then does it; good for when a limit resets. If the computer was asleep, it does it on waking. Say the time first. "Forget what waits" drops it too |
| "what did you do today" | Opens the page Activity of the settings: what you asked, in your words, and the steps in apps as they were really done, without what was typed there. It is deleted the next day, or when SpaceLaunch runs again after that |
| "how much quota is left" | What is left of your Claude and Codex plans, and when they are full again. It says what Claude told SpaceLaunch with its last answer and what Codex last noted on this computer, and how old that is. Without an AI |
| "every weekday at 9, refresh my report" | It repeats a task it has learned in that app, without an AI, so nothing is asked of your plan or key. Say it in the window it is for. Then that window has to be open with the same title, so a browser has to show the same page; if not, it says that it was not done. If SpaceLaunch is closed at that time, it does it later that day. If a step does not work, it stops there and no AI steps in. Windows only so far |
| "every weekday at 9, start claude in web to run the tests", "every Monday and Thursday at 5 pm, ..." | It starts a new session at that time, also after a restart. If the computer was asleep or the orb closed, it does it later the same day, and never twice. Claude Code has to trust the folder already, or it opens and asks you first. Say the days and the time first. "What's running" lists it, "forget what repeats" drops all of them |
| "what did the money manager session say", "open the ... session", "stop the ... session" | Its last answer; the talk in a terminal; the end of it |

None of this needs an AI of its own. Your AI can do the same for you, but only in the folders you named, and you are asked before it starts, tells, opens or stops one. It reads their answers without asking. While hands-free is on, only the questions work by voice, because a video could say the rest. Each session uses the plan or key of its own app, with that app's own rules on what it may do; without a window, Codex may only change files in its folder. Claude Code sessions that ask for a permission wait until you open them.

## Skills that come with it

Skills that come with it are in [`skills/apps`](../skills/apps): browsers, YouTube, Netflix, Prime Video, Gmail, Google Docs, File Explorer, Finder, Safari, Notepad, TextEdit, Word, Excel, PowerPoint, VS Code, Slack, Discord, Teams, Zoom, Spotify, VLC and Obsidian, and about 50 websites it can open or search by name ([`src/sites.rs`](../src/sites.rs)). They use shortcuts, names and addresses, never places on the screen, so the size of the window does not matter. They need Windows or macOS. Does your app do it another way? Tell it once: "no, press Library first". The AI saves your way in your own skills folder, and yours is used before the one that came with it.

## It learns, whichever AI does the work

SpaceLaunch keeps the steps that worked for a request, with what you said as a blank: "search for tides" becomes "search for ...". The next time, the AI gets them as a hint. When the same steps have worked twice, or at once when you add "and remember how to do this", they are saved in a small text file per app that you can read and change, and from then on the task runs without an AI. The orb tells you when it could not save one: that happens when a request has two different values ("replace red with blue"), goes through several apps, or uses a button named after your words. If it stops working, the AI takes over, and its new way replaces the old one once it has worked twice. On a website it does not know by name, this starts once there is a file for that site; the AI can write the first one. Requests with "this" or "again", places on the screen, and text the AI made up are not kept. When it is stuck it asks you how you do it, and remembers the answer.

Say "in this app, always use tables" or "note for this app: the totals are in column F", and every AI is told so when it works in that app or on that site. For a site it has to be one that SpaceLaunch knows by name, and up to 20 notes fit. It becomes a line in the same file. While hands-free is on, type it, because a video could say it.

## Your voice

Your voice is turned into text on this computer by NVIDIA's [Parakeet](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) model (CC BY 4.0). It knows English; `"languages": "european"` in the settings picks the version for 25 European languages, such as French, German, Italian, Polish, Portuguese and Spanish, which hears by itself which one you speak. Commands that need no AI, such as "scroll down", are English only. Names it gets wrong go under "Your words" in the settings: in our test with 24 names in 144 sentences from computer voices, it got 119 right with them and 47 without. Understanding then takes up to a third longer, and in minutes of dictation a few more small words can be wrong. The first time, it downloads about 660 MB and checks it. It takes about 800 MB of memory while you talk, and lets go of it after five minutes. The microphone is open only while you hold, on the first run's page that tries it, and while hands-free is on. With `speech` in the settings, the audio goes to the service you name instead.

## A message on your phone

A message on your phone when you are away from the computer: a question waits, a request is done, or an AI session needs you. It is off until you create an address under Phone in the settings and add it in [ntfy](https://ntfy.sh), a free and open source app, or use a server of your own. A message goes out only when nobody has touched the mouse or keyboard for two minutes after it happened, or 20 seconds when SpaceLaunch asks for your yes. What was done within 5 seconds sends nothing. It says only that something happened, never what you asked, what was answered, or any name. Anyone who knows the address can read the messages, so it is random and kept like a key. Windows only so far.

## The voice that answers

The voice that answers is one of your system's, if you switch reading aloud on. On Windows and macOS you can also pick a natural one, [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) (Apache 2.0). It runs on your computer and sounds much more like a person, but it downloads 360 MB, starts one to four seconds later, takes about 550 MB of memory while it reads, and knows English only. The Voice page of the settings says so before it downloads anything, and can delete it again.

## What Claude costs

The orb starts your own Claude Code, signed in as you left it. If `ANTHROPIC_API_KEY` is set, Claude Code bills that key and not your plan. Check that your plan's terms allow this use.

## Hands-free

With "Hands-free" in the settings, one press of the shortcut or a long press on the orb starts listening, and the next one stops it, as does saying "stop listening". A request ends when you pause for about a second and a half. While the microphone is open the orb is blue, or has a blue dot at its side when it shows something else. It takes what anyone near it says as a request, also in a call or a video, and single words are ignored, except "stop": alone, it ends the running work, whoever says it, and the orb goes on listening. A "no" to a question counts, but a "yes" takes a click. Esc twice also stops the listening, and so do 25 seconds without a pause. While it reads an answer aloud it does not listen, unless you use a natural voice and the microphone does not hear it, as with a headset or quiet speakers. Then you can talk over it: it gets quieter, stops once it understood you, and takes what you said as your next request. It finds out by itself, while it reads, whether the microphone hears its voice.

## Live

A talk with one model that sees your whole screen and hears you all the time (Windows; not tried with the real services yet). Right-click the orb, "Live", and pick one:

| In the menu | Model | Key | About what a minute costs |
|---|---|---|---|
| ChatGPT | `gpt-realtime-2.1` | OpenAI | $0.10 while you talk, $0.35 while it works in apps |
| ChatGPT mini, cheaper | `gpt-realtime-2.1-mini` | OpenAI | $0.03 while you talk, $0.07 while it works in apps |
| Gemini, best in English | `gemini-live-duplex-1` | Gemini | $0.105, also in silence; nothing with a free key |
| Gemini, over 70 languages | `gemini-live-1` | Gemini | from $0.02, more the longer you talk; nothing with a free key |

The numbers for ChatGPT are an estimate from OpenAI's prices, for four short exchanges a minute. A ChatGPT subscription does not cover them: Live needs an API key, on the page AIs of the settings.

**Before it starts** it says what it sends, to whom and what that costs, and nothing is sent until you say yes. It asks each time, and it is never on by itself. [What it leaves out of the picture](safety.md#live).

**While it is on**, the orb has a red ring and says who sees and hears you. It gets the screen with the window in front, at most one picture a second and only when something changed. It uses apps like every other AI behind the orb: it asks before it shares an app and before risky steps, as you set it under "Before it acts". Other requests wait until Live is over.

**Talk over it** and it falls silent. For that the microphone must not hear the answer, or it would interrupt itself. So while an answer sounds, only silence is sent until the orb has found out, in about six seconds of answers, that the microphone does not hear it. That is so with a headset, and with speakers that the computer filters out. With other speakers you can talk when the answer is over, or end Live with a click.

**It ends** when you click the orb, press Esc twice or say "stop live" or "stop listening", or "stop" alone while it works in an app. It also ends when the computer is locked or sleeps, after 2 minutes in which nobody says a word, and after 30 minutes.

## How it looks

In the settings under Orb: small, medium or large, with or without movement, and whether it shrinks to a small dot while idle.

## More than one request

Paste a list, "1. ... 2. ..." or "- [ ] ..." with boxes to tick, and the orb does up to 20 tasks one after another and shows which one it is at. It leaves out what is ticked. If one asks you something, the list waits for your answer; if one ends with an error, with a last step that did not work, or with your "no", the rest is not done. The first task is about the window you were in when you asked, and each one after it about the window you are in when it starts, so stay in the app the list is about. What you ask meanwhile comes after the list. An AI that only works in its own terminal window cannot take a list, tasks cannot wait for something ("when this is done, ..."), and with "Only show me" it is one task at a time.

Ask again while the orb is working: Claude Code takes it in at once, and AIs used with a key or an address before their next step. With other apps, such as Cursor, it waits its turn, up to five. A waiting request is about the app you were in when you said it. Esc twice drops them all, and so does one that fails, because the next can depend on it.
