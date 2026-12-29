# Contributing

Bug reports from real apps help the most: say which system, which app, which AI, and what you asked for. Remove private text from screenshots.

For a code change:

1. `cargo fmt`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test` (runs on a fake desktop, never your screen)

A change to what asks, what is refused or what is sent needs a test that fails without it. Keep changes small, one topic for each pull request, and add a line to `CHANGELOG.md` when users notice it. Prefer little code, and do not add a dependency for a few lines of code.

Wanted most: reports from Macs, tests on Wayland, and setup reports for the AI apps marked "no" in [Connect an AI](docs/connect-an-ai.md).

Keep `NOTICE`: the licence of the code in `crates/` requires it.

Every change is a pull request to `main`, with green checks and all comments answered. [REVIEWING.md](REVIEWING.md) says what we look at. Please also read the [code of conduct](CODE_OF_CONDUCT.md).

## Where the code is

| File | Job |
|---|---|
| `src/mcp.rs` | The tools, and the protocol AI apps speak |
| `src/agent.rs` | The loop for using a model directly |
| `src/config.rs` | Settings, and picking an AI by name |
| `src/hand.rs` | Looks at the app and acts on it |
| `src/risk.rs` | Decides what needs your yes |
| `src/live.rs` | Live: the talk with a model that sees the whole screen; `src/platform/screen.rs` decides what is black |
| `src/orb/` | The orb: drawing, microphone, speech, and the AI behind it |
| `src/instant.rs` | Requests that need no AI |
| `src/practice.rs` | Turns steps that worked twice into a task |
| `src/skills.rs` | What it learned about each app and what came with it (`skills/apps/`); the AI's guide is `skills/computer-use/` |
| `src/sites.rs` | Websites and folders it opens and searches by name |
| `src/platform/` | What differs per system |
| `crates/` | Screen capture, input and control lists, see `NOTICE` |

`cargo test` runs on a fake desktop: it never touches your screen. Changes need `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and a test that fails without them.
