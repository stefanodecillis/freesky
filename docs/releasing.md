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

The workflow runs all checks on that very commit, builds for both systems, signs, has Apple check the application, and
only then shows the release, with every file at once. If a part fails before that, nothing is public: repair it and start
the workflow again. A version that is out is never replaced. If it is bad, make the next one. An older one that is finished
late, or repaired, does not take the place of a newer one.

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

**The environment `release`** (Settings, Environments) lets only `main` have these secrets:

| Secret | What it is |
|---|---|
| `MACOS_CERTIFICATE`, `MACOS_CERTIFICATE_PASSWORD` | a "Developer ID Application" certificate with its key, as .p12 in base64, and its password |
| `APPLE_API_KEY`, `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` | a team key of App Store Connect with the role Developer, for Apple's check |
| `UPDATE_SIGNING_KEY` | the ed25519 key that signs updates on both systems, 32 bytes in base64 |

- **Whoever loses `UPDATE_SIGNING_KEY` cannot update anybody any more**, because the installed applications trust only its
  public half. Keep a copy in a safe place outside GitHub.
- Without the certificate a stable or nightly version fails, and nothing is published. A preview builds without it.
- `gh variable set PAUSE_NIGHTLY -b true` stops the nightly versions, `gh variable delete PAUSE_NIGHTLY` starts them again.

## The part for macOS

`scripts/release/macos.sh` makes `FreeSky.dmg`, `FreeSky-macos.zip` and `appcast.xml`: one application for Apple silicon and
Intel, signed from the inside out, checked by Apple, with the ticket attached. Before it hands anything over it checks it as
a Mac would. It works in two halves:

    scripts/release/macos.sh build unsigned       # without any secret
    scripts/release/macos.sh sign unsigned out    # with all of them

**The two never meet.** Everything that FreeSky is made of has a say while it is built: a build script of any dependency is a
program that runs with the rights of the account. It could sign with a keychain that is open, read a key from the disk, and
read the secrets of the script that has started it, because macOS shows every program what the others of the account were
started with. So `build` refuses to run where a secret is set, and `sign` builds nothing and starts nothing of what was
built. A build script may also leave a program behind that waits for the secrets. That is why the workflow runs the two in
jobs of their own, on two computers, and hands over only the archive in `unsigned`.

`sign` opens a keychain of its own only while something is signed, and writes the key for Apple only while Apple looks.
Sparkle's program for signing the list of versions is fetched anew and compared with the hash that SwiftPM knows.

### The certificate and the key, once

