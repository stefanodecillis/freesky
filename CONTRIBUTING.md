# Working on FreeSky

`docs/architecture.md` explains the design. Read it first.

    scripts/dev.sh cargo test                              # everything, in the container
    scripts/dev.sh tests/desktop/sway.sh <command>         # inside a headless Sway session
    scripts/dev.sh --image gnome tests/desktop/gnome.sh …  # GNOME
    scripts/dev.sh --image kde tests/desktop/kde.sh …      # KDE Plasma

`freesky-api`, `freesky-core` and `freesky-providers` also build with plain `cargo`.

Pull requests are checked on Linux only. After a change in `macos/`, or in the crates it is built from,
run the steps of the job `macos` in `.github/workflows/ci.yml` on a Mac.

## Rules

- `cargo fmt`, and `cargo clippy --all-targets -- -D warnings` must be clean.
- A behaviour comes with a test that fails without it.
- Tests that call a real provider are `#[ignore]`d and read `FREESKY_TEST_*` variables.
- Never log or print pixels, audio, typed text, transcripts or keys.
- What is measured is a number, a word from a list or the name of a public model, and stands in `docs/telemetry.md`.
- No silent fallback: if something is unsupported, return the error that says so.
- Errors a person will read say what happened and what to do about it.
- Comments explain why, not what. Keep them short.
- Commits are small, in the imperative, and credit people only.
