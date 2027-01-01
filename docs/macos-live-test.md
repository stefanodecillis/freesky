# First live test on macOS

Typed tasks in TextEdit, Calculator, Finder and Chrome have been run on one real Mac. This
list is for your own Mac and your own hands. Go in this order: the first steps check that
you can always stop it.
About 30 minutes. Close anything private first, and keep a scratch note open to use.

Build it, if it is not there yet: `./macos/build-app.sh`. The result is
`macos/.build/FreeSky.app`. Without a certificate each build is signed anew, so after a
rebuild macOS may ask for the permissions again: remove FreeSky from the lists in System
Settings, then add it. With `CODESIGN_IDENTITY="Your certificate"` the permissions stay.

## 1. Start and set up

| Do | Expect |
|---|---|
| Open `FreeSky.app` | A menu bar icon and the setup window. No Dock icon. |
| Connect an AI: sign in, paste a key, or give the address of a server | It checks, closes by itself, and a model is chosen |
| **Allow** Screen Recording | macOS asks, and System Settings does not cover the question. If macOS does not ask, System Settings opens within two seconds |
| Go to System Settings, move its window, and go to another application and back | A small window with the icon of FreeSky stands below or beside it, goes along, and is there only while System Settings is in front |
| Remove FreeSky from the list with the minus button, and drag the icon into the first list | FreeSky is in the list and switched on. macOS offers to quit it, or to do so later |
| Choose **Later**, look at the small window, and press **Back to FreeSky** | It says that Screen Recording is allowed, and the setup is in front again |
| Do it once more, and let macOS quit FreeSky | It is back within two seconds, with the setup in front and Screen Recording allowed. There is one icon in the menu bar |
| Quit FreeSky from the menu bar | It stays away. Open it again |
| **Allow** Accessibility | The same. Both turn to "Allowed" within a second, without a restart |
| Go back and on, and look at the last page | "Everything is set up", with three things to ask for that are only to read. Without an AI or a permission it says "Almost set up", names what is missing, and has a button that leads there |
| Press **Start** | The setup closes, and the bar at the top says "Ask FreeSky" |
| In Settings, General, click on a shortcut, then on another application. Press the shortcut that opens FreeSky | It works: nobody waits for keys any more |
| In Settings, Privacy, remove an app from those FreeSky never sees, and press Command Z | It is back |

## 2. Can you stop it? Do this before anything else

Do not restart FreeSky first: these controls have to work right after the permission.
Ask: *In Notes, make a new note and write five long sentences about the weather.*

| Do | Expect |
|---|---|
| Move the mouse, or click and type in another application, while it types | It goes on with its own violet pointer. Your pointer stays yours, and what you type stays in your application. |
| Look at the bar while it works | It has moved down a little, says only "Working" beside a microphone and a stop button, and the animation moves above it without a jerk |
| Click into the window it is typing in, beside the text, and on the desktop | It goes on, and the bar never offers to resume |
| Press Stop in the small bar | It stops at once, and the animation goes |
| Ask again, and choose Pause in the menu of the menu bar icon | It waits until you press Resume, however long that takes |
| Resume | It continues |
| Press Escape twice within a second | It ends, and the small bar is the whole bar again. |
| Ask it to drag a file, and press Escape twice during the drag | The file is still where it was, and no mouse button is left held down |

**If any of these fails, stop here** and tell me what you saw. Quit FreeSky from the menu bar.

## 3. Everyday use

| Do | Expect |
|---|---|
| After a stop, ask: *Open Calculator* | It starts again by itself |
| While a task runs, type half a sentence, press Stop, hide the panel, open it with Control+Space | Your half sentence is still there |
| Move the pointer to the small bar while it works, click, and type *no, use the other note* | The whole bar is there while the pointer is. It changes course, and your keys go back to your application once it is sent |
| Settings, General: choose another animation, also during a task | All five move there. The new one is above the bar at once |
| In a browser with its tabs to be seen, ask it to open a page that loads slowly and to tell you something from it | While the sign in the tab turns it says "Wait". About a second after the page is there it goes on, whatever the page still had to load before. Settings, Diagnostics shows how long it has waited |
| The same in Safari, which has no such sign | It goes on about two seconds after the page is there |
| Ask: *Open Calculator, wait ten seconds, then close it* | It waits for all of the ten seconds, and the recording sign of macOS is off meanwhile |
| Ask: *Show me where the search field in Finder is* | It points at it and does not click. |
| Click what it points at | The mark goes at once, and it goes on with the next step if there is one |
| Ask again, and scroll instead | The mark goes, because it would point at the wrong place |
| Ask *What time is it in Tokyo?*, then *Why is the sky blue?*, then *Compare the three newest MacBooks* | One large line, then a paragraph or two, then a table. The whole screen darkens, without a box around the text; the bar, the menu bar and the Dock stay bright |
| Click on the text, then beside it | The first click does nothing but let you select. The second closes the answer and reaches nothing behind it |
| Click the menu bar icon | "Show Last Answer" and "Copy Last Answer", "Last task: …", and the shortcuts beside their entries |
| Click the bar with the right button | The same menu |
| Close the bar while nothing runs | The recording sign of macOS goes away |

