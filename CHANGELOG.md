# Changelog

What changed for users, newest first. A pull request that users notice adds a line under "Unreleased".

## Unreleased

**Fixed**
- The pictures that an AI gets on Windows no longer show your mouse pointer. Its busy ring counted as a change in the app, so an AI that got nowhere could take twice as long to ask you.

## 0.15.2 (2026-12-30)

Working with files in File Explorer: nothing is opened by accident, and whole groups are moved at once.

**Better**
- Your AI moves groups of files in File Explorer in one go: it is told how with the app.

**Fixed**
- When a list of files or messages has changed since your AI saw it, such as after one file was cut and pasted, it no longer clicks, opens or drags what is at the old place now. It is told to look again. Not yet for tables.
- Pressing a file or folder in a File Explorer window selects it, as a click does; a double-click opens it. Before, a press opened it, so an AI that moved files opened each of them on the way, and Shift+Down could go on from another file.
- For that reason, a task you taught that presses a file or folder there goes to your AI from now on, and one that repeats by itself is reported as not done. It does not go on, because "delete" or "paste" could then be for the wrong folder.
- After opening a folder with a double-click, the next key waits until the folder is there, for up to 1.5 seconds. Before, "paste" could go to the folder it came from.

## 0.15.1 (2026-12-30)

Tasks that you taught it are done to their end, also when they take longer than 8 seconds.

**Better**
- When several steps in a row change nothing that it can see, an AI with an API key or a local model stops and asks you what you see or how to do it.

**Fixed**
- What you ask while the last task of a list runs now waits for it, as the rest of the list does. An empty box in a numbered list is no task, and "No, don’t do it" ends the list with a curly apostrophe too.
- "Open mailto:bob@example.com saying ..." waits until you have finished speaking before it opens the draft.
- An AI with an API key that says "done" after a failed step is sent back also when it could not save what it learned.
- The hints of `spacelaunch doctor` can be pasted into PowerShell, or a terminal on Mac and Linux, as they are: they name the full path, because the installer does not make `spacelaunch` a command of its own.
- A task it has learned is done to its end when it takes longer than 8 seconds. Before, the rest was left out and the request went to your AI, for example when sorting a table in Excel.
- What you say with a pause while a learned task runs waits until it is done. Before, your AI could begin in the middle of it.
- Linux: a newer zbus, the library for talking to the desktop, with a fix for a security notice (RUSTSEC-2026-0740). Before, another program of yours could cut that connection.

## 0.15.0 (2026-12-30)

Give it a whole list of tasks, or let it only show you where to click. "Replace All" in Word works again.

**New**
- "Only show me where to click": it points at the place and says what to do there, and presses, types and opens nothing. Right-click the orb, "Before it acts", to change this, or between asking, not asking and practice. AI apps that are already connected follow at their next step.
- "Email bob@example.com, subject lunch, saying see you at noon" opens a draft in your mail app at once, without an AI. It is never sent.
- `spacelaunch doctor` in a terminal says what is missing and how to fix it: the AI and its key, the microphone, the speech model and the permissions (on a Mac not yet the one for the microphone). It sends no picture of your screen and asks no AI anything.
- A list of up to 20 tasks in one request, such as "1. ... 2. ..." or a pasted list with boxes to tick: they are done one after another, ticked ones are left out, and an error ends the list.
- "In this app, always ..." or "note for this app: ...": every AI is told so whenever it works in that app, or on that site. The notes are lines in the app's text file, which you can edit.
- "Skip the ad" presses the button at once, without an AI.

