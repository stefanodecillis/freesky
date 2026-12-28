# How FreeSky works

FreeSky is a desktop agent you can talk to while it works. It sees the screen,
moves the pointer, types, draws on top of other applications, and stops the
moment you stop it.

## Parts

| Crate | Job | Depends on |
|---|---|---|
| `freesky-api` | Types and traits. The contract. | nothing of ours |
| `freesky-core` | Sessions, the agent loop, safety, execution, settings | api |
| `freesky-providers` | Model adapters | api |
| `freesky-motion` | Draws the animations for a working agent | api |
| `freesky-linux` | Capture, input, accessibility, shortcuts, audio, key storage | api |
| `freesky-gtk` | The Linux application, `freesky` | all of the above |
| `freesky-ffi` | C interface for the Swift application | api, core, providers, motion |
| `macos/` | The macOS application: AppKit, SwiftUI and the macOS platform layer | ffi |

Core, providers and platforms never depend on each other. If two of them need to
share something, it belongs in `freesky-api`.

## Two models, two jobs

Measured on 25 December 2026 with a 1440×900 desktop and 8 targets:

| Model | Targets hit | Time to act (median) |
|---|---|---|
| Claude Haiku 5.5, Sonnet 5.6 | 8/8 | 1.1 s |
| GPT-6.1 Terra (priority) | 8/8 | 1.2 s |
| Gemini 3.5 Flash-Lite | 8/8 | 1.1 s |
| Gemini 4 Neon, highest thinking | 8/8 | 15 s |
| gpt-realtime-2.1 | 0/8 to 2/8 | 2 s |

Speech models cannot point, and vision models cannot listen. So:

- The **agent** model looks at the screen and acts.
- Speech is **transcribed** and goes to the agent as text. Nobody there could start a
  conversation. A transcriber hears words in a noise now and then ("Thank you" is a favourite), and
  people talk to each other, so the agent is told that the microphone has heard this, and ends
  without a word if it is not clearly a request (`When` in `agent.rs`). During a task, what is said
  is a correction or an addition: the agent drops what it was about to do and goes on with it. A
  plain "stop" ends the task without asking any model.
- If the user wants spoken replies (`voice.replies_aloud`, off by default), a **live** model holds
  the conversation. Its only tools start, correct, pause and stop the agent's task, pass on a yes
  or no, and wait. It is told what the agent is doing, and asked to speak only when there is an
  answer, a question or a problem. With OpenAI it is asked for a reply only once the transcript
  of what was heard has words in it; left to itself, the server replies to every noise.
- When the live model's limit is used up, the transcriber stands in, with the sentence that was
  just being said. With only a live model and no spoken replies, that one listens, without a voice.

No provider accepts more than about one picture a second, not even for "live
video". FreeSky therefore watches the screen itself, and decides locally what is worth a
model's attention. It does so only when it needs a picture: recording starts with a tool
call and ends with the picture for the next request. While the model thinks, the user is
asked or has control, and while nothing is going on, nothing is recorded (`Watch` in
`perception.rs`). No input goes out before there is a picture of now: it tells whether the
place of a click is still the same, and later what the click has changed.

## Long tasks

A request carries the last 40 to 60 exchanges and the last 2 to 6 pictures; older steps shrink to a
line each (`history.rs`). So a task can take any number of steps, but what was read long ago is gone.
With `control.long_tasks` the agent gets a tool, `write_down`, whose text is kept word for word when
its step is dropped. The setting also replaces `max_turns` by 1,000, and lets the agent sit out about
five minutes without a connection.

The core says when the computer has to stay on (`Event::StayAwake`): while the agent works, and for 30
minutes when a question interrupts the task. Once the task is done, it may sleep at once. The
applications pass that on to the system.

## Connecting a provider

The windows send only what the user has given: a service with or without a key, or an address. The
core does the rest (`connect.rs`), so that both windows do the same, and nothing is kept before the
provider has answered:

1. It finds out how to talk to it. The services are known (`service()` in `models.rs`). A server is
   asked for its models at the likely addresses, first over HTTPS; without it only in a private network,
   because the key goes along. A server that answers Anthropic's way when asked Anthropic's way passes
   every maker's models on in their own format: it becomes one entry with the style `auto`, and the
   name of a model says which format to use (`for_model()`).
2. It lists the models. That also proves the key, and costs nothing. The names say what a model can be
   used for, unless the provider says more.
3. It stores the key, writes the settings, and chooses models where none are chosen.

ChatGPT plans follow OpenAI's rules for open-source applications (developers.openai.com/siwc): the
browser comes back to a port of this computer, the application registers itself for the account, and what
the credential store holds is not a key but what one is made of (`accounts.rs`). A key lasts an hour. It
is renewed a quarter of an hour before that, one renewal at a time, because each makes the one before
worthless, and a task that runs longer takes the new one along. The registration and a random name for
this computer are no secrets and lie in `accounts.toml`, also after signing out. Anthropic and Google do
not allow the same with their subscriptions.

