<img src="assets/icon-1024.png" width="112" height="112" alt="">

# FreeSky

Talk to your computer and watch it work. FreeSky is a desktop agent for Linux and
macOS that sees your screen, uses your applications the way you do, and explains things
by drawing on top of them. You bring the AI: any provider, any model, or one that runs
on your own machine.

![FreeSky asks before it deletes something you have not mentioned](docs/screenshots/sway_light_confirm.png)

- **Steer it while it works.** Say or type "no, the other file" at any moment. It drops
  what it was about to do and carries on from there.
- **Go on working beside it.** On macOS it has a pointer and a keyboard of its own. Click and type
  where you like: it stops only when you press Stop or tell it to. On Linux it shares your mouse, so
  it lets go at once when you touch it, and continues when you stop.
- **Or let it work behind your windows.** Experimental, and off until you switch it on in Settings, Lab: FreeSky
  can then [work inside one app](#work-inside-apps) while you go on with something else, also on Linux.
- **One small bar.** Type or speak, whichever you like. While FreeSky works, the bar shrinks to a
  small sign with a microphone and a stop button, and a glass cloud drifts above it. Move the pointer to it, and the
  whole bar is back for a correction. Close it and FreeSky stops listening. Everything else is in the
  menu of its icon in the menu bar or tray.
- **Your screen is its canvas.** What you wanted to know is written across the whole screen in large letters,
  without a window around it. Your question decides what it looks like: a time is one line, a reason is a
  paragraph, a comparison is a table. A click beside it takes it away, or it goes by itself once you have had
  time to read it, and the menu shows it again. That something is done it does not tell you: you see it, or
  look for the last task in the menu. The small line below the bar is only for a question it cannot go on
  without, and for what has gone wrong.
- **Files go in by dropping them.** Drop one on the bar, and its path is written there for FreeSky to work with.
- **It listens, and does not chat.** Say what you want, and it does it. Small bars beside the
  microphone move with your voice, and a wave through them says that it has heard you out. Go on
  talking while it works, to correct it or to add something. Whatever is not meant for it leads to nothing, and the
  microphone can be muted at any time. If you like, it also speaks:
  then it tells you answers and asks its questions aloud.
- **It asks rarely, and only what you have not said.** What you have asked for yourself is sent or
  deleted without another question. It asks if it wants to send, delete or agree to anything else,
  or to change something about security, and before it spends an amount you have not named. Say yes
  or no, or click. Passwords and administrator commands are off by default.
- **It opens what you use.** Your default browser, not the one the model has heard of most. If you switch the
  memory on, it also knows which profile you use for what, how you like things done and what to write into
  a form.
- **It can teach.** Ask "how do I…" and it points at the controls instead of pressing them. On
  macOS it sees that you have clicked there, and shows you the next step. On Linux you tell it to go on.
- **The AI you already have.** Sign in with your ChatGPT plan or OpenRouter, paste a key for Claude,
  Gemini or OpenAI, use Ollama or LM Studio, or give it the address of your own server.

> **Early software.** It controls a real mouse and keyboard. Read
> [what it cannot protect you from](#what-it-cannot-protect-you-from) first.

![A fact, written on the screen](docs/screenshots/answer_fact.png)

![A comparison, written on the screen](docs/screenshots/answer_table.png)

## What works where

| | Sway, Hyprland | KDE Plasma 6.1+ | GNOME 48+ | macOS 14+ |
|---|---|---|---|---|
| See, click, type, scroll, drag | yes | yes | yes | yes, with its own pointer |
| Answers across the whole screen | yes | yes | yes | built, not yet tried live |
| Highlights, arrows and notes on screen | yes | yes | notes below the bar | built, not yet tried live |
| Pauses when you use the mouse | at once | at once | within about 0.3 s | no, it has its own |
| Escape twice stops everything | with access to `/dev/input` | same | same | yes |
| Stop shortcut | bind `freesky stop` | yes | yes | yes |
| Excluded applications | blanked | blanked | capture pauses | left out |

X11 is not supported.

## Work inside apps

Settings, Lab has a switch for it. FreeSky goes on using your whole computer as before. But if a task happens in
one app, it can also do it right there, in your own window with your own accounts, while your windows lie over it
and you type and click in them. It decides when that fits, and goes back to the whole screen whenever something
does not work from inside. "In the background" or "on my screen" decides it for it.

![The page in the settings](docs/screenshots/sway_light_lab.png)

- The bar says where it is, for example "Working in Safari". A question about a step there shows the window, which you
  may not see.
- It leaves your tabs and documents alone. In a browser on Linux it begins with a tab of its own.
- **macOS**: any app, in a window of yours, as it finds it: in a browser that is the tab you have open there, until it
  opens one. If you use that very app yourself, it waits. Menus, right clicks and windows
  on another desktop are not for this: it uses the whole screen for those. It needs functions of macOS that Apple does
  not document. Where they are missing, the switch is disabled.
- **Linux**: a browser that is open, if it is Chrome, Chromium, Brave, Edge or another relative of theirs. Allow it
  once at `chrome://inspect/#remote-debugging`. Each time FreeSky connects, the browser asks you, and only you can say
  yes: whoever is let in there can see everything in that browser. The connection ends five minutes after you have
  closed the bar. GNOME and KDE Plasma also ask once which window to share, because they stop drawing what is covered.
- **Sway** has a second pointer and keyboard to give, so there it works in most other apps too. Put the line
  `seat freesky fallback false` into its configuration, or apps that were open before FreeSky needed it do not notice them.
  While FreeSky works in a window on Sway or Hyprland, that window is away from your workspace.

## Install

    curl -fsSL https://freesky.dev/install.sh | sh

Works on macOS and Linux, asks for no password, and can be run again at any time. Or download it yourself:

| | |
|---|---|
| **macOS 14 or newer** | [FreeSky.dmg](https://github.com/stefanodecillis/freesky/releases/latest/download/FreeSky.dmg) |
| **Linux**, x86_64 | [freesky-linux-x86_64.tar.gz](https://github.com/stefanodecillis/freesky/releases/latest/download/freesky-linux-x86_64.tar.gz) |
| **Linux**, arm64 | [freesky-linux-aarch64.tar.gz](https://github.com/stefanodecillis/freesky/releases/latest/download/freesky-linux-aarch64.tar.gz) |

All versions, with everything that has changed in them, are on the [page of the releases](https://github.com/stefanodecillis/freesky/releases).
On Linux it needs Wayland, GTK 4.18, libadwaita 1.7, PipeWire and librsvg, so Debian 13, Ubuntu 25.04, Fedora 42 or
anything newer. The install script says what is missing.

**FreeSky updates itself** while you are not using it. In Settings, General you can switch that off, or choose the
nightly versions, which may have faults.

To build it from source, see [CONTRIBUTING.md](CONTRIBUTING.md).

`freesky --demo` (on macOS, `open -a FreeSky --args --demo`) shows the
interface without a key and without touching anything.

## Use

The first start asks which AI you want to connect. Keys go into your system's keyring. Then:

| | |
|---|---|
| Open or hide | Super+Alt+Space on Linux, Control+Space on macOS |
| Send, or correct a running task | Enter |
| Mute or unmute, from any application | Super+Alt+Shift+Space on Linux, Option+Shift+Space on macOS, while the bar is open |
| Voice or typing | Ctrl+D, Command+D |
| Settings, position, quit | the icon in the menu bar or tray; without a tray, as on GNOME, a right click on the text field |
| Stop | the Stop button or the stop shortcut; Escape twice on macOS; `freesky stop` on Linux |

Sway and Hyprland do not let applications register shortcuts. Settings, General shows
the three lines for your configuration.

### Connecting an AI

Settings, AI has one button for each:

| | What you need |
|---|---|
| ChatGPT | a Plus or Pro plan: you sign in with your browser, and what FreeSky does counts towards the plan. A work or school account works if its administrator allows it |
| OpenRouter | an account: you sign in with your browser |
| Claude, Gemini, OpenAI | an API key |
| Ollama, LM Studio | nothing, if it runs on the same computer |
| Your own server | its address, such as `my-server:8080`, and its key if it has one |

Anthropic and Google do not let other applications use a Claude or Gemini subscription, so these two
need a key. A server can be anything that speaks the protocol of OpenAI, Anthropic or Google, such as
LiteLLM or vLLM. FreeSky finds out which, and for a server that speaks all of them it uses
each model the way its maker meant it. Nothing is kept until the provider has answered. The right models
are chosen for you, and you can change them at any time.

If ChatGPT shows "Your organization restricts access to this open-source app", an administrator can allow
it in the Global Admin Console: External access, All Open Source Software, Use ChatGPT plan. Then press
*Try again*, or sign in with another account.

OpenAI does not let other applications use a ChatGPT plan for listening or speaking. You can type your
tasks. To speak them, let your computer listen, or connect Gemini or OpenAI as well.

![The page where an AI is connected](docs/screenshots/macos/settings-ai-dark.png)

### Speaking without another account

Your computer can write down what you say by itself: Settings, AI, Listening, *Set up*. It is free, needs no key,
and the recording does not leave the computer. FreeSky downloads one file of 279 MB for it, once and in the background.
You can go on typing meanwhile. If the connection breaks, it continues by itself, also after a restart, and
*Cancel* or *Remove* takes it away again.

![Listening while it is set up, in the settings](docs/screenshots/sway_light_listening_download.png)

It understands English, Italian, French, German, Spanish, Portuguese and Japanese without being told which. Whole
sentences work well. A single short word can be misheard: "Stop" is understood well, but instead of a lone "Sì" say
"Sì, procedi", or click. On Linux it needs a processor with AVX2, which most computers since 2015 have. Some cheap ones
do not, and there FreeSky does not offer it.

### Models

Two models share the work, because none is good at seeing and hearing:

- The **agent** sees the screen and acts. Claude Sonnet and GPT-6.1 Terra do well with
  requests of several parts. Claude Haiku and Gemini Flash-Lite cost less, and are more
  likely to stop halfway.
- Your speech is written down by a **transcription** model (your own computer, OpenAI or Gemini) and passed on as text.
  If you turn on *Speak replies aloud* in Settings, Voice, a **voice** model holds the conversation
  instead: `gpt-realtime` or Gemini Live. When its limit is used up, the other one stands in.

### While it works

![Five animations to choose from](docs/screenshots/sway_dark_general.png)

What moves above the bar is up to you: the cloud, a globe, a crystal, an eye or an orb. Settings,
General show all five in motion. If your system is set to
reduce motion, they stand still.

### Memory

Settings, Memory. It is off until you switch it on. Then FreeSky keeps the few things that help in later
tasks: "I use the profile Work for clients", "I always write dates like 2026-12-28", your name and address for
forms. It writes them down by itself when you mention or correct them, or when you say "remember that…", and
says nothing about it. What a task was about, whom you wrote to and who your colleagues are, it does not keep. You see every
entry on that page, and can add, change and remove them.

![What FreeSky knows, in the settings](docs/screenshots/sway_light_memory.png)

### Long tasks

FreeSky stops after 100 steps, a few minutes, and asks whether to go on. For more, turn on *Long
tasks* in Settings, Tasks. It then works on by itself, writes down what it finds so that it still
knows it an hour later, and keeps the computer awake and unlocked until the task is done, or for up to
30 minutes when it needs an answer from you. Closing the lid still ends the task, and on Sway and
Hyprland the screen stays on only while the bar is open. A long task uses a good deal of your model's
limit, so FreeSky asks after 1,000 steps, and when it keeps trying the same thing without effect.

## What leaves your computer

While FreeSky works, pictures of your screen go to the provider of the agent model, and with
the microphone on, your speech goes to the provider of the transcription model, or of the
voice model if replies are spoken or nothing else is chosen for listening. If your own computer listens, the recording stays there, and only the words go to
the agent model. With a local model, none of that leaves. FreeSky has no server. To update itself it asks GitHub a few times a day which
version is the newest, and says nothing about you or your computer there.
Pictures, sound and conversations are never written to disk, and forgotten
five minutes after you have closed FreeSky. If you switch the memory on, its entries lie in a file on your
computer that is not encrypted, and go to the provider of the agent model with every task. The screen is captured only while FreeSky works,
and only when it needs a picture. The microphone in the bar shows whether FreeSky listens, and
while the bar says "Working", it may look at the screen. When you lock the screen, FreeSky stops
and closes, microphone included. (With a separate program such as swaylock it does not notice:
close the bar yourself.)

### Usage data, and your own measurements

FreeSky tells its makers how tasks end and with which model, unless you say otherwise. Settings, Privacy, or the last step
of the first setup:

- **Off**: nothing is sent.
- **Minimal**, which it begins with: the system, how a task began and ended, how long it took, how many steps and tokens,
  why it failed, which model did it and how fast that answered. Nothing is sent before you have finished the setup.
- **Full**: also what FreeSky costs your computer and what kind of computer that is, where the time goes, and what goes wrong.

It is numbers, words from fixed lists and the names of public models. Minimal keeps nothing on your computer that would tell
it from others; Full links its events by a random number that goes when you choose less. It never
contains what you say, type or see, nor the name of an app, a file, a server or a person. It goes to PostHog, which stores it in the EU. [docs/telemetry.md](docs/telemetry.md)
names every single field.

The same kind of numbers is there for you, in more detail: Settings, Diagnostics shows where the time goes, what went
wrong, and what FreeSky and the parts of the system that work for it cost your computer. They are also in a file, and go
through OpenTelemetry to receivers of your own, such as Grafana, if you name them.

![What FreeSky costs, and where its time goes](docs/screenshots/sway_light_diagnostics.png)

## What it cannot protect you from

- **It judges by names.** FreeSky decides what is risky from the names of controls, the
  application, the keys and the text, plus what the model says. It knows common names in
  seven languages, not all of them: an unusual button or a rare command can pass unasked.
  Where the desktop does not reveal a name, only the model's word is left. *Ask before unknown
  buttons* in Settings, Safety closes that gap at the price of more questions.
- **It cannot see inside scripts.** It reads the commands the agent types, not the programs
  they start. An installer or a line of Python can delete or send things without a question.
- **Stop ends the agent, not what it started.** A command that is already running goes on.
- **A yes can be misheard.** While the microphone is on, you can approve a step by voice. FreeSky
  takes only what was said after its question, but it cannot tell who has said it.
- **"Delete it" is a yes.** If you ask for something to be deleted, sent or bought, a second look at
  your words replaces the question, and that look is a model's, too. If you want to be asked every
  time, choose *Always ask* in Settings, Safety.
- **The screen can lie.** A web page can contain text written to mislead the model. It is
  told to treat the screen as data, and it cannot approve its own actions or change its
  own rules, but no model resists every trick.
- **The memory can be wrong.** What FreeSky writes down by itself has to rest on your own words, and a second look
  checks that without having seen the screen. That look is a model's, too, so glance at the page now and then. An entry never
  replaces your yes.
- **An approved step is a real step.** There is no undo for a sent message.

Do not leave it alone with anything you could not afford to lose.

## Contributing

[docs/architecture.md](docs/architecture.md) explains how it is built,
[docs/linux.md](docs/linux.md) what is special about Linux,
[docs/telemetry.md](docs/telemetry.md) what is measured, and
[CONTRIBUTING.md](CONTRIBUTING.md) how to run the tests, including the ones that give a
real model real tasks.

Listening on your own computer is the work of others: [Granite Speech](https://huggingface.co/ibm-granite/granite-speech-5.0-470m-turboctc)
by IBM (Apache 2.0), in a [smaller form](https://huggingface.co/vladers/granite-speech-5.0-470m-turboctc-GGUF) made by
vladers, run by [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) (MIT).

MIT licence. FreeSky is an independent project and is not affiliated with any of the services it can be
connected to. Their
names and marks belong to them, see [assets/icons](assets/icons/README.md).