## 4. Asking first

Make a scratch file in Finder and ask FreeSky to delete it.

| Do | Expect |
|---|---|
| Wait for the card | It names the step in the first line. "Don't Allow" is the white button. |
| Click a button or press Return at once, before reading | Nothing happens for the first 0.4 seconds  |
| Press the shortcut that opens the bar, then Return | The card has a ring around "Don't Allow". Return refuses |
| Ask again, press the shortcut, Tab, then Return | The ring moves to "Allow Once", and Return allows it. Without the shortcut, whatever you type goes to your own application and answers nothing |
| Turn VoiceOver on (Command+F5) and ask again | It reads the question, and later that FreeSky has finished |
| **Don't Allow** | The file is still there. "You did not allow this step." |
| Leave Settings, Safety open, then start a task | The controls are locked, and one line says: "Cannot be changed while the agent is working.", with a Stop button that unlocks them |

## 5. Private applications

Add Calculator under Settings, Privacy (**Add App…**), hide Calculator with Command+H, then start a new session.

| Do | Expect |
|---|---|
| Bring Calculator to the front and ask what is on the screen | It cannot describe Calculator |
| Ask it to type into Calculator | It is refused: "It was meant for an application you have excluded." |

## 6. Voice, if you have a transcription model

| Do | Expect |
|---|---|
| Press Command+D in the panel (or click the microphone button), then speak a small task | The microphone is a plain sign, not a white button. Bars beside it move with your voice and the bar says "Listening"; when you have finished, a wave runs through them until it starts |
| Speak to it while it works | The bars move in the small bar, too |
| Type on the keyboard, cough, say "good night" to somebody else | Nothing appears on the screen |
| Ask for something with several steps, then say "no, the other one" | It drops what it was doing and goes on with that |
| Turn on *Long tasks* in Settings, Tasks, start one, and run `pmset -g assertions` in a terminal | FreeSky holds `PreventUserIdleDisplaySleep` until the task is done, and not after it |
| Ask it to delete a scratch file for good | It does so without a question |
| In Settings, Safety, set Delete to *Ask* and try again. Say "yes" when it asks. | The card says that you can say yes or no. It deletes the file, without a click. |
| Click the microphone button during a task, twice | It is muted, then it listens again, and the button shows which, also in the small bar. The task goes on. |
| Type half a correction during a task | The buttons stay the same two, the microphone and the stop button. Return sends it. |
| Do the same with Option+Shift+Space, with the application the agent works in in front | The same. The task does not pause. |
| Close the bar and press Option+Shift+Space in a text editor | FreeSky does nothing, and the editor gets the keys |
| Close the bar while the microphone is on | It stops listening, and the microphone sign of macOS goes away |
| Play music, turn the microphone on, then close the bar | The music is a little quieter while FreeSky listens, and as loud as before a few seconds after |

With a voice model, turn on *Speak replies aloud* in Settings, Voice:

| Do | Expect |
|---|---|
| Say nothing for a while | It does not speak first |
| Ask something, then talk over the reply | It goes quiet at once and does not hear itself |
| With Delete still set to *Ask*, ask it to delete a scratch file, and say "yes" when it asks | It asks aloud, and deletes the file without a click |

## 7. What it knows about you

| Do | Expect |
|---|---|
| With the memory off, say "open my browser" | It opens your default browser, whatever model you use |
| Switch the memory on in Settings, Memory, and say "remember that I use the profile Work for clients" | Nothing appears on the screen, and the entry stands on that page, marked "Learned by FreeSky" |
| Ask for something in the browser for a client | It chooses that profile by itself |
| Ask it to write to somebody, and mention a colleague | No new entry |
| Add your name and address on that page, then ask it to fill in a form | It enters them without asking |
| Change an entry and click into another one; empty one and press Return | The first is changed, the second is gone |