**Better**
- It asks before buttons like "Bestellen", "Ta bort", "Zamknij" or "Kabul et": many more words for sending, deleting, paying, closing and agreeing in German, Dutch, French, Italian, Spanish, Portuguese, the Nordic languages, Polish, Czech, Slovak, Turkish, Romanian, the Baltic languages, Hungarian, Vietnamese, Indonesian and Malay.
- When three steps in a row change nothing on the screen, the AI is told so, and to try another way or say what stops it.
- An AI that says "done" although its last step failed is sent back once to finish, or to say what is in the way. That goes for AIs with an API key and local models; Claude, ChatGPT and other subscriptions are told right after the failed step.
- When another app comes up while an AI works, it is told so. That includes Windows asking which app should open a file, after which it could say "done" with nothing open.
- File Explorer is found again while two windows are side by side. Before, the bar between them was taken for it.
- "Replace All" in Word no longer stops everything until somebody closes the message that Word shows after it. Text for "Find what" in that window arrives there; before, it said "ok" and the field stayed empty.
- It asks before an AI types something that looks like a key, such as an API key or access token, and before it joins or starts a call or a recording.
- Errors about an AI's server name only the server, because the rest of an address can hold a key.
- Practice mode hides a key that is typed over several steps, and Esc twice works at once when you leave practice mode while an AI is at it.

## 0.14.2 (2026-12-29)

**New**
- The orb tells you when a new version is out. "Install now" downloads it, checks it against its published checksum, installs it and opens the orb again; "Later" leaves it in the orb's right-click menu. Nothing is installed before you say so. Copies that did not come from the Windows installer open the download page instead.
- For this it asks GitHub for the number of the newest version when it starts and once a day. "Updates" on the Permissions page of the settings turns that off.

## 0.14.1 (2026-12-29)

It tells you on your phone when it needs you, repeats what it has learned, and shows what it did today. Scrolling works again right after you click the orb.

**New**
- "What did you do today?": a page with what you asked and the steps in apps as they were really done, without what was typed there. It is deleted the next day, or when SpaceLaunch runs again after that. What repeats is there too, and each can be removed.
- "How much quota is left?": what is left of your Claude and Codex plans, and when they are full again. It uses none of them to find out.
- "Every weekday at 9, refresh my report": a task it has learned in an app repeats by itself, without an AI, in the window you said it in (Windows).
- A message on your phone when you are away: a question waits, a request is done, or an AI session needs you. It goes through ntfy, a free and open source app, or your own server. Off until you set it up under Phone in the settings (Windows).

**Fixed**
- "Scroll down", a click in the middle of the screen: these failed while your mouse was on the orb, as it is right after you click it. The orb now lets them by.
- After a drawing in Chrome or Edge, clicks and scrolls did nothing until you moved the mouse, though the orb said they were done.
- "Go to YouTube" said in a private window opens a private window too, instead of your normal one with its history (Windows).
- A drawing is no longer called failed on a slow computer only because looking at it took too long.
- LibreWolf, Waterfox, Floorp and Thorium count as browsers.
- "Every weekday at 9, start claude in ..." is understood more often when spoken: also when the speech model writes "every week they add nine" or "at nine-start". A project name it spelled nearly right, like "Spassa Launch" for spacelaunch, gets an answer naming the folder you probably meant, instead of going to the AI, which could start it at once.

## 0.13.0 (2026-12-29)

It waits until something is done and then does the next step for you, and it stays in the browser window you mean.

**New**
- "When this is done, mail it to Anna": it waits for a window without an AI, and then does what you said (Windows).
- Point while you speak: "move this one below that one". The AI hears what your pointer rested on, in order (Windows, in no-ask mode).

**Fixed**
- With several browser windows open, it uses the one you mean and stays in it: the front one, or the one whose title fits your request. Pages in hidden tabs no longer count as visible (Windows).
- After Enter or a link, the AI gets the new page and not the old one, so it needs fewer steps. The list of open apps leaves out helpers without a window (Windows).

## 0.12.0 (2026-12-28)

AI sessions that start by themselves every day, and names it writes the way you do.

