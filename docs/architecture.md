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
| `freesky-speech` | Writes down speech on the computer itself, and downloads what that needs | api |
| `freesky-motion` | Draws the animations for a working agent | api |
| `freesky-telemetry` | Measures, and passes on what the user allows | api |
| `freesky-update` | Finds, checks and lays ready a new version on Linux, and watches its first start | api |
| `freesky-linux` | Capture, input, accessibility, shortcuts, audio, key storage | api |
| `freesky-gtk` | The Linux application, `freesky` | all of the above |
| `freesky-ffi` | C interface for the Swift application | api, core, providers, speech, motion, telemetry |
| `macos/` | The macOS application: AppKit, SwiftUI and the macOS platform layer | ffi |

Core, providers, platforms, speech, telemetry and update never depend on each other. If two of them need to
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

When the agent waits for something slow, the time it names is the most it can take. The wait ends before that
once the screen says that it is there (`ready` in `perception.rs`):

- **Something has come.** A tenth of a display is not what the model saw there. An empty page is nothing, and neither
  are the menu bar and FreeSky's own windows with what moves above them. That the screen stands still says nothing by
  itself: it did so when the model chose to wait.
- **Nothing has moved there for 1.5 seconds.** Many pages draw a first version, stand still for a second, and only then
  change nearly everywhere. Something small counts only if it goes on, such as a loading sign or a text that is being
  written, and not a caret, a clock or a button that changes.
- **Otherwise all of it passes**, as with a film, a page that always moves, or a change of a few words.

The model is not told that a
wait can end sooner: it would name longer times, and those pass where nothing can end them.

If the time itself is meant, because the user has asked for it, the model says so (`exact`). Then, and with waits too
short to gain anything, nothing is recorded.

## Long tasks

A request carries the last 40 to 60 exchanges and the last 2 to 6 pictures; older steps shrink to a
line each (`history.rs`). So a task can take any number of steps, but what was read long ago is gone.
With `control.long_tasks` the agent gets a tool, `write_down`, whose text is kept word for word when
its step is dropped. The setting also replaces `max_turns` by 1,000, and lets the agent sit out about
five minutes without a connection.

Old pictures leave several at a time, because a provider's prompt cache ends where a request first differs from
the one before. Claude has to be told what to cache, with at most four marks: on the system prompt, which covers
the tools, where the last pictures left, before the oldest one that is kept, and at the end
(`ModelRequest::steady`, `anthropic.rs`). So when pictures leave, only what came after the last time is paid for
as new. The other providers choose by themselves what to cache, and with them it is everything after the system
prompt.

Claude also refuses a request with thinking in it that came after something else than what stands before it now.
So thinking goes back only while nothing before it has changed: no picture has left, and the system prompt and the
tools are the same. Each reply keeps a fingerprint of what it followed (`anthropic.rs`).

The core says when the computer has to stay on (`Event::StayAwake`): while the agent works, and for 30
minutes when a question interrupts the task. Once the task is done, it may sleep at once. The
applications pass that on to the system.

## What it knows about the user

![The page of the settings about the memory](screenshots/macos/settings-memory-light.png)

The default browser is the system's to know. The core asks for it at the start of each run
(`Platform::default_browser`) and tells the model, whether there is a memory or not. Left to itself, a model
opens the browser it has read most about. Whatever that browser is called, `safety.rs` counts it as one.

Everything else that lasts, such as which profile is for what, or the user's name for forms, is the memory
(`memory.enabled`, off by default). Up to 40 entries of 300 characters lie in `memory.toml`, and go into the
system prompt of every run, all of them: so few need no search. The user sees, adds, changes and removes
them on a page of the settings (`SaveMemory`, `RemoveMemory`, `ResetMemory`; `Event::Memory` always brings
the whole list, and the reason if a change was refused).

The agent may add to it with `remember` and take away with `forget`, but it only proposes. It has read the
screen, and a page that gets a line in there would steer every task from then on. Small models also find
nearly everything worth keeping. So, as with approvals, a second short request decides (`memory.rs`):

- It sees what the user has said and what FreeSky has asked them, the entries, and the proposal. Not the
  screen, nor the agent's reports, nor the reasons for a step they have approved, nor how a voice model puts
  their request, because a page can shape all of those.
- It keeps what the user has said or corrected, is about them or this computer, and still holds in months.
  Tasks, messages and other people are dropped, unless the user has asked in so many words to remember them.