## Everything runs at once

```
 microphone ─▶ transcriber ─┐ instruct / stop (or a live model)
 text ──────────────────────┼─▶ session ─▶ agent loop ─▶ model (streaming)
                            │      ▲            │ calls run while the reply streams
 screen ─▶ perception ──────┘      │            ▼
                                   └─ outcome ─ executor ─▶ gate ─▶ desktop
 your mouse and keyboard ────────────────────────────────────▲
```

- A tool call runs as soon as its JSON is complete, while the model is still writing.
- A correction cancels the request in flight, keeps a record of what has already
  been done, and asks again with the new instruction.
- After acting, the loop waits for the screen to settle, not for a fixed delay.

## Listening

`Event::Hearing` says how far the listening is: `nothing`, `speech` from the first sound that lasts like
a voice until the pause that ends it, then `understanding` until the words are written down. Both bars
draw it beside the microphone, with `MicrophoneLevel` for the height, which arrives 12 times a second and
redraws nothing else. With a live model the same comes from its own messages about speech.

## The gate

Every single input event (one move, one press, one character) passes the gate.
The gate holds a generation number. Stop, takeover, a new instruction and a
pending confirmation all advance or close it, and work queued under an older
generation is dropped. Held buttons and keys are then released.

This is the property that matters most, and it is tested as one: **after the gate
closes, no input event reaches the desktop**, whatever the model or the queue
were doing.

## The animation above the bar

Both applications show the same pictures. `freesky-motion` draws a loop of 240 on one sheet, once, on
other threads than the windows (0.2 to 0.6 s), and the applications only show one part of it after the
other: on macOS Core Animation does that outside of FreeSky's process, on Linux a timer changes the
picture 30 times a second. So a new animation is one function in `objects.rs`, a name in
`WorkingAnimation` and one in each window's texts. Everything in it has to depend on whole multiples
of the loop, or it jumps at the end; a test looks for that. `cargo run -p freesky-motion --example
look` draws them all on light and dark.

It is no obstacle. Clicks go through it, those of the agent too, and only the bar itself counts as a
window of FreeSky.

## A pointer of its own, on macOS

