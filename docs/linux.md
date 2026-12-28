# FreeSky on Linux

`crates/freesky-linux` is the Linux platform layer. It needs Wayland: on X11 it
returns an error that says so.

| | Sway, Hyprland | GNOME 46+, Plasma 6.1+ |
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

## A desktop of its own

`own.rs` starts a second Sway without a screen and a session bus, and `LinuxDesktops` sends everything to
whichever desktop the agent is on. For that, nothing in this crate may look into the environment for a session:
it asks `Session` (`session.rs`), which stands for the user's or for ours.

What is different there, and why:

- **A runtime folder of its own**, `$XDG_RUNTIME_DIR/freesky-desktop-<pid>`. Programs put their sockets there
  under fixed names. The first version shared the user's folder, and then the second accessibility bus took the
  place of the first: nobody could read the user's windows any more. `own.py users` looks for that.
- **A bus that starts one service only**, the one for accessibility. A second keyring, settings or file
  service would write to the same files as the user's.
- **No display of the user's** in the environment, and no XWayland. A program that found `DISPLAY` would open
  on the user's screen.
- **Browsers get a profile** in `$XDG_DATA_HOME/freesky/own-desktop`. With the user's own, a second browser
  only tells the first to open a window, and ends as if all were well. Other programs do that too, so
  `open_app` waits there until it sees a window, and otherwise says what has probably happened.
- **No access to what holds the user's keys**, such as the agents for SSH and GPG.
- **It ends with FreeSky**, whatever happens. Sway and the bus each have a small shell in front of them that ends
  them when a pipe from FreeSky closes. (The kernel's signal for the death of a parent would be simpler, but it is
  not sent to a program with file capabilities, and Arch Linux gives Sway one.) Without their display the
  applications go as well. What was started from a terminal does not, so everything carries a mark in its
  environment, and FreeSky takes away what is left when it is started again.

    scripts/dev.sh tests/desktop/sway.sh tests/desktop/own.py
    scripts/dev.sh --image gnome tests/desktop/gnome.sh tests/desktop/beside.py \
      env FREESKY_TEST_OWN=1 tests/desktop/check.py input capture access names typing

`beside.py` runs a command while somebody types in a window of the user's desktop, and fails if a letter is
lost or arrives elsewhere.

## Trying it

    cargo run -p freesky-linux --example freesky-probe                      # what is allowed here
    cargo run -p freesky-linux --example freesky-probe do "active" "click 200 300"
    cargo run -p freesky-linux --example freesky-probe do "capture 30" "frame /tmp/a.ppm"
    cargo run -p freesky-linux --example freesky-probe -- --own do "open Calculator" "active"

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