- Its answer is `KEEP`, `REPLACE` with the number of the entry that is corrected, or `DROP`. Anything else, an
  error and twenty seconds of silence are a no.

The proposal itself can try to talk to that model. So some rules need none: addresses, links and
numbers of six digits or more must stand in the user's own words, and what looks like the number of a card, a
key or a PIN is never kept. After three refusals in a run the agent is not heard again. A full memory refuses;
nothing is pushed out unseen.

What is kept never counts as the user's word: the check that spares a question (`consent.rs`) does not get
it, so an entry cannot approve a step. What the agent keeps counts from the next run on: then the
beginning of all requests of a run is the same, which providers charge less for. What the user changes while
they are asked about a step counts from the next request on.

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

When OpenAI refuses a sign-in, for example because an organization does not allow it, the browser shows that
and does not come back. FreeSky cannot know, so the user can begin again while it waits; the core gives the
attempt before up.

A plan is for the Responses API only; OpenAI's page on the preview's limits leaves sound out. Tried on
2026-12-30 with FreeSky's own sign-in: tasks work. `/audio/transcriptions` answers 401, what
ChatGPT itself uses for dictation `third_party_not_allowed`. The Realtime API opens a session, but every
reply and every transcription in it fails, so that an open session proves nothing.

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
- After acting, the loop waits for the screen to settle, not for a fixed delay. What takes longer than that is for the
  model to wait for.

## Listening

`Event::Hearing` says how far the listening is: `nothing`, `speech` from the first sound that lasts like
a voice until the pause that ends it, then `understanding` until the words are written down. Both bars
draw it beside the microphone, with `MicrophoneLevel` for the height, which arrives 12 times a second and
redraws nothing else. With a live model the same comes from its own messages about speech.

## Listening on the computer itself

`config.transcriber` can be `ModelRef::on_device()`. That is no provider: it has no address and no key, and it is in no
list of them. `freesky-speech` does the work behind the trait `OnDeviceSpeech` (`speech.rs` in the api).

**The recognition** is IBM's Granite Speech 5.0 with 470 million parameters, cut to 279 MB, run by transcribe.cpp on the
processor, the same on Linux and macOS. Compared on 30 December 2026, each with the smallest file that is any good:

| Model | Download | Wrong words, English and Italian requests by phone | Of 14 people each saying "stop", "yes", "no" | Noises that became words |
|---|---|---|---|---|
| Granite Speech 5.0 | 279 MB | 6 %, 11 % | 42 of 42 right | 3 of 55 |
| Parakeet v3 | 485 MB | 10 %, 10 % | 29 of 42 ("Стоп") | 13 of 55 |
| Whisper small | 194 MB | 11 %, 20 % | not tried | 12 of 26 ("Thank you for watching.") |
| Cohere Transcribe 2 Nano | 335 MB | 10 %, 6 % | not tried | 4 of 44, and a sentence from silence |

These are small samples (10 and 12 requests, noises from ESC-50). What decided is the last column: here a sentence can
start a task. Granite answers noise with a mark of its own, and what is left of laughter and snoring, `words.rs` drops.
Of 40 short sentences by Italians it wrote 37 without a mistake. A lone word is its weak side: "Sì" becomes "See" or "し".
Neither counts as a yes, because that would approve a step. Larger files of the same model were no better in Italian.

A sentence takes 0.1 to 0.4 s on an M1 and 0.4 to 0.8 s on a desktop processor of 2018, with four threads. The file is
mapped, so that the system can take the memory back; it is let go of with the conversation. Metal would be quicker, but
compiles for eight seconds at its first start. Apple's own recognition needs macOS 26, or a second permission, and in both
cases to be told the language.

**The download** (`install.rs`) begins when the user chooses it, or at the start if it is not complete, and at no other
time. One task owns the folder and takes one order at a time. A part goes on where it was; its hash tells whether it is
the right file, and only then does it get its name. A lost connection, a busy server and the page with which a hotel greets its guests are
waited for, longer each time. Only what the user can do something about is a failure. Giving it up or choosing
something else removes the part, so nothing unseen stays on the disk; a complete file stays until it is removed. Giving
it up also brings back whoever listened before, as long as FreeSky has not been closed since.

**Until it is ready, nobody listens.** The microphone stays off, and no provider hears the user instead, because the recording
would leave the computer. `OnDeviceNeeded` tells the windows that somebody has wanted to speak; only then does the bar say how
far it is. It does not turn the microphone on when it is done: minutes may have passed.

## The gate

