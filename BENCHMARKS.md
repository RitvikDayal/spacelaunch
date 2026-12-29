# Benchmarks

How long SpaceLaunch itself takes to fill in a form and save it. No AI is involved, so the time an AI needs to think comes on top.

## Results

SpaceLaunch 0.11.2, the public Windows file, on 28 December 2026. One laptop: Windows 11, Intel Core Ultra 9 275HX, Microsoft Edge.

| Form | Right | Median | Fastest | Slowest |
|---|---:|---:|---:|---:|
| Short note (17 characters) | 20 of 20 | 0.70 s | 0.61 s | 0.90 s |
| Long note (327 characters) | 20 of 20 | 1.12 s | 1.02 s | 1.31 s |

Every run is in [`bench/results/0.11.2-windows.json`](bench/results/0.11.2-windows.json).

## What is measured

- The form has three text fields, a checkbox and a button. All five steps go to SpaceLaunch in one request.
- The clock starts when the steps are sent. It stops when the page itself says that it was saved.
- A run counts as right only if the page then holds exactly the text that was sent.
- Each run opens a new window and starts SpaceLaunch again. Neither is part of the time.

## What it does not tell you

- It is one form in one browser on one Windows PC. Other apps and computers will differ.
- It says nothing about how well an AI chooses the steps.

## Run it yourself

You need Windows, Edge and Python 3.10 or newer. Leave the mouse and keyboard alone while it runs, about four minutes.

```
python bench/form.py path/to/spacelaunch.exe 20 result.json
```