1. **Certificate.** In Keychain Access: Certificate Assistant, *Request a Certificate From a Certificate Authority*, saved
   to disk. At [developer.apple.com](https://developer.apple.com/account/resources/certificates) the account holder makes a
   *Developer ID Application* certificate from it. Open it, then export it together with its key as .p12 with a password.
   One certificate is enough for all applications of a developer, so use the one you have.
2. **Key for Apple's check.** At [appstoreconnect.apple.com](https://appstoreconnect.apple.com/access/integrations/api),
   Users and Access, Integrations, *Team Keys*, a key with the role Developer. The .p8 can be downloaded only once.
3. Put both into the environment `release`:

       base64 -i certificate.p12 | gh secret set MACOS_CERTIFICATE --env release
       gh secret set MACOS_CERTIFICATE_PASSWORD --env release
       gh secret set APPLE_API_KEY --env release < AuthKey_XXXXXXXXXX.p8
       gh secret set APPLE_API_KEY_ID --env release
       gh secret set APPLE_API_ISSUER --env release

The team is read from the certificate and stands nowhere else.

The logs of a release are public. The script therefore shows no secret, and nothing that is made from one: they are in no
command line, and what has to be a file is in a folder that only the account can open and that is gone at the end, also
after a failure or an abort. Only the id of Apple's key and its issuer
are arguments of `notarytool`, which takes them in no other way; they open nothing without the key. The folder with the
results may hold nothing else, before and after. `python3 -m unittest tests/release/test_macos_secrets.py` tries all of
that on a Mac with made-up secrets. Run it after every change of the script.

The list of versions says for whom a version is, and is signed with that: a nightly that somebody puts where the finished
versions are reaches nobody who has not asked for nightlies.

### Try it without signing

    FREESKY_ALLOW_UNSIGNED=1 scripts/release/macos.sh out

does both halves at once and needs Xcode 26, Rust with `rustup`, and CMake. There is no `appcast.xml`, and the application never updates itself. On
another Mac it opens only after *Open Anyway* in System Settings, Privacy & Security. Some of the secrets without the others
is an error. Whether an update works is tried with `scripts/try-macos-update.sh`.

From the environment it takes, besides the secrets: `FREESKY_VERSION` (else from `Cargo.toml`), `FREESKY_BUILD_NUMBER` (the
time in seconds, decides what is newer, and `sign` takes no other), `FREESKY_CHANNEL`, `FREESKY_DOWNLOADS` (where the files will be) and
`FREESKY_NOTES_URL` (what "What's new" opens).

### Renew

- **The certificate is valid until 29 January 2028.** From then on nothing new can be signed, but what was signed before
  goes on working and can still be downloaded: the signature says when it was made. Some weeks earlier, make a new one
  as above, in the same team, and replace `MACOS_CERTIFICATE` and its password. Updates, permissions and the keychain go
  by the team, so nobody notices. Never revoke the old one because of that: what it has signed could no longer be
  installed.
- **A key of App Store Connect** can be revoked and replaced at any time. Nothing that is out depends on it.
- **`UPDATE_SIGNING_KEY`** belongs to the public key in `macos/build-app.sh`, and the script stops if they do not fit. An
  installed FreeSky takes nothing signed with another one: everybody would have to download `FreeSky.dmg` once by hand.

## The part for Linux

### The archive

    scripts/dev.sh scripts/release/linux.sh out

builds `freesky-linux-<processor>.tar.gz` for the processor it runs on, in the container of `docker/dev.Dockerfile`, and starts what it has
packed. Everything lies in a folder `freesky`:

| | |
|---|---|
| `bin/freesky` | finds `lib` from wherever it lies (`$ORIGIN`) |
| `lib/libgtk4-layer-shell.so.0` | the one library that desktops do not bring along |
| `share` | the entry for the menu, icons, metainfo |
| `LICENSE`, `THIRD-PARTY-LICENCES` | the second is collected by `scripts/release/licences.py` from the sources that were built in |

- The version is the one in `Cargo.toml`. `Cargo.lock` has to agree, and `scripts/set-version.sh` sees to both.
- Files carry the time of the commit. Without `.git`, as in the container of a worktree, set `SOURCE_DATE_EPOCH`. The same
  commit gives the same archive as long as the container is the same: its packages are Debian's of the day it was made.
- The script fails if the program names the folders it was built in, or needs a newer glibc than `install.sh` lets in.
- It is built on Debian 13 and needs glibc 2.39, GTK 4.18, libadwaita 1.7, PipeWire, xkbcommon and Wayland.

| Runs on | |
|---|---|
| Debian 13, Ubuntu 25.10 and 26.04, Fedora 43, Arch, openSUSE Tumbleweed | tried: the packages that `install.sh` names, then the demo under Sway |
| Ubuntu 25.04, Fedora 42 | should, by their versions |
| Ubuntu 24.04 and Mint 22, Fedora 41, Debian 12 | too old, and `install.sh` says so |
| Alpine and others with musl | no |

There is no `.deb`. Without a repository of our own nobody would ever update it.

### The feed

    FREESKY_VERSION=0.1.1 FREESKY_CHANNEL=stable FREESKY_DOWNLOADS=https://github.com/…/releases/download/v0.1.1 \
      FREESKY_NOTES_URL=https://github.com/…/releases/tag/v0.1.1 UPDATE_SIGNING_KEY=… scripts/release/linux-feed.sh out

writes `latest-linux.json` and `latest-linux.json.sig` for both archives in `out`. It refuses a key that is not the other half of the one
in `crates/freesky-update/src/feed.rs`. `install.sh` reads the feed with `sed`, so its form is fixed.

### install.sh

Checks the hash always, and the signature if there is OpenSSL 3. Many systems do not have that, a Mac never. Then the
encrypted connection to GitHub has to do, over which the script itself has come as well. On a Mac, Apple's signature has to be
that of our team, and the version the one that was announced. Its tests need Docker and an archive:

    tests/release/install.sh out/freesky-linux-x86_64.tar.gz                             # everything, on Debian 13
                                                                                         # with dash, BusyBox and wget
    tests/release/install.sh out/freesky-linux-x86_64.tar.gz fedora:43 archlinux:latest  # only whether it starts there

The part for macOS runs there with stand-ins for Apple's commands.

### If a version is bad

Make a newer one. A version that does not start is refused by itself, and the one before goes on. Taking the feed back stops others from
getting it, but brings nobody back who has it.