Every single input event (one move, one press, one character) passes the gate.
The gate holds a generation number. Stop, takeover, a new instruction and a
pending confirmation all advance or close it, and work queued under an older
generation is dropped. Held buttons and keys are then released.

This is the property that matters most, and it is tested as one: **after the gate
closes, no input event reaches the desktop**, whatever the model or the queue
were doing.

## Answers on the screen

The agent decides with `finish` what an answer looks like, in a little Markdown; `tools.rs` tells it which form
fits which question. Both applications read it alike (`answer.rs`, `DesktopText.swift`): a fact, a title,
points, text, a table, code, or something beside the matter. The largest letters that fit are taken.

The whole screen darkens evenly, so there is no box to look at. On macOS it is blurred as well. The bar stays bright
and in reach: on macOS it lies above; on Linux, where nothing decides which of two layer surfaces is above, the
canvas leaves out its shape. A click beside the text closes it, but not in the first 0.6 s, when the user was about
to click something else. It never takes the keyboard by itself; F6 in the bar gives it the keyboard. If something is
pointed out on the screen as well, only the text has a background, and everything else stays bright and can be
clicked. The last answer cannot be shown again while the agent works: it would lie over what the agent has to click.

GNOME has no layer surfaces. There the canvas is a maximised window over the bar, which GNOME has put in
the middle of the screen, where it would cover the text. Escape or a click beside the text brings the bar back.

## The animation above the bar

Both applications show the same pictures. `freesky-motion` draws a loop of 240 on one sheet, once, on
other threads than the windows (0.2 to 0.6 s), and the applications only show one part of it after the
other: on macOS Core Animation does that outside of FreeSky's process, on Linux a timer changes the
picture 30 times a second. So a new animation is one function in `objects.rs`, a name in
`WorkingAnimation` and one in each window's texts. Everything in it has to depend on whole multiples
of the loop, or it jumps at the end; a test looks for that. `cargo run -p freesky-motion --example
look` draws them all on light and dark.

The cloud has a file of its own, `cloud.rs`. It is not made of shapes: for every pixel it is worked out how deep
it lies in seven balls that melt into each other, and its colour follows from that. The website draws the same
cloud on the graphics card, only with a larger pointer, so a change to one belongs into the other.
Its rim is slightly transparent and takes on the colour of what lies behind it.

An animation stands in front of the bar and 12 of its 64 points reach over the bar's upper edge, the empty edge of
the picture included (`overlap` in `WorkingWindow.swift`, `DROP` in `panel.rs`). A test looks that each of
them always touches the bar and never covers the word in it.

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
- **A right click may need a second way.** Some applications, Telegram among them, ask where the real
  pointer is and not where the click was, so nothing opens for the agent. If no window has come up
  300 ms after the click (in measurements a menu took 19 to 89 ms), Accessibility asks the
  application for the menu. Never in a web page: that hears every click, and the menu it draws
  itself opens no window (`openMenuIfNoneCame` in `AgentInputBackend.swift`).
- **Such a menu lets clicks through** to what lies below as long as the real pointer is not over it.
  `VeiledMenu` finds its entries through Accessibility, for the safety rules as well as for the
  click, which presses the entry. If that fails, or it is not clear in time what lies there,
  nothing is clicked.
- **Escape closes a menu of the Dock** only when it is sent to the helper that draws the menu.
- **Dragging files** is the exception: macOS lets the real pointer lead such a drag. While
  one runs, your pointer is held back for that moment, and a drag that is broken off goes
  back to where it began before it lets go.

This uses window server functions that Apple does not document. They are looked up when
FreeSky starts. If one is missing, the agent shares your pointer as on Linux, and then
moving it is taking over again.

## Working inside one application

Off by default (`lab.inside_apps`). With it, the model has two tools more, `work_inside` and `whole_screen`, and a
paragraph about when to use them; without it, tools and prompt are what they were, to the letter. Inside an
application the agent sees only that window, and its clicks and keys reach only it, whatever lies over it. The whole
screen stays within reach at any time.

- **The platform has two places, the core knows in which one it is.** After `Platform::work_inside`, displays,
  pictures, input and controls are those of one window. Everything above, from the gate to the safety rules, is the
  same code for both. What the user does is always about the whole computer.
- **Going there is not an action among others.** Recording has ended and everything is let go before
  (`Shared::work_inside`), and what the model had planned for the picture it saw is not done in the other place. A new
  task begins on the whole screen; a correction or an answer goes on where the task was.