**New**
- AI sessions that repeat: "every weekday at 9, start claude in web to run the tests". It survives a restart. If the computer was asleep, it runs later that day, and never twice. "What's running" lists what repeats, "forget what repeats" drops it.
- Your words: list the names and terms you use in the settings under Voice, and it writes them right far more often when you say them. In our test with 24 names in 144 sentences from computer voices, 119 were right instead of 47. Everyday sentences stayed as they were.
- ChatGPT, DeepSeek, local models and the others that you use with a key or an address now take in what you add while they work, before their next step. Until now that worked with Claude only, and they finished the old request first.
- Hands-free with a natural voice, and a headset or quiet speakers: talk while an answer is read aloud. It gets quieter at once, stops when it understood you, takes what you say as your next request, and tells the AI how much of its answer you heard. With louder speakers it still listens only after the answer. Voices of the system cannot do this. It finds out by itself, while it reads, whether the microphone hears that voice.
- Hands-free: say only "stop" and what the orb is doing ends, also what waits in line. It goes on listening.

## 0.11.2 (2026-12-28)

Your AI sees your apps as they are now, and forms take less time again.

**Fixed**
- Windows: after a pause, the first picture your AI got could show the app as it was seconds before. It now waits a moment for the current one.
- Windows: after a window got bigger, your AI saw only its old area, with black around it, until the app drew something again. It sees all of it at once now.

**Faster**
- Steps that press, fill in or check something by its name read only the app's controls and no longer take a picture each. Your AI still gets a new one after each go. The form from 0.11.1 went from 0.89 to 0.72 seconds in the same test.

## 0.11.1 (2026-12-28)

Filling in a form takes less time.

**Faster**
- Several steps in one go take less time: a form with four fields and a button went from 1.34 to 0.90 seconds in our test in Edge on one Windows PC. It still makes sure that typed text stays in its field before it goes on.

## 0.11.0 (2026-12-28)

What you teach it can check that it is in the right place before it goes on.

**New**
- A new step, `check "text"`: a taught task goes on only when the selected cell or control says just that. In Excel, a task with this step no longer takes "Net revenue" for "Revenue": it stops, and your AI takes over. Your AI is told to add the step to what you teach from now on; tasks you taught before stay as they are. Tried in Excel on Windows only.

**Fixed**
- "Remember how to do this" could save the place of a column, such as cell C2, instead of its name. Then the task failed for another column, or could work in the wrong one after the columns moved. The AI is now told to find what you named by its name.

## 0.10.1 (2026-12-28)

Tasks you taught it now wait for a search before they go on.

**Fixed**
- A taught task could go on before a search that Enter had started was finished, and then work in the wrong column. In our Excel test that happened in 2 of 27 repeats. After Enter it now waits for a change in the app, for about half a second at most.

## 0.10.0 (2026-12-27)

It tells you when something is done, and can mark several places on your screen at once.

**New**
- "Tell me when this is done": SpaceLaunch watches a download, an export, a build or an AI that writes, and tells you when it looks finished. "Tell me when it says ..." waits for words. No AI and no picture are used. Not in a terminal, and Windows only so far.
- "Show me how" can mark several places at once: circles, boxes, underlines and arrows, with a few words beside each. Your clicks go through them, and the next one takes them away. Windows and macOS.

**Faster**
- Filling in and saving a short form took 1.4 seconds instead of 2.0 in our test: it looks at the app once per step instead of three times.

**Fixed**
- When your AI could not be reached, a task you taught it could wait behind the failed request. It now runs when you ask for it after the orb said so, and scrolling or "open ..." always goes first. Anything that may build on the earlier request still waits.
- The orb says at which step a taught task stopped.
- "When the web session is done, ..." ran also when that session was only cut off by its usage limit. It now waits until the limit is over, in case the session goes on. If it does not, or nobody knows how long the limit lasts, the work is left out. The orb says when a limit stopped a session.
- Windows: SpaceLaunch could stop in the middle of a task and never go on, in any app, when the screen capture of Windows did not answer. It now waits a few seconds and then lets the window draw its own picture.

## 0.9.1 (2026-12-27)

