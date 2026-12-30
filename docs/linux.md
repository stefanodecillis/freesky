# FreeSky on Linux

`crates/freesky-linux` is the Linux platform layer. It needs Wayland: on X11 it
returns an error that says so.

| | Sway, Hyprland | GNOME 48+, Plasma 6.1+ |
|---|---|---|
| Sees through | `wlr-screencopy`, one picture per change | the ScreenCast portal, over PipeWire |
| Acts through | its own virtual pointer and keyboard | the RemoteDesktop portal, over libei |
| Asks the user | never: these compositors trust every program | once, then a restore token |
| Knows windows from | the compositor's IPC socket | Plasma: a KWin script. GNOME: the shell's accessibility tree |
| Excluded applications | blanked | Plasma: blanked. GNOME: the capture pauses |

## Public surface

    LinuxPlatform::connect(app_id).await   // Platform. Asks the user nothing yet
    LinuxAudio::default()                  // AudioIo
    Keyring                                // SecretStore
    Shortcuts::register(app_id, open, stop, mute).await, then .next().await

`app_id` is the name of the installed `.desktop` file. Portals show it to the user, and
GNOME accepts no global shortcuts without it.

## Inside one application

`inside/` is the only code for it, and `LinuxComputer` sends everything either there or to `LinuxPlatform`, which
knows nothing of it. No Wayland desktop lets a program click into a window that lies behind others. There are two ways
around that, and both are a `Room`:

**A browser of the Chromium family (`page.rs`)**, on every desktop. Since version 144 it lets others in through the
DevTools protocol once the user has allowed that at `chrome://inspect/#remote-debugging`, and it asks at every new
connection. `doors.rs` finds the running ones by the file `DevToolsActivePort` in their profile.

- The page is the agent's whole screen. What the browser draws around it is not in the picture, but the usual
  shortcuts work (`mod+l`, `mod+t`, `mod+1`, `alt+left`), because `page.rs` does what the browser would.
- It works in a tab, never in a new window: a new window takes the user's keyboard on GNOME and Plasma.
- Questions about controls run in a world of their own and use the browser's accessibility names, so a page cannot
  answer for itself. Frames of other sites have a connection of their own.
- Right clicks, file dialogs and what belongs to the browser are refused with a sentence that sends the model outside.

A window that is fully covered is put to sleep after a few seconds: it draws one picture a second or none, and
clicks take five seconds. Being recorded keeps it awake, so on GNOME and Plasma the user shares the window once
(`portal/share.rs`), and nobody looks at those pictures. Sway and Hyprland can make a display that nobody sees, and
the window is there while the agent works in it (`hideaway.rs`). A small shell gives it back even if FreeSky dies.

**A second seat (`seat.rs`)**, on Sway only: a pointer and a keyboard of the agent's own, for any application that is
not built on Chromium. A new seat begins with the focus where the user is, so before it types it makes sure
that the focus is in the window it works in. GTK looks for seats only when an application starts, so one that is older than
the seat is refused. With `seat freesky fallback false` in Sway's configuration none is.

    scripts/dev.sh tests/desktop/sway.sh tests/desktop/inside.py [work browser after end refusal question seat]
    FREESKY_TEST_KEY=... tests/tasks/run.sh --desktop gnome inside_form inside_look inside_show inside_both

`inside.py` does all of it under a window in which somebody types the whole time, and fails if a letter is lost or
arrives elsewhere.

## Listening on the computer itself

`crates/freesky-speech` is the same on Linux and macOS; `docs/architecture.md` says how it works. What is special here:

- The download lies in `$XDG_DATA_HOME/freesky/speech`, usually `~/.local/share/freesky/speech`.
- The library behind it is C++ and built from source, so the container has CMake. An image from before that has to be built
  anew: `docker build -t freesky-dev:base --target base -f docker/dev.Dockerfile docker`, and the same for the others.
- Left alone, it would be built for the processor of the computer that builds it, and crash on others. `.cargo/config.toml`
  asks for AVX2, FMA, F16C and BMI2 instead. `can_listen` looks for them before anything of the library is called, and without
  them FreeSky does not offer it. Cargo reads that file only when it is started inside the repository.

The demo plays a download without any: `FREESKY_DEMO_DOWNLOAD=works freesky --demo settings`. "stays" stops in the middle,
"breaks" loses the connection there, "full" finds no room on the disk the first time. `FREESKY_DEMO_FIRST=1` begins with the first setup.
Somebody who has connected only ChatGPT is what it shows. `tests/desktop/gtk_listening.sh` goes through all of it.

With the real file, and a folder of recordings whose names are what is said in them ("Open Safari.wav", mono, 16 bits):

    FREESKY_TEST_SPEECH_MODEL=... FREESKY_TEST_RECORDINGS=... \
      cargo test --release -p freesky-speech -- --ignored --nocapture

