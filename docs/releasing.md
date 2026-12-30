# Making a version

Everything is made by GitHub, in `.github/workflows/release.yml`. Nobody builds a version on their own computer.

## Channels

| | What it is | When | Who gets it |
|---|---|---|---|
| **stable** | `0.1.1` | when somebody starts it | everybody |
| **nightly** | `0.1.1-nightly.20261231.12` | every night on which something has changed | who has chosen it in Settings, General |
| **preview** | `0.1.1-preview.20261231.12` | when somebody starts it, from any branch | nobody: the files are at the run of the workflow |

Versions follow [SemVer](https://semver.org). `Cargo.toml` says which one comes next, and everything reads it from there. A
nightly is called after the version it leads to, so the finished one is always newer.

## A stable version

1. In a pull request, run `scripts/set-version.sh 0.1.1` unless `Cargo.toml` says it already, and write in
   `CHANGELOG.md` below `## 0.1.1` what is new for the people who use FreeSky. That text stands at the top of the page.
2. Merge it, and wait for the checks of `main`.
3. Actions, Release, *Run workflow*, `stable`. Or `gh workflow run release.yml -f channel=stable`.
4. Raise the version again when the next change is merged. Until then the nightlies count on by themselves.

A tag `v0.1.1` that somebody pushes does the same as step 3, if `Cargo.toml` agrees.

The workflow runs all checks on that very commit, builds for both systems, signs, has Apple check the application, and
only then shows the release, with every file at once. If a part fails, nothing is public: repair it and start the workflow
again. A version that is out is never replaced. If it is bad, make the next one.

## What is on the page of a release

| File | For |
|---|---|
| `FreeSky.dmg` | people with a Mac |
| `FreeSky-macos.zip`, `appcast.xml` | the updater on macOS, and the install script |
| `freesky-linux-x86_64.tar.gz`, `freesky-linux-aarch64.tar.gz` | people with Linux, the updater, and the install script |
| `latest-linux.json`, `latest-linux.json.sig` | the updater on Linux |
| `install.sh` | <https://freesky.dev/install.sh> leads to the one of the newest stable version |
| `SHA256SUMS` | the install script, and who wants to check by hand |

The names carry no version, so `releases/latest/download/FreeSky.dmg` is always the newest. The text has what is new, every
pull request and every commit since the version before (`scripts/release/notes.py`). GitHub keeps a proof of where each file
was built: `gh attestation verify FreeSky.dmg -R stefanodecillis/freesky`.

The release called `nightly` holds only the feeds of the nightly channel, and `speech-granite-5.0-470m` the file that
FreeSky downloads to listen on the computer itself. Do not delete them. The ten newest nightlies are kept.

## Set up once

**The environment `release`** (Settings, Environments) lets only `main` and tags `v*` have these secrets:

| Secret | What it is |
|---|---|
| `MACOS_CERTIFICATE`, `MACOS_CERTIFICATE_PASSWORD` | a "Developer ID Application" certificate with its key, as .p12 in base64, and its password |
| `APPLE_API_KEY`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` | a team key of App Store Connect with the role Developer, for Apple's check |
| `UPDATE_SIGNING_KEY` | the ed25519 key that signs updates on both systems, 32 bytes in base64 |

- **Whoever loses `UPDATE_SIGNING_KEY` cannot update anybody any more**, because the installed applications trust only its
  public half. Keep a copy in a safe place outside GitHub.
- Without the certificate a stable or nightly version fails, and nothing is published. A preview builds without it.
- `gh variable set PAUSE_NIGHTLY -b true` stops the nightly versions, `gh variable delete PAUSE_NIGHTLY` starts them again.