A security fix for Linux, and the orb says "saved" only when it is.

**Fixed**
- After "and remember how to do this", the orb could say for a moment that the steps are saved when they were not. It now waits until they are.
- Linux: another program could cut SpaceLaunch off from the desktop with one odd message (RUSTSEC-2026-0724 in the zbus package). It uses the repaired version now.

## 0.9.0 (2026-12-27)

Natural voices, and tasks you taught it keep working without a connection.

**New**
- Natural voices for reading answers aloud: five Kokoro voices that run on your computer. The Voice page tells you what they gain and cost you before it downloads anything (360 MB), and can delete them again. English only. Windows and macOS.

**Fixed**
- "Remember how to do this" lost the task when your request named something the AI then typed, such as a column: "sort the table by revenue, highest to lowest". It is saved now, with a blank for that word, so it also runs for "by units". One word in the middle of a request, or any number at its end.
- "Remember how to do this" refused the right way to save a task: with a blank where the AI typed your word. Only the version with your own word in it was accepted, and that one was deleted again.
- An AI could press Alt and then letters to choose from a menu. In Excel those letters could replace what was in the selected cell. It has to press the controls by name now.
- Without a connection, the orb said "Thinking" for minutes while Claude Code tried again, and tasks it had learned waited for it too. It now tells you, and those tasks run at once.
- "Thinking" could stay for minutes without a word. After 20 seconds the orb says that it is still working and how to stop it.

## 0.8.0 (2026-12-27)

Choose the voice that reads answers aloud.

**New**
- Choose the voice that reads answers aloud, and how fast it speaks, on the Voice page of the settings. A button plays a sample. Windows and macOS.

## 0.7.0 (2026-12-25)

Tell your AI sessions what to do later: "in 2 hours, start claude in web to run the tests".

**New**
- Orders for your AI sessions can wait for a time, in minutes or hours. Good for when a limit resets. "What's running" lists what waits, "forget what waits" drops it. The orb has to stay open; if the computer slept, it is done on waking.
- Mac: a download for macOS 14 and newer on Apple silicon. It is not signed by Apple, so macOS stops it the first time; allow it in System Settings, under Privacy & Security.

**Fixed**
- More buttons ask first, such as Deploy, Upload, Turn off, Withdraw, Paste and Reveal, also with a number in the name.
- After a click on an empty part of a page, typing asks first. The letters can be shortcuts there.
- "When the web session is done, ..." is also understood with a pause after the first half.

## 0.6.0 (2026-12-25)

One place for all your AI sessions, and Esc twice now always holds.

**New**
- Start, follow and stop Claude Code, Codex and OpenCode sessions by voice, by typing, or with `spacelaunch sessions`: "start claude in money manager to fix the login test", "who needs me", "what did the money manager session say". The orb tells you when one is done or needs you. Off until you name your project folders in the settings, on the new page Sessions.
- Line up work for them: "when the money manager session is done, tell it to run the tests". If the session fails, the next step is left out and the orb says so.
- macOS 14 and newer, on Apple silicon, for those who build it themselves; a download follows after more tests. It has the orb, the tools for AI apps, keys in the keychain, answers read aloud, and opening when you sign in. The first run asks for what macOS wants you to allow. It was tried with Safari, Zen, Finder, TextEdit, Calculator and System Settings, so reports about other apps are welcome.
- The skills that come with it know the shortcuts of a Mac, and there are new ones for Finder, Safari and TextEdit.

**Fixed**
- Esc twice holds in `no-ask` mode too: the AI cannot use an app again before you say yes, and an AI run by `spacelaunch run` ends at once.
- Esc twice also drops the requests that wait in the orb while an answer is on show, and stops a step whose control is just being looked up.
- On a page with too many controls to read them all, a click on a place where none was read asks first. A button there could be missed before.
- On Windows, when another program changes the settings file, SpaceLaunch waits until you have looked at it in the settings window.

