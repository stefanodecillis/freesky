# Icons

White on nothing, 24 by 24, lines two wide with round ends. What matters less is fainter. The
tile behind them comes from the application. `mark` is FreeSky's own pointer, folded like a paper plane;
`../icon.svg` shows it in the sky, `../icon-small.svg` the same for 32 dots and less.

After a change: `scripts/dev.sh scripts/icons.py`.

The script writes the flags of arcs with spaces around them for macOS, which misreads `a5 5 0 014 3` in places
and leaves out what follows without a word. It also ignores `fill-opacity` where the `fill` comes from the
`<svg>`: write `opacity` there. A test on macOS compares how much of each icon is drawn.

`claude`, `gemini`, `lmstudio`, `ollama`, `openai` and `openrouter` are the marks of these services, as
drawn by [Lobe Icons](https://github.com/lobehub/lobe-icons) (MIT, © LobeHub, see [the licence](LICENSE-lobe-icons.txt)). They belong to their owners
and stand here only to tell the services apart. FreeSky is not connected with any of them.
