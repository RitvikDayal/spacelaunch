# Safety and limits

[SpaceLaunch](../README.md) · [Install](install.md) · [The orb](orb.md) · [Connect an AI](connect-an-ai.md) · [Settings](settings.md) · [Safety and limits](safety.md) · [Tested](tested.md)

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

## Live

[Live](orb.md#live) sends your whole screen and your microphone to OpenAI or Google while it is on. You say yes to that each time. It runs in a program of its own, which is ended at the latest one and a half seconds after you stop it, and it sends nothing between the stop and its end except a goodbye.

These are black in every picture:

- password managers, and windows whose program cannot be found out;
- private browser windows. A new browser window stays black for about five seconds, until it is certain that it is not private;
- your `never_apps`, by the name of the program or a part of the window's title. So a web page with such a name in its title is black too;
- password fields in the window in front;
- notifications, and SpaceLaunch's own windows except the orb;
- the taskbar and the previews of Alt+Tab while one of the hidden windows is open, because they show its name.

While one of these moves, or when Windows does not say what is on the screen, no picture is sent.

What it cannot do:

- It knows private windows by their English titles only.
- A password that you make visible, the web page of a password manager and a secret in any other window are in the picture. Close what nobody may see.
- The microphone also hears other people, and what the speakers play. Tell those who are there.
- What was sent stays with the company, under its rules. With a free Gemini key, Google may use it to improve its products.
- A picture shows a large screen smaller than it is, so small text can be misread.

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