**Changed**
- The orb uses about half as much of the processor while it waits for you.

## 0.5.3 (2026-12-25)

The orb moves when you drag it, also after a short pause.

**Fixed**
- Dragging the orb after a short pause moves it. It used to start listening instead.
- The AI no longer opens the Save window for something made on a website unless you ask, and closes windows it opened on the way.

**Changed**
- The rule against typing a command that starts another AI agent with its checks off now covers any agent, not one by name. Starting an agent with its checks on no longer asks first.
- Linux: the stop file and saved screen permissions moved to `~/.spacelaunch`. On Wayland you may be asked for screen permission once more.

## 0.5.2 (2026-12-25)

SpaceLaunch works properly with a DeepSeek key.

**Fixed**
- DeepSeek: a request could end with "The reasoning_content in the thinking mode must be passed back", although the work was done.
- An AI that could not save what it learned kept trying while you waited. It tries twice at most now.

## 0.5.1 (2026-12-24)

Teach SpaceLaunch a task once, and the next time it runs without an AI.

**New**
- Teach it a task in one go: add "and remember how to do this" to a request, or say "remember how you did that" afterwards. The next time you say the same words in that app, it runs without an AI. The orb tells you whether that worked: "Next time this needs no AI."

**Fixed**
- What you taught it often still went to the AI the next time, because the AI saved the steps under a title of its own. They are now saved under your words.
- Titles such as "The Last of Us" or "Pride and Prejudice", written with capitals, no longer send a learned search to the AI.
- Words in the middle of a search can change too: after "look up Pune on the map" worked twice, "look up Goa on the map" needs no AI.
- Learned steps in Excel, Word and PowerPoint also work when another tab of the ribbon is open.
- "Duplicate the slide" in PowerPoint said "Done" when nothing had happened. The AI does it now.
- "No, that was wrong" right after a task was saved takes it back.
- Steps that differ only in how long the AI waited now count as the same.
- Windows lists the app as "SpaceLaunch", without the version twice.

**Good to know**
- This works for steps in one app that use its buttons, menus, fields and keys. Drawing, clicks at a place on the screen, and tasks across two apps still need the AI each time.
- Use the same words in the same app. In a search, the thing you search for can change.
- Requests with "this", such as "delete this row", are not saved, because next time it is another row.

## 0.5.0 (2026-12-24)

SpaceLaunch 0.5.0 shows new users around, can listen hands-free, and looks the way you like it.

**New**
- The first time it starts, the orb shows you around: it checks your microphone, asks which AI should do the thinking and when to ask you first, and lets you try it in Notepad. See it again with "Show me how it works" in the orb's menu.
- Start with Windows: tick it at the end of that tour, or in the settings under Permissions.
- Ask for something while the orb still works, and it waits its turn, up to five requests. Each runs in the window you were in when you said it. Esc twice, or a request that fails, drops what waits.
- Choose how the orb looks, in the settings under Orb: small, medium or large, with or without movement, and whether it shrinks to a small dot while idle.
- Hands-free, in the settings under Voice: press the shortcut once to start listening and again to stop, or say "stop listening". It takes everything said near it as a request, so it is off by default. A "yes" to a question still takes a click, and a blue orb or a blue dot at its side shows that the microphone is open.
- "No AI for now": the orb then does only what needs no AI, unless you name one, as in "use codex to ...".

**Better**
- The orb's words are plain white on a dark, slightly see-through panel, without the outline that made them hard to read.
- Typing where the keyboard already is, such as in Notepad, no longer asks first. Web pages still ask.

**Fixed**
- Only one orb can be open at a time on Windows, also when a second copy of SpaceLaunch is started from another folder.

**Good to know**
- Windows 11, and Linux with X11 (it needs `libasound2`). There is no macOS version yet. The guide's practice, Start with Windows and the limit of one orb are for Windows.
- Hands-free was tested with a pretend AI and typed words, not yet with real speech. In "Don't ask" mode it acts on whatever it hears, so choose "Ask" with it.
- The first run was walked through on one Windows 11 computer. A blocked microphone was not tried.
- An orb of version 0.4.0 or older that is still open is not always noticed. Close it before you update.
- The program is not signed, so Windows may warn you the first time.

