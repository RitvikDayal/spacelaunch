# Tested

[SpaceLaunch](../README.md) · [Install](install.md) · [The orb](orb.md) · [Connect an AI](connect-an-ai.md) · [Settings](settings.md) · [Safety and limits](safety.md) · [Tested](tested.md)

On one Windows 11 laptop with two monitors, unless it says otherwise.

| What | Result |
|---|---|
| Claude Code on a Max plan, one task each in Calculator, a web form in Edge, File Explorer, Settings and Notepad | 5 of 5 done, 6 to 15 seconds each, checked in the app itself |
| Filling in and saving a form in Edge without an AI, 0.11.2 | 40 of 40 right. Median 0.70 seconds, with a long text 1.12. [How it was measured](../BENCHMARKS.md) |
| The orb on a video site in Edge | A learned search about 2 to 4 seconds, a scroll 1 to 2 |
| A web form (five steps) and a web list, two runs each | Claude Sonnet 5.5, Claude Haiku 5.5, gpt-6-luna and gpt-6.1-terra: 16 of 16 right. gpt-6-luna took 2 to 5 seconds, the others 4 to 15 |
| llama.cpp with local models | Gemma 4 26B did 4 of the same 5 tasks right, 3 times out of 3, and Notepad 2 out of 2 on the build before. Others did worse. Only tried on these tasks |
| "Draw me a picture of Mona Lisa" in Paint, with Claude | A simple but recognisable picture in 101 seconds, one run |
| Speech | A computer voice was understood; tests with people are still to come |
| Asking first | A "Send order" button asked; a no blocks; Esc twice stops (0.1) |
| 600 screenshots, then 30 shares | About 60 MB throughout, no growth (0.1) |
| Linux X11 (Debian 12 container) | The orb opens and takes typed text; typing and pressing arrive in a GTK app (0.1) |

Of the services in Settings only OpenAI was used with a real key. Behind the orb, a ChatGPT plan through Codex filled in a form, and OpenCode answered; Gemini, Grok, Cursor and Copilot were not tried. Not tested: other Mac apps and macOS before 27, Ollama, LM Studio, the other services, online speech, Wayland, and most everyday apps. Reports are welcome.
