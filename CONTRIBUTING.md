# Contributing

Bug reports from real apps help the most: say which system, which app, which AI, and what you asked for. Remove private text from screenshots.

For a code change:

1. `cargo fmt`
2. `cargo clippy --all-targets -- -D warnings`
3. `cargo test` (runs on a fake desktop, never your screen)

A change to what asks, what is refused or what is sent needs a test that fails without it. Keep changes small, one topic for each pull request, and add a line to `CHANGELOG.md` when users notice it. Prefer little code, and do not add a dependency for a few lines of code.

Wanted most: a macOS backend (`src/platform/`), tests on Wayland, and setup reports for the AI apps marked "no" in the README.

Code in `vendor/freefall/` comes from [Freefall](https://github.com/walidboulanouar/freefall). List any change there in its README.

Every change is a pull request to `main`, with green checks and all comments answered. [REVIEWING.md](REVIEWING.md) says what we look at. Please also read the [code of conduct](CODE_OF_CONDUCT.md).
