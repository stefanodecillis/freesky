# Working on FreeSky

`docs/architecture.md` explains the design. Read it first.

## Build it

On Linux, in the container that holds everything it needs. It is Debian 13, so the result runs there and on newer systems:

    scripts/dev.sh cargo build --release -p freesky-gtk
    target/release/freesky

On macOS, with Xcode 26, Rust and CMake installed:

    ./macos/build-app.sh
    open macos/.build/FreeSky.app

`CODESIGN_IDENTITY` names a certificate of yours. Without one macOS asks for the permissions again after each build. A
build of your own does not update itself.

## Test it

    scripts/dev.sh cargo test                              # everything, in the container
    scripts/dev.sh tests/desktop/sway.sh <command>         # inside a headless Sway session
    scripts/dev.sh --image gnome tests/desktop/gnome.sh …  # GNOME
    scripts/dev.sh --image kde tests/desktop/kde.sh …      # KDE Plasma

`freesky-api`, `freesky-core` and `freesky-providers` also build with plain `cargo`.

Every pull request is checked on Linux and on macOS, see `.github/workflows/ci.yml`. How a version is made is in
`docs/releasing.md`.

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