- **If it goes wrong, the whole screen is there.** No way in, a window that is closed, a step that does not work from
  inside: the model hears why and goes on outside. The user hears nothing of it.
- **Somebody may have to agree first**, in the browser or in the system's own dialog. The bar then says that it waits
  (`Event::Inside`), and a stop does not wait for them. What was agreed to is kept until the session is forgotten
  (`Platform::forget_apps`).
- **The user does not have to pause for it to go in.** Where the two share a mouse, a hand on it takes the desktop back
  at once. But until the agent has touched the whole screen there is nothing to take back, so it may first think and
  go. If it stays outside and the user is busy, it is told so once, and then waits as always.
- **What the picture cannot show is said in words** (`Platform::app_notes`): the address of a page, other tabs, the
  entries of an open list, a question the page asks.

How it is done on Linux is in [linux.md](linux.md#inside-one-application).

On macOS the agent works inside one application, in a window of the user's own, behind whatever they have in
front (`lab.inside_apps`, the requests `work_inside` and `leave_app`). `AgentPlace` says where the agent is, on
the whole screen or in which window, and capture, input and Accessibility all ask it. On the whole screen every
one of them is the code it was.

- **Going inside changes nothing of the user's** (`InsideController`). The application is found as `open_app`
  finds it. If it runs, its key window is taken; no window is closed, moved, resized or raised. If it has none
  on this desktop, or only minimised ones, its Command+N menu item is pressed through Accessibility, and where
  that opens nothing the model is told so and sent to the whole screen. If it does not run it is started in
  the background, and the front place goes back to who had it in the moment macOS says that it has taken it.
  FreeSky itself, the processes in which macOS asks for a password or a permission, and the applications the
  user has excluded are refused before anything is started.
- **The core gets one display, and it is that window** (`PlaceCaptureBackend`, `SystemWindowCapture`): a stream
  of the windows of that application alone, cut to the window, with its sheets, whatever lies over it. A
  covered Chrome goes on drawing while its window is in such a stream. If the agent's own step gives the
  application another key window, picture and clicks follow there; a window the user chooses there is theirs.
- **Points are counted from the window's corner** (`AgentPlace.pictured`), as the core was last told where it
  is. A window that was moved since is hit in the same place, and a picture of another window says nothing
  about this one. The controls the core is told of are moved back to where its picture has them.
- **Clicks go to the window by its number, keys to the process** (`InsideInputBackend`, `SystemInside`). The
  application is told that it is active with that window, without the two records that would make the window
  key in the window server: those are what lifts a window over the user's. Then a move, a press and release
  far outside every window, which wakes a browser's page, and the click. The user's pointer is not used and
  nothing comes forward. Keys are sent only while the window the agent works in is the one that takes the
  application's keys, and not at all if the application does not say which one does.
- **No menu is ever opened there.** An open menu has the keyboard of the whole Mac. A pop-up list that is
  clicked is given the keyboard instead, the letters typed next choose from it, and the Enter after them is
  kept back. A right click, a menu button, the menu bar and a place beside the window are answered with
  `FREESKY_INPUT_NOT_FROM_INSIDE`: the model hears why, and uses a shortcut, another control or the whole screen.
- **The user comes first in their own application.** If they have this very application in front and have
  touched mouse or keyboard within two seconds, nothing is sent and the core is answered that it is not there
  (`FREESKY_INPUT_NOT_THERE`), as when the window is gone. An application that comes forward by itself gives
  the front place back; one that the user brings forward stays (`userHasJustChosen`: a mouse press, or
  Command held).

What it cannot do: a window on another desktop or a minimised one, drags of files, anything in a menu, and
the panels in which a file is opened or saved: macOS draws those in a process of its own, and what is sent to
the application does not arrive in them, without any error. The model notices that nothing has changed and
saves on the whole screen. Nobody
has to agree first on macOS, so it never waits for that, and there are no notes in words (`app_notes`,
`forget_apps` are not asked of the host): the picture and the controls are all it has. It does not open a tab
of its own in a browser either: it finds the window as the user left it. The two
window server functions for it are not documented, so they are looked up by name: where they are missing, the
switch is disabled and FreeSky is what it was.

The rules are tested with a stand-in for macOS (`InsideAppTests`), each broken on purpose once, and tried on a
real Mac through `HostDispatcher` with `swift run FreeSkyDesktopProbe`, see
[macos-live-test.md](macos-live-test.md#8-work-inside-apps).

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
sees it, and what the agent has typed, but no picture. What a page can shape, such as the title
of the window, the name of the control, and what the agent says about the step or about its last task, is
marked as somebody else's words and cannot pass for the user's. The model first gives its reason in
a sentence that quotes the user, and then its answer. Only a last line that is "Answer: GO" spares
the question. Anything else, an answer that was cut off, an error or twenty seconds without one means
that the user is asked (`consent.rs`). How often it is wrong, and in which direction, can be measured with
steps whose answers are known (`freesky-app/tests/consent.rs`). A checkbox counts as agreeing only if it says so
("I accept the terms"). Spending money is asked about unless the user has named the price or a limit. A yes is kept with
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
mark waits for the next request or its time. The capability `notices_clicks` says which of the two it is, and
the instructions to the model follow it: without it, the agent asks the user to say when they are done.

## New versions of itself, on macOS

[Sparkle](https://sparkle-project.org) looks, downloads and installs. When it does so is FreeSky's own decision, and
what there is to see is in its own settings and menu.

- **When** is in `UpdateRules`, plain functions with tests: a minute after the start and then every six hours, or after an
  hour while the network is away. What was found is downloaded at once. FreeSky restarts for it only if nobody has used it
  for five minutes: no task running, paused or asking, no question open, the bar and the menu closed and nothing typed, no
  window of FreeSky open, no connecting, no download for listening. `AppUse` holds all of that, and is asked once more
  when the application is about to end. Nor does it restart while a second FreeSky runs. If the user quits before, the new
  version is put in place then.
- **What is ready can be let go.** Sparkle keeps it until the end of the application, and its installer waits outside for
  that end. It takes orders from one round of Sparkle at a time. So `SparkleEngine.letGo` ends the round, by saying that
  FreeSky may not restart now, and the next one finds the installer and sends it away. That happens when
  the user leaves the nightly versions while one of them is ready, and when somebody comes at the last moment before a
  restart: the installer has its orders by then and would start FreeSky again after any later end. The version is got once
  more after that.
- **Quit stays quit.** The installer hears only at the next round, a second later, that it is not wanted any more. Whoever
  quits before that would get FreeSky back. So its end waits for the installer to go (`holdsEnd`), one to three seconds
  and five at most, with the icon and all windows gone at once. *Quit* in the menu also calls off a restart that has just
  begun unasked. One that the user has asked for is left alone.
- **Whoever does not want to wait** sees a dot on the icon in the menu bar as soon as a new version is ready, and has
  "Restart to Update" at the top of its menu. That restarts at once. Only a task is not ended without a question, and it
  goes on until the answer.

  ![The icon as usual, with a new version ready, and with its menu open](screenshots/macos/menu-bar-update.png)
- **After such a restart nothing opens**, neither the bar nor the microphone, whatever the settings say. Whoever starts
  FreeSky again after an update cannot tell it why, so it leaves itself a note before (`UpdateMemory`). The note counts
  once, for five minutes, and only for another build than the one that has written it: if the last step failed, the user
  opens the old one by hand and wants to see it.
- **No password, ever.** `SparkleEngine` uses only the way that Sparkle has for updates nobody watches. That one never
  asks, and what Sparkle would like to ask about is refused. Before that `UpdatePlace` tries whether FreeSky can be replaced
  where it is. If not, because it runs from its disk image or belongs to another user, the settings say so, and nothing
  is looked for. Opened from the disk image or from Downloads, it offers to move to the Applications folder until the
  user has said no, and after that in the settings (`MoveOffer`). A FreeSky that runs from there is quit first: it would go
  on from the Trash.
- **Only what FreeSky's makers have signed.** The list of versions and the archive both carry an ed25519 signature, and
  the public key is in `Info.plist`. The list has to be the one of this very application, and there is no time after which
  FreeSky would do without a signature. A stable and a nightly list are at GitHub (`UpdateChannel.feed`). A nightly version
  says in the signed list that it is one, so the nightly list in the place of the stable one brings nothing to those who
  have not asked for it. What is newer is decided by `CFBundleVersion`, the time of the build, so changing from nightly to
  stable waits for the next stable one. The settings say so, with a link to the last stable one.
- **A failure is told by what the user can do about it**: wait for the network, make room, or download FreeSky again. An
  answer without any signature is the login page of some network and counts as no answer. A wrong signature is said.
- **Nothing is told.** The request says "FreeSky" and nothing else: no version, no profile of the computer.
- **A build of your own never looks.** It has to be signed with a Developer ID, whose it is does not matter
  (`BuildSignature`). Otherwise a new version would take the work of whoever has built it away from them.

macOS ties permissions and the entries in the keychain to the bundle id and the team in the signature, not to the build.
So an update keeps them, as long as both stay the same.

`scripts/try-macos-update.sh` does a real update on a Mac, from one build to the next, in three minutes and without
anybody: with a name, keys, settings and a list of its own. It also tries a login page, a list and an archive that
somebody has changed, a nightly version for those who want none or no longer, a version that Sparkle would ask about, and
somebody who comes at the last moment, also if they quit right after that. It watches that no window comes, that nothing
takes the keyboard, and that the microphone stays off.

## Asking for permissions, on macOS

For Accessibility, `tccd` writes the application that asks into the list in System Settings. For Screen Recording it only
gives the path to `universalAccessAuthWarn`, which asks the user and writes the entry. After FreeSky had got another
bundle id, the log of a Mac showed that process still writing the old one, and System Settings shows no entry whose
application it cannot find. It had been running since before the change, so it seems to remember what it once read at a
path. FreeSky was missing in the list, and asking again leads to the same process.

So the user can do without it. `PermissionGuideController` puts a small window beside System Settings, with the icon of
FreeSky to drag into the list. System Settings then reads the bundle itself. The window needs no permission: the place of
another window is public, only its title is not. It never becomes active, because System Settings has to stay in front, and
it is there only while that is so.

macOS asks once, and its question leads to System Settings by itself. So FreeSky opens them only if no question has come
after a second and a half (`isAsking`). A click never does nothing.

After Screen Recording was given, System Settings offers to quit the application, and does not always start it again: once
FreeSky had been put on the list by hand, it only quit. So FreeSky sees to it itself. An Apple event tells who sent it, and
if that was the page for the permissions, FreeSky leaves a small process behind that waits for its end and opens it
(`Reopening`). Any other way to quit is left alone.

## What is measured

[telemetry.md](telemetry.md) lists everything, for people who want to know what leaves. How it is built:

- **The core measures, `freesky-telemetry` decides.** The core calls `Telemetry::record` with a `Measure` where something
  happens; most of them come out of the events the windows get anyway (`Measure::of`). It neither knows the settings
  nor waits.
- **A `Measure` has no room for text**, and neither has what is sent: `Value` takes only `&'static str`, so a name
  from the screen or an error from a server does not compile. That is why the types are the filter, and there is no
  other. A server of the user's own is reduced to "own_server", and a model on it to its line and version (`Model::of`).
- **The one exception is `ModelName`**, because a list of models would be out of date on the day a new one comes. Only
  `ModelName::of` makes one, for the big public services, and not of what somebody has named themselves there. The
  tally drops it unless the service has answered under it: what stands in the settings may be a slip, even a key.
- **Two ways out that do not know each other.** `usage.rs` is for FreeSky's makers. Every property names the level it
  needs, and an event is cut to the level when it is recorded and again when it is sent. `export.rs` is the user's: the
  JSON of OpenTelemetry, to a file and to receivers. Each signal has a lane of its own, so none waits for another.
- **The page in the settings is told, not asked.** While it is open (`WatchDiagnostics`), the core asks for a report every
  two seconds and passes it on (`Event::Diagnostics`). `diagnostics.rs` keeps the last hour for it, in memory only.
- **Who sends is decided by the application**, not by the crate: only one that says which version it is
  (`Options::version`) sends usage data. The tests, the tools and debug builds do not, and on macOS no build without a
  Developer ID (`AppVersion.told`).
- **Resources are read when the state changes, and once a minute.** What was used since belongs to the state that has
  just ended (`Monitor`). About the window server and the others, macOS answers only `ps`, so they are asked for every
  five seconds at most. If neither the file, nor a receiver, nor Full wants it, nothing is read at all.
- **Damaged settings mean Off** (`Store::open`): the user may have said so in them.

## Privacy

- The screen is captured only during a task, and only when a picture is needed. The indicator
  is lit whenever something is captured.
- If the computer itself listens, audio does not leave the process.
- Frames, audio and transcripts are never written to disk. A closed session can
  be taken up again for five minutes; then what was said and answered in it is forgotten. If the user has
  switched the memory on, single facts they have mentioned are kept in a file only they can read, and go to the
  provider of the agent model with every task.
- Keys live in the system's credential store.
- Excluded applications are blanked where the desktop allows it; where it does not,
  the whole capture pauses while one of them is in front.
