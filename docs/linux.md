# FreeSky on Linux

`crates/freesky-linux` is the Linux platform layer. It needs Wayland: on X11 it
returns an error that says so.

| | Sway, Hyprland | GNOME 46+, Plasma 6.1+ |
|---|---|---|
| Sees through | `wlr-screencopy`, one picture per change | the ScreenCast portal, over PipeWire |
| Acts through | its own virtual pointer and keyboard | the RemoteDesktop portal, over libei |
| Asks the user | never: these compositors trust every program | once, then a restore token |
| Knows windows from | the compositor's IPC socket | Plasma: a KWin script. GNOME: accessibility only |
| Excluded applications | blanked | Plasma: blanked. GNOME: the capture pauses |

## Public surface

    LinuxPlatform::connect(app_id).await   // Platform. Asks the user nothing yet
    LinuxAudio::default()                  // AudioIo
    Keyring                                // SecretStore
    Shortcuts::register(app_id, open, stop).await, then .next().await

`app_id` is the name of the installed `.desktop` file. Portals show it to the user, and
GNOME accepts no global shortcuts without it.

## Trying it

    cargo run -p freesky-linux --example freesky-probe                      # what is allowed here
    cargo run -p freesky-linux --example freesky-probe do "active" "click 200 300"
    cargo run -p freesky-linux --example freesky-probe do "capture 30" "frame /tmp/a.ppm"

It writes a picture only to a file it is given, and never prints one.

## Tests

`tests/desktop/check.py SUITE...` drives the probe against a real GTK window and checks
what arrived there. It runs inside the session scripts next to it:

    scripts/dev.sh cargo build -p freesky-linux --examples
    scripts/dev.sh tests/desktop/sway.sh tests/desktop/check.py input capture takeover
    scripts/dev.sh --image gnome tests/desktop/gnome.sh tests/desktop/check.py input typing
    FREESKY_DOCKER_ARGS="-e FREESKY_TEST_OUTPUTS=2 -e FREESKY_TEST_SCALE=1.5 -e FREESKY_TEST_SIZE=1920x1200" \
      scripts/dev.sh --image kde tests/desktop/kde.sh tests/desktop/check.py displays

Suites: `input`, `capture`, `takeover`, `displays`, `access`, `apps`, `typing`, `lost`
(portals only), `audio`, `services`. Plasma and Hyprland need a GPU at
`/dev/dri/renderD128`. A checkout that changes the Dockerfile should set
`FREESKY_IMAGE=some-name`, or it replaces the images of every other checkout.

## Things that are not obvious

**Telling the user from ourselves.** Where `/dev/input` is readable, everything there is
the user: we never create a kernel device. Being in the `input` group is the user's
choice and we do not ask for it. Otherwise:

- wlroots: the compositor reports every input event through `ext-idle-notify` with a
  timeout of zero, and handles one connection strictly in order. Activity reported
  while none of our own requests is unconfirmed is somebody else's. This is exact.
- Plasma: the pointer position that comes with every picture, compared with where we put
  it, and the same idle notices for the keyboard.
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

**Excluded applications on GNOME.** Nobody says where windows are, so while an excluded
application is running, every picture is checked: it passes only if that application shows
no window and the active window is known to be another one. A program that hides from
accessibility while another one is active is not noticed.

**Shortcuts on GNOME.** `super+shift+space` and `ctrl+alt+escape`, the defaults, belong to
GNOME itself (previous input source, cycle panels). It accepts them without an error and
never reports a press. `super+alt+space` and `super+alt+escape` work.
