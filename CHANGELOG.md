# What is new

For people who use FreeSky. Every commit is on the page of its release. How a version is made: `docs/releasing.md`.

## Next

- **Claude with your own key finishes long tasks.** With the newest models a task ended with an error after about seven
  steps, when FreeSky let go of the first pictures of the screen.
- **Long tasks with Claude cost less.** Every few steps FreeSky lets go of old pictures of the screen. Claude then no
  longer has to read the whole task anew, only the last steps.
- **Fewer questions about what you have asked for, above all with Claude Haiku.** Before FreeSky asks you about a step, a
  second look at your words finds out whether you have said it already. That look now gives its reason before it decides,
  and words on a page that pretend to be yours no longer count as such.
- **Less waiting for pages and apps.** When FreeSky waits for something slow, it goes on as soon as that is there, and no
  longer waits for all of the time it has guessed. If you ask it to wait for a certain time, it still does.

## 0.1.2

- **The bar is small again while FreeSky works.** A stray space in its text field could keep it wide and blank, without
  "Working".
- **macOS: Quit always means quit.** FreeSky no longer opens again when you quit it right after it has put off a restart
  for an update.
- Linux: when FreeSky has shown you where to click, it asks you to say when you are done. Until now it could wait for a
  click that it cannot notice there.
- Linux: FreeSky also starts from a folder with `%` and `=` in its name, and on KDE with `=` alone. "Open FreeSky at login"
  now works with quotes in the name, too.

## 0.1.1

- **A new cloud above the bar while FreeSky works:** frosted glass with the sky of the icon in it, as on freesky.dev.
- **Screen Recording can be allowed even if macOS does not list FreeSky.** Its icon now stands beside System Settings, to
  drag into the list, with a way back once it is allowed.
- FreeSky comes back by itself, to where you were in the setup, when macOS makes it quit after a permission was given.
- System Settings no longer opens on top of the question that macOS asks.
- **The setup ends with "Everything is set up" and one button, Start**, which opens FreeSky. If something is still
  missing, it says what, and leads there.
- **What was taken away by mistake comes back**: an entry of the memory, or an app that FreeSky never sees. With Undo on
  Linux, and with Command Z on macOS.
- Rows and buttons light up as a whole under the pointer, and on Linux they show that they are pressed.
- Buttons, switches and menus beside a setting with an explanation are halfway up.
- What is wrong is said in the same way everywhere, with a sign and in words that can be read. Fields keep their names
  once something is written in them.
- While FreeSky works, the locked settings have a Stop button. With the microphone off, the bar no longer says "Talk".
- macOS: what you have written into Instructions or Memory is kept if you close the settings at once.
- macOS: recording a shortcut ends when you go elsewhere or a task begins. Until then none of FreeSky's shortcuts worked,
  not even the one that stops it. Keys that another shortcut has are refused.
- macOS: the number of steps can be typed, and a key can be looked at before it is used.
- Linux: the voice is chosen from a list, long entries of the memory are shown as a whole, and the settings have
  FreeSky's own signs. The lines for Sway and Hyprland are shown only there.

## 0.1.0

The first version for everybody.

- **Tell it what you want, by voice or by typing.** FreeSky sees your screen and uses your applications the way you do.
- **Correct it while it works.** Say "no, the other file", and it carries on from there.
- **On macOS it has a pointer of its own**, so you can go on working beside it. On Linux it lets go as soon as you touch
  the mouse.
- **Answers are written across the whole screen**, in the form your question asks for: a line, a paragraph, a table.
- **It asks before it does what you have not asked for**: sending, deleting, agreeing, buying.
- **The AI you already have:** a ChatGPT plan, OpenRouter, a key for Claude, Gemini or OpenAI, Ollama, LM Studio, or your
  own server.
- **It can listen without any account**, on your own computer.
- **It updates itself** while you are not using it.