## 8. Work inside apps

In Settings, Lab, switch on *Work inside apps*. On a Mac that cannot do it the switch is disabled and says so.
Keep a document of your own open over the other windows and go on typing in it through all of this.

| Do | Expect |
|---|---|
| With Safari open behind your document, ask: *In Safari, in the background, look up the height of Mont Blanc and tell me* | The bar says "Working in Safari". Safari does not come forward, no window of it rises over yours, your pointer does not move, and no letter of yours is lost or goes elsewhere. It answers. |
| Ask the same of an application that is not running | It starts behind your document. If it takes the front place, you have it back at once. |
| Ask for something in an application whose only window is minimised | It opens a new window of it and leaves yours in the Dock, or says that it has to use the whole screen |
| Move the window it works in while it works | Its next click is in the right place |
| Click into the application it works in, and type there | It waits ("Waiting for Safari") and goes on two seconds after you have stopped, or when you are back in another application |
| Ask it to choose from a pop-up list in a form there | The list does not open on your screen. The entry is chosen. |
| Ask for something that needs a right click or the menu bar | It does that step on the whole screen, as without the switch |
| In Settings, Safety, set Sending to *Ask*, and ask it to send something from an application behind your document | The card shows a picture of that window below the question |
| In Settings, Privacy, exclude an application, and ask it to work in it | It refuses, and the application is not started |
| Close the window it works in | It says that the window is gone, and goes on with the whole screen or stops |
| Ask: *on my screen, open Calculator* | It uses the whole computer as always |

Without your hands, in `macos/`, on a Mac that nobody is using. The tool does not start while somebody is at
the Mac or while Chrome runs, and ends when somebody comes back. It puts a small application in front that
stands in for you, with its key window over the target, typing five letters a second, and closes everything
again:

- `swift run FreeSkyDesktopProbe live /tmp/some-empty-folder` goes inside a native window, a WebKit view and
  Chrome (with a profile of its own), without a model. For a click, 20 typed letters, a list chosen from by
  typing and a click after the window was moved it says, three times each: arrived, milliseconds anything of
  the target was above your window, menus opened, milliseconds you were without the keyboard, letters of yours
  lost. It also says whether the pages go on drawing under your window and under a window of a third
  application, and what a click answers after the window was closed. Every line has to say `ok`.
- `swift run FreeSkyDesktopProbe task <folder with a config.toml> "<task>"` gives the real core that one task
  while the stand-in types, and prints what happens as JSON lines. Never point it at FreeSky's own folder.

## 9. What it measures

| Do | Expect |
|---|---|
| In Settings, Privacy, look at *Usage data* | "Minimal", and what that means. Each level explains itself when you choose it. |
| Give it a task, then look into `~/Library/Application Support/FreeSky/measurements.jsonl` | A line with `"name":"task"`, and one with metrics each minute, in which `window_server` has a processor time. None of your words. |
| Open Settings, Diagnostics, and leave it open during a task | The numbers move every two seconds, FreeSky's and those of the window server. The task and its parts appear once it has ended. |
| There, enter `http://localhost:4318` for the traces while nothing runs there, and press *Test* | "Nothing can be reached at this address." |
| Run `docker run --rm -p 3000:3000 -p 4318:4318 grafana/otel-lgtm`, and test all three | "Connected". A minute later the numbers are in Grafana. |
| Copy an address somewhere, and press Command+V in that field, then in the bar. Try Command+A and Command+Z | It works as in every app. There is still no Dock icon |
| With a receiver that wants an access token, press *Test*, enter the token below, and test again | "The receiver wants an access token", then "Connected". `config.toml` does not contain it |
| Choose *Full*, then *Minimal* | The file `usage-id` in that folder comes, and goes again |
| Ask it to drag a file, close the bar and the settings, and look at Diagnostics after three minutes | "Nothing since FreeSky was started": neither a loop after the drag, nor voice processing that is still on |

## 10. Quit and return

| Do | Expect |
|---|---|
| Set another shortcut in Settings, then quit from the menu bar | It closes within a second |
| Open it again | The panel, not the setup. Your shortcut works. |

With a second display, repeat a click and a highlight there.