## Updates

`crates/freesky-update` does the work, `updates.rs` and `ui/updates.rs` in `freesky-gtk` decide when and show it. macOS has
Sparkle for this. `docs/releasing.md` says where the versions come from.

    ~/.local/share/freesky/versions/0.1.1/bin/freesky
                           current -> versions/0.1.1    has run well, and is what starts
                           next -> versions/0.1.2       is complete, and waits for its first start
                           refused                      the version that did not start here
                           left                         the version that somebody has gone back from
                           update.lock                  whoever changes something here holds it, install.sh too
    ~/.local/bin/freesky -> ~/.local/share/freesky/current/bin/freesky

**Only an installation of this kind is touched** (`Home::of`), which `scripts/install.sh` makes. A package of the system
or a build of your own does not look for updates, and says so in the settings. Neither do debug builds and `--demo`.

**What is trusted.** `latest-linux.json` names the version, and for each processor an address, a size and a SHA-256. Its
signature (Ed25519) must fit the key in `feed.rs`, whoever has sent it. It also names its channel: *Stable* takes nothing
else, *Nightly* takes both. It counts only if its version is newer than the one
that runs, so an old feed with a good signature is no way back. Nothing is unpacked before size and hash are right, and
only plain files and folders come out of the archive. The requests carry `freesky/<version>` as their user agent and
nothing else about the computer.

**When.** Within a minute of the start and then every six to seven hours, by the clock, so that a computer that sleeps a
lot looks as well. With *Update automatically* off, only when somebody asks: in the settings, in the menu, or with
`freesky update`. A download goes on where it has stopped.

**It restarts by itself only while nobody uses FreeSky** (`rest.rs`): no task, no open question, bar, settings and setup
closed, no words left unsent in the bar, nothing copied from it that could still be pasted, nothing recorded, no sign-in and no other download, and all that for five minutes. Then it is there again in the
background, without a bar and without the microphone. The last answer and the last task are gone from its menu then, as
after every start.

**Whoever does not want to wait** finds *Restart to update* at the top of the tray's menu, or of the bar's where there is no
tray. From the moment a version is ready, the icon in the tray has a dot. During a task FreeSky asks first.

**The first start of a version is watched by the one before it** (`trial.rs`). `freesky` still starts the old one. That sees
`next`, starts it with the same arguments, and looks on: the new one has to come onto the session bus and answer from
its main loop for ten seconds. Only then does `current` change. If it falls over or hangs, it is deleted, its name goes
into `refused`, and the old one simply goes on. So nothing of the new version is needed to get back, and going back
is not a step of its own that could fail. If the desktop has ended meanwhile, nobody is to blame, and it is tried again.
Two versions are kept at most.

**Going back by hand.** `FREESKY_VERSION=0.1.0 sh install.sh` puts an older version in place and notes the one it has left. The
updater then waits for a version newer than that, or until somebody asks for updates. If FreeSky does not get as far as
that, the version before is mostly still there: `ln -sfn versions/0.1.0 ~/.local/share/freesky/current`.

A debug build looks for updates if it is told where, with `FREESKY_UPDATE_TEST_PAGE`, `FREESKY_UPDATE_TEST_KEY` and
`FREESKY_UPDATE_TEST_QUIET` (seconds). It then takes the name of its folder for its version. `gtk_update.sh` goes the whole way like
this, and `FREESKY_DEMO_UPDATE=ready freesky --demo settings` only shows it ("own", "downloading", "failed").

    scripts/dev.sh tests/desktop/sway.sh tests/desktop/gtk_update.sh

## Trying it

    cargo run -p freesky-linux --example freesky-probe                      # what is allowed here
    cargo run -p freesky-linux --example freesky-probe do "active" "click 200 300"
    cargo run -p freesky-linux --example freesky-probe do "capture 30" "frame /tmp/a.ppm"
    cargo run -p freesky-linux --example freesky-probe do "inside Chromium" "notes" "press mod l"

It writes a picture only to a file it is given, and never prints one.

## Tests

`tests/desktop/check.py SUITE...` drives the probe against a real GTK window and checks
what arrived there. It runs inside the session scripts next to it:

    scripts/dev.sh cargo build -p freesky-linux --examples
    scripts/dev.sh tests/desktop/sway.sh tests/desktop/check.py input capture takeover
    scripts/dev.sh --image gnome tests/desktop/gnome.sh tests/desktop/check.py input typing
    FREESKY_DOCKER_ARGS="-e FREESKY_TEST_OUTPUTS=2 -e FREESKY_TEST_SCALE=1.5 -e FREESKY_TEST_SIZE=1920x1200" \
      scripts/dev.sh --image kde tests/desktop/kde.sh tests/desktop/check.py displays