## 0.4.0 (2026-12-24)

SpaceLaunch 0.4.0 installs with a double click on Windows, works with a ChatGPT plan, and understands 25 European languages.

**New**
- An installer for Windows: `spacelaunch-setup-x64.exe`. It installs for you only and needs no administrator.
- Use a ChatGPT plan through Codex: run `npm install -g @agentclientprotocol/codex-acp`, then say "use codex to ...". OpenCode works too. Gemini, Grok, Cursor and Copilot are set up the same way.
- 25 European languages for your voice, turned into text on your computer. Commands that need no AI stay English only.
- Standing instructions that every AI gets, on the Memory page of the settings.
- Answers read aloud, with the voice of Windows. Off by default.
- A backup AI that steps in when the default one is down or used up.

**Fixed**
- "search for ..." on an open YouTube page works with the mouse on the list of suggestions.
- The orb opens without a black window beside it.
- The question before sharing an app no longer says screenshots leave your computer when the AI runs on it.

**Good to know**
- Windows 11, and Linux with X11 (it needs `libasound2`). There is no macOS version yet. Spoken answers are Windows only.
- An AI app such as Codex has tools of its own. SpaceLaunch switches them off where it can and closes an app that reports using one. An app that uses one without a word cannot be caught.
- Not tried yet: Gemini, Grok, Cursor and Copilot, a plan that is really used up, and languages other than English and French.
- The installer was tried on one Windows 11 computer. It is not signed, so Windows may warn you the first time.

## 0.3.1 (2026-12-24)

SpaceLaunch 0.3.1 fixes scrolling by voice, comes with skills for common apps, and can show you where things are.

**Fixed**
- Scrolling did not work while you held Ctrl+Space, because a browser zooms when Ctrl is down. It now waits until you let go.
- Keys could go to a tooltip or to the "press F11 to exit" bubble instead of the browser.
- What it had learned about Excel, Word and PowerPoint was never found again.
- Many apps ignored keys sent while they were in the background. An app in front now gets the real keyboard.

**New**
- Skills for common apps that need no AI, such as "next tab", "mute", "new slide" and "go to cell C7". They cover browsers, YouTube, Office, File Explorer, VS Code, VLC and more, and work at any window size. Your own saved way is used first.
- About 50 websites by name: "open YouTube", "search Amazon for a desk lamp". Folders too: "open downloads".
- Ask "where do I save this?" and it points there, with a ring and a few words. It presses nothing.
- "undo that" takes back what it just typed or drew, and "dictate ..." types your words where the cursor is.
- Say yes or no when it asks you something.
- It uses an app's own shortcuts, such as Ctrl+S.
- It learns from any AI: steps that worked twice become a task that needs no AI.
- Drawing in Word, roughly: Word keeps only the rough shape of a stroke. Paint is better for pictures.

**Good to know**
- Windows 11, and Linux with X11 (it needs `libasound2`). There is no macOS version yet.
- The new skills, shortcuts, "undo that" and drawing need Windows.
- The skills were tried in Edge, YouTube, File Explorer, VS Code, VLC, Word, Excel and PowerPoint. Those for Netflix, Prime Video, Gmail, Google Docs, Firefox, Zen, Notepad, Slack, Discord, Teams, Zoom, Spotify and Obsidian have not been tried in the real apps yet.
- "search for ..." on an open YouTube page stops before Enter if your mouse pointer rests on the list of suggestions. Move the pointer away, or say "search YouTube for ...".
- When an app ignores drawing by pen, it takes your real mouse for a few seconds and gives it back when you touch it.
- "undo that", dictation and spoken yes or no were tested with typed text and recordings, not yet with many real voices. Voice is English only.
- Of the online services besides Claude, only OpenAI was tested with a real key.
- The Windows program is not signed, so Windows may warn you the first time.