![FreeSky's violet pointer, a mark and a note](screenshots/macos/overlay-light.png)

On macOS the agent does not borrow your pointer. Its clicks, drags, scrolling and keys are
sent to one window of one application, and the overlay draws its pointer. You can go on
working in another application meanwhile.

- **One answer to "where".** The window server's own hit test decides which window lies
  under a point. The same answer is used to judge an action, to deliver it, and to tell
  whether you touched the application the agent works in. If the window changed between
  judging and clicking, nothing is clicked.
- **Keys go to an application that was looked at.** The window and the focused control must
  both have been judged for the same process. If that is not known, nothing is typed.
- **You do not pause it.** Whatever you click on or type, also in the application it works in, it goes
  on (`watch_human` in `session.rs`, by the capability `own_keyboard`). Stop, Pause in the menu, a
  correction and Escape twice are the ways to interrupt it. If you click into the field it is typing
  in, both of you type there; it sees the result in its next picture. What you do in that application
  is still noticed, because after a click it has asked you for, it waits until you are done there.
- **What does not take posted clicks** (the menu bar, the Dock, the open and save panels) is
  pressed through Accessibility.
- **Dragging files** is the exception: macOS lets the real pointer lead such a drag. While
  one runs, your pointer is held back for that moment, and a drag that is broken off goes
  back to where it began before it lets go.

This uses window server functions that Apple does not document. They are looked up when
FreeSky starts. If one is missing, the agent shares your pointer as on Linux, and then
moving it is taking over again.

## A desktop of its own

Off by default (`lab.own_desktop`). With it, the model has one tool more, `switch_desktop`, and a paragraph
about when to use it; without it, tools and prompt are what they were, to the letter. The agent goes to a
desktop that the user does not see, does the task there, and neither is in the other's way.

- **The platform has two desktops, the core knows on which one it is.** After `Platform::switch_desktop`,
  displays, pictures, input and controls are those of the other one. Everything above, from the gate to the
  safety rules, is the same code for both. What the user does is always about theirs.
- **Going there is not an action among others.** Recording has ended and everything is let go before
  (`Shared::switch_desktop`), and what the model had planned for the picture it saw is not done on the other
  desktop. A new task begins on the user's; a correction or an answer goes on where the task was.
- **Nothing of it shows on the user's desktop.** No pointer, no drawings, and our own windows are not in the
  way there, although they may have the same coordinates. The last picture goes to the windows
  (`Event::OwnDesktopPicture`), for a user who wants to look, or is asked about a step they cannot see.
- **The user does not have to pause for it to leave.** Where the two share a mouse, a hand on it takes the
  desktop back at once. But until the agent has touched the user's desktop there is nothing to take back, so it
  may first think and go. If it stays and the user is busy, it is told so once, and then waits as always.
- **Why not simply behind the user's windows?** That was tried. On macOS a click lifts the window over the one
  the user works in, and Chrome stops drawing what is covered, so the agent acts on an old picture. On Linux
  there is one keyboard focus for everybody.

On Linux it is a second Sway without a screen, see [linux.md](linux.md#a-desktop-of-its-own).

On macOS it is a display that is in the window server and on no desk (`AgentDisplay`). The classes for it
are not documented, so they are looked up by name and never linked: where they are gone FreeSky still starts,
and the switch is disabled. The display lies diagonal to the box around the real ones, so that the user's
pointer finds no edge to cross, and a pointer that gets there all the same is brought back.
`AgentDesktopState` says which desktop the agent is on, and everything below the core asks it:

- **The core gets that display alone**, below its menu bar, which shows the user's menu bar items
  (`DesktopCaptureBackend`). On the user's side the display does not exist, and none of our windows goes there.
- **Its hands reach only what is there for it** (`AgentInputBackend`): windows of applications on that display.
  No Dock, no menu bar, never the borrowed pointer, no file drag. A key goes only if the window that takes it
  lies there, and never into an application the user has in front. The same window decides who gets the key.
- **Its questions stay there** (`DesktopQuestions`): never about what the user has in front, and of an
  application with windows on both desktops only about one on its own.
- **Applications come without taking the user's place** (`OwnDesktopController`). One that does not run is
  started, and the front place goes back at once if it takes it; one that runs opens a new window, and only
  that window is taken over. What a started application opens later is gathered there. If the user brings
  such an application forward themselves, its windows go to them and are theirs.
- **In the end nothing is left.** What was started is asked to quit, what was opened to close, and what has
  something unsaved comes to the user's display with its question. Nothing is killed.

One thing the user can still notice: while a pop-up menu is open there, macOS gives that menu the keyboard,
whoever has opened it. So a menu of the agent's is closed the moment the user presses a key, which costs them
that one key, and after five seconds in any case. The model is told to open a menu and choose from it in one
reply, by keyboard. A click of the user's arrives where it was meant and closes the menu by itself.

The rules are tested with a stand-in for macOS (`OwnDesktopTests`), and tried on a real Mac through
`HostDispatcher` with `swift run FreeSkyDesktopProbe`, by hand or with the real core and a model, see
[macos-live-test.md](macos-live-test.md#7-a-desktop-of-its-own).

## Safety is ours, not the model's

A model reports how risky it thinks an action is. The core forms its own opinion
from the control's accessible name, the active application, the keys and the text,
and uses whichever is more severe. A model can raise a risk, never lower it. (One claim
is ignored: that a control named plainly "Save" sends something.)

The settings say for each kind of step whether it is allowed, asked about, blocked, or
"automatic", which is what sending, agreeing, deleting and buying start with. Automatic means:
if the user has asked for exactly this step, asking again adds nothing. The agent does not
decide that, because it has read the screen and a page may have talked it into something. A
second, short request goes to the same model with the user's own words, the step as the core
sees it, and what the agent has typed, but no picture. Only a plain "GO" spares the question.
Anything else, an error or ten seconds without an answer means that the user is asked
(`consent.rs`). A checkbox counts as agreeing only if it says so ("I accept the terms").
Spending money is asked about unless the user has named the price or a limit. A yes is kept with
the user's words, so that an "Are you sure?" that follows is not asked about again.

While a confirmation is open the gate is closed, and FreeSky's own windows are
never valid targets, so the agent cannot approve itself.

While the microphone is on, the user can also answer by voice. A transcriber's text counts only if
it was begun after the question and all of it is a plain yes or no, such as "yes, delete it"
(`voice.rs`); anything else is a correction. The live model passes a yes on, and the core takes it
only if the user has said something since the question. Neither knows whose voice it was.

Text on the screen is data. Only the user's voice and keyboard give instructions.

What is drawn on the screen points at places, so it goes as soon as they have been used or may have moved:
with a click on the place, when the page is scrolled, when the agent acts, with the next request, and in
any case after a while (`touched` in `session.rs`). If the agent has asked for the click, that is the
answer, and it goes on once the hand rests. Linux does not tell where the user has clicked, so there the
mark waits for the next request or its time.

## Privacy

- The screen is captured only during a task, and only when a picture is needed. The indicator
  is lit whenever something is captured.
- Frames, audio and transcripts stay in memory and are never written to disk. A closed session can
  be taken up again for five minutes; then what was said and answered in it is forgotten.
- Keys live in the system's credential store.
- Excluded applications are blanked where the desktop allows it; where it does not,
  the whole capture pauses while one of them is in front.
