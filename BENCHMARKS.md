# Benchmarks

Two tests of SpaceLaunch on one Windows PC: thirteen everyday tasks from the request to the result, and one form without the time an AI needs to think.

## Everyday tasks

SpaceLaunch 0.15.1, the public Windows file, on 30 December 2026. 38 of 39 runs were right.

| What was asked | Right | Median | Fastest | Slowest |
|---|---:|---:|---:|---:|
| **Without an AI** | | | | |
| Open Calculator | 3 of 3 | 2.8 s | 2.7 s | 2.9 s |
| Open the music folder | 3 of 3 | 2.3 s | 1.9 s | 2.5 s |
| Open YouTube | 3 of 3 | 2.0 s | 1.9 s | 2.5 s |
| Search Amazon for a desk lamp | 3 of 3 | 0.8 s | 0.8 s | 0.9 s |
| Dictate thanks, see you tomorrow | 3 of 3 | 1.7 s | 1.3 s | 1.7 s |
| Start claude in shop site to answer only with the word ready | 3 of 3 | 2.6 s | 2.5 s | 2.7 s |
| **Taught once, then without an AI** | | | | |
| Sort the table by revenue, highest to lowest | 3 of 3 | 6.0 s | 6.0 s | 6.5 s |
| **With an AI, the first time** | | | | |
| Fill in the form: name Asha Rao, city Pune, with gift wrap, note thank you, then save the draft | 3 of 3 | 6.0 s | 5.6 s | 6.2 s |
| Sort the table by revenue, highest to lowest | 3 of 3 | 8.5 s | 7.0 s | 10.2 s |
| Add a total under the revenue column | 3 of 3 | 9.2 s | 8.2 s | 10.8 s |
| Open the meeting notes | 3 of 3 | 11.7 s | 8.8 s | 13.4 s |
| Replace London with Lisbon everywhere in this document | 3 of 3 | 28.7 s | 25.8 s | 30.3 s |
| Sort these files into the folders Invoices, Photos and Music, only by their names | 2 of 3 | - | 60.5 s | 166.7 s |

Every run is in [`bench/results/0.15.1-everyday-windows.json`](bench/results/0.15.1-everyday-windows.json).

### Sorting files again, with 0.15.2

Sorting files failed once with 0.15.1. Version 0.15.2 fixes how SpaceLaunch presses files in File Explorer, so we did this task three more times on the same day, with the public Windows file:

| What was asked | Right | Median | Fastest | Slowest |
|---|---:|---:|---:|---:|
| Sort these files into the folders Bills, Shots and Songs, only by their names | 3 of 3 | 47.3 s | 37.4 s | 50.8 s |

- The 12 files are the same. The folder names are new, so the request is not word for word the one above.
- In the 47.3-second run, the AI said that it had moved five photos and five songs. There were four of each, and all were in the right folder.
- We stopped one more run after about a minute, because the PC was needed. It is in the results file, marked as not counted.

Every run is in [`bench/results/0.15.2-sort-files-windows.json`](bench/results/0.15.2-sort-files-windows.json).

### How it was done

- One laptop: Windows 11, Intel Core Ultra 9 275HX. Nobody touched it during the runs, and every run was filmed.
- The AI was Claude Code 2.1.351 on a subscription, with its default model, Claude Opus 5.5.
- Requests were typed into the orb, not spoken, and it was set to act without asking first.
- The clock starts when the request is sent. It stops when the result is really there, checked from outside SpaceLaunch: the cells in Excel, the text in Word, the files in the folders, the text in the page or the list of sessions. For an app, a folder or a website it is the window or the title of the page, which can come shortly before everything in it is drawn.
- Each run starts SpaceLaunch again with nothing learned. Only the taught task keeps what it was shown once. It then ran with every AI out of reach.

### What went wrong

- **Sorting files failed once in three runs.** A double-click opened a song instead of a folder, and the AI could not close the player. In another run it opened files by accident too, and needed 167 seconds. The best run took 61. [Fixed in 0.15.2](#sorting-files-again-with-0152).
- **The Word task was done twice.** In the first round, our check took a message box of Word for a wrong result in one of three runs, although all words were replaced. We corrected the check and did all three runs again. The first round is in the results file, marked as not counted.
- **The document task was done twice too.** In the first round, our clock stopped when the window of Word appeared, while Word still showed an old preview. The check now reads the text in Word, and the times here are from three new runs.
- **Putting something in the cart at Amazon was left out.** The site asked for a check that is meant for people.

### What it does not tell you

- It is one PC, three runs per task, and small tasks that we chose ourselves. With other apps, computers and AIs, times and results will differ.
- Speaking takes longer than these times: they do not include talking or understanding speech.

## Filling in a form, without the AI's time

How long SpaceLaunch itself takes to fill in a form and save it. No AI is involved, so the time an AI needs to think comes on top.

SpaceLaunch 0.11.2, the public Windows file, on 28 December 2026. One laptop: Windows 11, Intel Core Ultra 9 275HX, Microsoft Edge.

| Form | Right | Median | Fastest | Slowest |
|---|---:|---:|---:|---:|
| Short note (17 characters) | 20 of 20 | 0.70 s | 0.61 s | 0.90 s |
| Long note (327 characters) | 20 of 20 | 1.12 s | 1.02 s | 1.31 s |

Every run is in [`bench/results/0.11.2-windows.json`](bench/results/0.11.2-windows.json).

### What is measured

- The form has three text fields, a checkbox and a button. All five steps go to SpaceLaunch in one request.
- The clock starts when the steps are sent. It stops when the page itself says that it was saved.
- A run counts as right only if the page then holds exactly the text that was sent.
- Each run opens a new window and starts SpaceLaunch again. Neither is part of the time.

### What it does not tell you

- It is one form in one browser on one Windows PC. Other apps and computers will differ.
- It says nothing about how well an AI chooses the steps.

### Run it yourself

This is for the form test. You need Windows, Edge and Python 3.10 or newer. Leave the mouse and keyboard alone while it runs, about four minutes.

```
python bench/form.py path/to/spacelaunch.exe 20 result.json
```
