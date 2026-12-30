# The Linux part of a release

For `docs/releasing.md`.

## The archive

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
- Files carry the time of the commit. Without `.git`, as in the container of a worktree, set `SOURCE_DATE_EPOCH`.
- It is built on Debian 13 and needs glibc 2.39, GTK 4.18, libadwaita 1.7, PipeWire, xkbcommon and Wayland.

| Runs on | |
|---|---|
| Debian 13, Ubuntu 25.10 and 26.04, Fedora 43, Arch, openSUSE Tumbleweed | tried: the packages that `install.sh` names, then the demo under Sway |
| Ubuntu 25.04, Fedora 42 | should, by their versions |
| Ubuntu 24.04 and Mint 22, Fedora 41, Debian 12 | too old, and `install.sh` says so |
| Alpine and others with musl | no |

There is no `.deb`. Without a repository of our own nobody would ever update it.

## The feed

    FREESKY_VERSION=0.1.1 FREESKY_DOWNLOADS=https://github.com/…/releases/download/v0.1.1 \
      FREESKY_NOTES_URL=https://github.com/…/releases/tag/v0.1.1 UPDATE_SIGNING_KEY=… scripts/release/linux-feed.sh out

writes `latest-linux.json` and `latest-linux.json.sig` for both archives in `out`. It refuses a key that is not the other half of the one
in `crates/freesky-update/src/feed.rs`. `install.sh` reads the feed with `sed`, so its form is fixed.

## install.sh

Checks the signature if there is OpenSSL 3, and the hash always. Its tests need Docker and an archive:

    tests/release/install.sh out/freesky-linux-x86_64.tar.gz                             # everything, on Debian 13
    tests/release/install.sh out/freesky-linux-x86_64.tar.gz fedora:43 archlinux:latest  # only whether it starts there

The part for macOS runs there with stand-ins for Apple's commands.

## If a version is bad

Make a newer one. A version that does not start is refused by itself, and the one before goes on. Taking the feed back stops others from
getting it, but brings nobody back who has it.