## 0.3.0 (2026-12-24)

SpaceLaunch 0.3.0 starts on your request while you are still talking, hears better, and connects to many more AIs.

**New**
- It starts while you speak. "Open ..." and "scroll ..." run at your first short pause, and Claude gets each part of a longer request as you say it. Set `"live": false` to have Claude wait until you finish.
- A settings window for AIs and their keys, voice, permissions and memory: right-click the orb and choose Settings. On Windows each key is encrypted, tied to one server and never shown again.
- 20 AIs in Settings, including OpenAI's newest models. Other services can be added in the settings file.
- It draws in Paint and similar apps, on Windows.
- The app it works in comes to the front. Set `"front": false` to leave it where it is.

**Better**
- Speech recognition got 186 of 220 test recordings right, up from 153. The first use downloads about 660 MB.
- Fewer rounds with the AI, so most tasks finish sooner.
- Local models are more reliable: they are told what is further down a page, and when nothing has been done yet.
- Pages of Windows Settings open by name.
- SSH keys and access tokens ask before they are used, like other secrets.

**Fixed**
- A web page that is still loading no longer counts as empty.
- A black square could cover the orb.

**Good to know**
- Windows 11, and Linux with X11 (it needs `libasound2`). There is no macOS version yet.
- Starting while you speak was tested with recordings and typed text, not yet with many real voices. Claude is told to wait with sending, buying and deleting until you finish, but that is an instruction, not a lock.
- Voice is English only, and names are still often misheard.
- Of the online services besides Claude, only OpenAI was tested with a real key.
- Drawing does not work in Word, and shortcuts such as Ctrl+S are not possible yet.
- The Windows program is not signed, so Windows may warn you the first time.

## 0.2.0 (2026-12-24)

SpaceLaunch now has a voice. Hold the orb or Ctrl+Space, say what you want, and it does that in the app in front.

**New**
- The orb: `spacelaunch orb`. Your speech becomes text on your own computer (English). The first use downloads about 160 MB.
- On Windows, scrolling, going back, pressing a named button and opening an app happen at once, without an AI.
- It remembers. Steps that worked in an app are saved as text you can read and edit, and it asks you when it is stuck.
- `no-ask` and `dry-run` modes. With `no-ask` it can send, buy and delete on its own.

**Fixed**
- Drop-down lists on web pages open by name.
- An open folder is no longer confused with the taskbar.
- A key or a scroll that the app ignored is reported, not called done.

**Good to know**
- Windows 11 and Linux with X11 (it needs the `libasound2` package, which most desktops have). There is no macOS version yet.
- Voice often mishears names and some accents, and can repeat a very short word. You can type to the orb instead. A better speech model is next.
- Local models are not reliable yet.
- Tested with Claude Code. Other AIs follow their documentation and are not tested by us.
- The Windows program is not signed, so Windows may warn you the first time.

## 0.1.0 (2026-12-23)

SpaceLaunch lets the AI you already use see and use one desktop app at a time, on Windows and Linux. It asks before sharing an app and before anything risky.

**Install:** download the file for your system, unpack it, and follow the setup table in the [README](https://github.com/RitvikDayal/spacelaunch#readme).

- Works inside AI apps that support MCP, or directly with a model through Ollama, llama.cpp or an OpenAI-style API.
- Works in the background: your pointer and the window you are typing in stay yours.
- Three modes: `ask` (default), `no-ask` and `dry-run`.
- Esc twice stops it. Passwords are never read, and password managers are never shared.

**Known limits:** no macOS version yet, no voice yet, no Ctrl/Alt shortcuts, and Linux on Wayland is untested. The README lists what has been tested with which AI.

Check your download with `SHA256SUMS`, or with `gh attestation verify FILE --repo RitvikDayal/spacelaunch`.