Suites: `input`, `capture`, `takeover`, `displays`, `access`, `names`, `popups`, `apps`,
`typing`, `still`, `pause`, `lost` (portals only), `audio`, `services`. `FREESKY_TEST_LOAD=3` keeps
three processors busy meanwhile, `FREESKY_TEST_TRANSFORM=90` turns the display. Plasma and Hyprland need a GPU at
`/dev/dri/renderD128`. A checkout that changes the Dockerfile should set
`FREESKY_IMAGE=some-name`, or it replaces the images of every other checkout.

## Things that are not obvious

**GTK falls over a closing window.** A screen reader asks GTK for the windows one by one. If one has closed in the
meantime, GTK 4.18 (`gtkatspiroot.c`) answers with the last window there is, and crashes if that is not
in the accessibility tree. `ui::keep_the_last_window_known` keeps it there.

**Telling the user from ourselves.** Where `/dev/input` is readable, everything there is
the user: we never create a kernel device. Being in the `input` group is the user's
choice and we do not ask for it. Otherwise:

- wlroots: the compositor reports every input event through `ext-idle-notify` with a
  timeout of one millisecond, and handles one connection strictly in order. Activity reported
  while none of our own requests is unconfirmed is somebody else's. This is exact. The position
  of the pointer is not used: Hyprland moves it by itself when it focuses a window.
- Plasma: the same notices. KWin deals with libei and Wayland in turn, so a question over
  Wayland after each injection ends what is ours. Also the pointer position that comes
  with every picture, compared with where we put it.
- GNOME: the idle time Mutter counts. It cannot separate the user from us within 250 ms
  of our own input, so a takeover is noticed when the agent next pauses for that long.

Escape twice works only with `/dev/input`. Everywhere else the stop shortcut does that job.

**The default browser.** Read from the `mimeapps.list` files, in the order of the specification, one of
the desktop's own (`gnome-mimeapps.list`) before the general one. `xdg-settings` would say the same, but is
not installed everywhere. If nothing is set there, the agent is told nothing.

**Typing.** On wlroots we bring our own keymap and add keys to it as needed, so any
character can be typed. Portals only take presses of keys the user has. Other characters
go over the clipboard, which gets its contents back 400 ms later.

**libei, not the portal's Notify methods.** On a scaled GNOME 48 display the portal
refuses positions beyond the logical size, and Mutter divides what is left by the scale.
Most of the screen cannot be reached that way.

**No pointer in pictures from GNOME 48.** In that mode Mutter first sends the pointer
alone and counts it against the rate limit of the picture, which can then stay away for
good. Fixed in 49, where we ask for it.

**Missing pictures.** Compositors send one only when something changes. If a gap in the
buffer numbers shows that one was lost, or if we kept one back, the stream is restarted,
which brings a complete one.

**Which display is which.** Plasma gives its streams no position. Their PipeWire nodes
are named after the output. If that fails too, the session is refused: guessing would
mean clicking on the wrong display.

**What is on top.** `element_at` guards every click, so a wrong answer is worse than none.

- GTK 4 ignores open popovers in its own hit test. Every popup takes the keyboard focus,
  so those that are open are found on the way from the focused control to its window.
  Then the window has to be able to find the focused control: if it cannot, something is
  in between that was not recognised, and the answer is `None`.
- GTK 4 also places what is in a popup up to nine pixels off, so near the edge of a menu
  entry the answer is `None`.
- GTK 3 and Qt menus are windows of their own, whose position nobody knows. While one is
  open the answer is `None` everywhere in that application.
- An answer counts only if no focus or window event came in while it was looked up.
- A popup that does not take the focus, such as a list of completions, is not noticed.

**Asking applications.** They answer one question at a time, half a millisecond each when
idle. The core asks for the target, the focus and the window at once, so everything else
steps aside for `element_at`. And nothing may be sent to an object without a name: the
accessibility bus disconnects whoever does.

**Where windows are on GNOME.** The shell describes its windows to assistive technology,
with their shadows. The size of the shadow is known for GTK 4 with and without libadwaita
and for windows that have none. Others, such as a floating Firefox, have no known position,
and then controls have no bounds.

**A still screen may not be finished.** On a busy machine GTK was seen to draw a pressed
button and then nothing for 1.8 seconds before it drew the result. The capture was not
behind. Waiting for "the first change and then quiet" stops in that gap.

**Excluded applications on GNOME.** Nobody says where windows are, so while an excluded
application is running, every picture is checked: it passes only if that application shows
no window and the active window is known to be another one. A program that hides from
accessibility while another one is active is not noticed.

**Shortcuts on GNOME.** Some combinations belong to GNOME itself, such as
`super+shift+space` (previous input source) and `ctrl+alt+escape` (cycle panels). It accepts
them without an error and never reports a press. The defaults avoid them.
