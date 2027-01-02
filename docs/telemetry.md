# What FreeSky measures

FreeSky counts and times what it does: how a task ended, how long the model took, how much processor time it used
while it was idle. There are two ways out, and they do not know each other:

| | For whom | At first | Where |
|---|---|---|---|
| [Usage data](#usage-data) | FreeSky's makers | Minimal | PostHog, stored in the EU |
| [Your own measurements](#your-own-measurements) | you | a file on this computer | that file, and your own OpenTelemetry receivers if you name them |

The first is in the settings under Privacy, the second under Diagnostics.

Neither contains what you say or type, answers, pictures, the names of apps, windows, files or people, your memory,
your instructions, keys, addresses of servers, or error messages. This is not a filter that could miss something. The
measurements are numbers and words from fixed lists in FreeSky's source
([`telemetry.rs`](../crates/freesky-api/src/telemetry.rs)); the only field for any other text is
[the name of a public model](#the-name-of-a-model). A
[test](../crates/freesky-telemetry/tests/privacy.rs) runs a session in which all of that contains one word, and looks for
the word in everything that leaves. It also fails if something is sent that this page does not name.

## Usage data

- **Off** sends nothing, not even that you chose it. What was waiting is thrown away.
- **Minimal** says how tasks end, which model did them, and how fast it answered. It keeps nothing on your computer.
- **Full** adds what FreeSky costs the computer and what kind of computer that is, where the time goes, and what goes wrong.
  It links all that by [a random number](#the-random-number) which stays on your computer.

Nothing is sent before you have finished the first setup, which shows the choice. (Whoever had set FreeSky up before
there was this choice begins with Minimal after the update. Until 30 December 2026 Minimal did not say which model in
full, how fast it answered and why a task failed.) You can choose less at any time, also while a task runs, and
it also counts for what was measured before and has not been sent. If the settings are damaged, FreeSky treats your choice
as Off.

### With every event

`app_version` (such as 0.1.0 or 0.1.1-nightly.20261231.12), `os_type`, `os_version` (macOS, the first number only), `arch`, `desktop` (Linux: sway, hyprland, gnome,
kde, cosmic, niri, wayfire or other), `usage_level`, the time, and a random number.

### The random number

It tells one copy of FreeSky from another, so that ten tasks of one person are not taken for ten people. It is made up on
your computer and says nothing about you or it.

- At **Minimal** it exists only in the memory of the running program. A new one is made up at each start, and after 24
  hours. So the events of one day can be counted together, and nobody can join them with those of another day.
- At **Full**, which you have to choose, it stays the same, in the file `usage-id` beside the settings. So it links all
  events of one copy. Choosing less deletes it, and choosing Full again makes up a new one.

(Until version 0.1.0 it stayed the same at Minimal, too. An old one is deleted.)

PostHog stores the data in the EU. It and the companies that work for it also process it in other countries, among them
the United States; the [privacy policy](https://freesky.dev/privacy/) says under which rules.

PostHog is told not to make a profile (`process_person_profile`) and not to look up a place (`$geoip_disable`). Like every
server, it sees the address a request comes from. `$ip` is always sent as 0.0.0.0, because PostHog would otherwise store
the real one there.

### Minimal

| Event | Says | To find out |
|---|---|---|
| `app_active` | only what comes with every event; at the start, once a day, and when the level is raised | whether FreeSky is used, on which systems |
| `task_finished` | `trigger` (typed, spoken, …), `result` (done, answered, noted, ignored, asked, refused, stopped, failed), `seconds`, `steps`, `corrections`, `approvals`, `actions`, `actions_failed`, `tried_again`, `inside_app`, `service`, `model`, `model_version`, `model_name`, `model_speed` (default or fastest, as in the settings), `answer_ms`, `fault`, `input_tokens`, `cached_input_tokens`, `output_tokens` | how tasks end, and which models do them well, fast and cheaply |

- `result` is "ignored" if a task ended without an action, an answer or a remark: FreeSky thought that it was not meant.
  If you speak again within 30 seconds, the next task has `tried_again`. Many of those mean that FreeSky misses requests.
- `service` is one of the services FreeSky knows by address, "on_device" if the computer itself listens, or
  "own_server".
- `answer_ms` is how long the model took for one answer, on average. Answers that were cut short do not count.
- `fault` is why a task failed (network, rate_limited, no_credit, …). It is missing if FreeSky did not get as far as
  asking a model, for example without a key.

### The name of a model

- `model` is the line of a known maker, such as "claude_sonnet" or "gpt", and `model_version` its number, on whatever
  server. Any other model is "other".
- `model_name` is the whole name, such as "gpt-6.1-terra". FreeSky has no list of those, so a new model can be compared
  with the others from its first day. It is only sent for ChatGPT, OpenAI, Anthropic, Gemini and OpenRouter, and only
  after the service has answered under that name, so nothing that was entered by mistake is sent.
- The name of a private model can be that of a company. So there is no `model_name` for a server of your own, Ollama
  and LM Studio, nor for what you have named yourself at one of those services: a tuned model ("ft:…", "tunedModels/…")
  or a preset ("@preset/…").

### Full

| Event | Says | To find out |
|---|---|---|
| `app_active` | also `features`: which of memory, long_tasks, inside_apps, text_first, replies_aloud, listen_on_open, voice, instructions (that there are any) and own_receiver are on | what is worth working on |
| `task_finished` | also `first_action_ms`, and on average `look_ms`, `first_answer_ms`, `action_ms`, `wait_ms` (the pauses the model asks for, which `action_ms` leaves out), `retries`, `remembered`, `actions_by_kind` (how many clicks, drags, …) | where the time goes |
| `health_summary`, every 6 hours | `memory_mb`, `memory_peak_mb`, `heard`, `heard_nothing`, `microphone_start_ms`, `transcription_ms` and by which model: `transcriber_service`, `transcriber`, `transcriber_version`, `transcriber_name`, with [the same rules](#the-name-of-a-model); [the kind of computer](#the-kind-of-computer); and for each state `…_minutes`, `…_cpu_percent`, `…_wakeups_per_second`, `…_milliwatts`, `…_window_server_percent`, `…_audio_server_percent` | what FreeSky costs, and in which state |
| `health_alarm`, once an hour at most | `kind`, `held`, `cpu_percent`, `window_server_percent`, `audio_server_percent`, `last_action`, `last_action_minutes_ago`, the kind of computer | [what goes on although nothing should](#alarms) |
| `fault_reported`, once an hour at most for each | `part` (agent, screen, microphone, speech), `fault` (network, rate_limited, …), `count` | what fails most often |

The states are idle (the bar is closed), open, listening, working, paused (you have the computer) and asking (a step
waits for your yes), so a name is for example `idle_cpu_percent`.

### The kind of computer

A tenth of a processor is much on one computer and little on another. So at Full there are `computer_cores` and
`computer_memory_gb`, both rounded to 1, 2, 4, 8, 16 and so on, because an exact number could make a rare computer stand
out, and on a Mac with a processor by Apple `apple_chip` (1 for M1) and `apple_chip_tier` (base, pro, max, ultra or other).

## Your own measurements

### The page

![Diagnostics, in the settings](screenshots/sway_light_diagnostics.png)

Settings, Diagnostics shows what FreeSky and [the parts of the system that work for it](#processes-that-work-for-freesky) use
now and used in the last hour, how long things take, and what went wrong since FreeSky was started. It asks every two
seconds, and only while you look. In 100 % of a processor there is all of one, so more is possible. For the time before you
opened the page there are numbers only if FreeSky keeps them in the file or sends them to a receiver.

### The file

`measurements.jsonl` lies beside the settings (`~/.config/freesky` on Linux, `~/Library/Application Support/FreeSky` on
macOS). When something went wrong an hour ago, it is already written down. The file begins anew at 10 MB, and the one
before is kept as `measurements.old.jsonl`. Each line is one request in the JSON of OpenTelemetry. *Keep on this
computer* switches it off, and deletes both.

### Your receivers

Traces, metrics and logs each have an address, because not every receiver takes all three. Enter that of anything that
takes OpenTelemetry over HTTP with JSON, and press *Test*, which sends an empty list. A change applies at once. To try it
out on your own computer:

    docker run --rm -p 3000:3000 -p 4318:4318 grafana/otel-lgtm

The addresses are then `http://localhost:4318/v1/traces`, `…/v1/metrics` and `…/v1/logs`, or for each only
`http://localhost:4318`, to which FreeSky adds the rest. Grafana is at `http://localhost:3000`. If a receiver does not
answer, FreeSky tries again after a minute, and the other two do not wait for it.

If a receiver wants to know who sends, enter its *access token* below the addresses. "abc123" is sent as
`Authorization: Bearer abc123`. Where another header is wanted, enter that: `X-Team: 7`, or several with commas between
them. It goes to the credential store of your system and to all three receivers, so all of them should be yours. What was
refused before is sent again.

What they get names itself like this, and you can rely on it in dashboards:

| | |
|---|---|
| `service.name` | always `freesky` |
| `service.version` | such as 0.1.0+20261228, with the day of the build |
| `service.instance.id` | a random number that tells your computers apart, from the file `instance-id`. FreeSky's makers do not get it, and it is another one than theirs |
| `os.type`, `os.version`, `host.arch`, `freesky.desktop` | the kind of system |

- **Traces**: each task, with its model as in the [usage data](#the-name-of-a-model), and a span for every step (`look`,
  `model`) and every `action`.
- **Metrics**, every minute. What counts up does so from the start of FreeSky.

  | Name | By | |
  |---|---|---|
  | `process.cpu.time`, `freesky.state.time` | `freesky.state` | divide the first by the second for the share of a processor |
  | `freesky.wakeups`, `freesky.energy` | `freesky.state` | energy only on a Mac with a processor by Apple |
  | `process.memory.usage` | | |
  | `freesky.screen.time`, `freesky.microphone.time` | `freesky.state` | in which they were on |
  | `freesky.related.cpu.time`, `freesky.related.state.time`, `freesky.related.memory.usage` | `freesky.process`, `freesky.state` | [see below](#processes-that-work-for-freesky) |
  | `freesky.tasks`, `freesky.steps`, `freesky.actions`, `freesky.tokens`, `freesky.heard`, `freesky.faults` | kind and result | |

- **Logs**: `heard` (milliseconds and number of characters), `microphone_started`, `fault`, and the two alarms.

### Processes that work for FreeSky

What FreeSky does also costs others. On 28 December 2026 a loop in FreeSky took half a processor, and the window server of
macOS took as much again. The screen flickered, and FreeSky's own numbers would have told half of the story. So these are
measured, too, under what they do and not under their names:

| `freesky.process` | macOS | Linux |
|---|---|---|
| `window_server` | WindowServer | sway, Hyprland, gnome-shell, kwin_wayland and other compositors |
| `audio_server` | coreaudiod | pipewire, wireplumber, pulseaudio |
| `screen_capture` | replayd | xdg-desktop-portal |
| `accessibility` | universalaccessd | at-spi2 |

They work for every other app as well. So compare idle with working, and before with after. Other processes are not
looked at, and never counted or named.

### Alarms

While FreeSky is idle, it looks once a minute whether something is wrong, and says so after the second time in a row:

- `busy_while_idle`: it uses more than 5 % of a processor.
- `held_while_idle`: the screen, the microphone or voice processing (which makes other apps quiet on macOS) is still on.

An alarm says what FreeSky last did on the desktop and how long ago, because that is the first clue. You are not
disturbed with it: it is on the page, in the file, at your receiver and, at Full, in the usage data. While you look at the
page there is none, because to draw that costs something as well.

## Environment variables

They count more than the settings, which then show them and cannot be changed.

| | |
|---|---|
| `DO_NOT_TRACK=1` | usage data is Off |
| `FREESKY_TELEMETRY=off`, `minimal` or `full` | the level of usage data; anything else is Off |
| `CI` | usage data is Off, unless the line above says otherwise |
| `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT`, `…_METRICS_ENDPOINT`, `…_LOGS_ENDPOINT` | where each signal goes |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | where those go for which the line above says nothing. `/v1/traces` and so on are added |
| `OTEL_TRACES_EXPORTER=none`, `OTEL_METRICS_EXPORTER=none`, `OTEL_LOGS_EXPORTER=none` | this signal goes nowhere |
| `OTEL_EXPORTER_OTLP_HEADERS` | instead of the access token, such as `Authorization=Basic%20…` |
| `OTEL_RESOURCE_ATTRIBUTES` | names of your own, such as `host.name=desk`. Only your receivers and your file get them. `service.name` stays what it is |
| `OTEL_SDK_DISABLED=true` | nothing goes to a receiver |
| `FREESKY_USAGE_HOST` | another PostHog, for trying things out |

An app that is opened from the Finder or a menu does not see what you have set in a shell.

Builds that are not meant for use send no usage data: debug builds, every build for macOS that is not signed with a
Developer ID, the tests, and the tools in this repository. Only `FREESKY_TELEMETRY` makes them do it.

## Adding something

1. Put a number or a word from a closed list into `Measure`. If you need free text, you need something else: `ModelName`
   shows how much it takes to let a single name through.
2. Decide on the level in `usage.rs`: Minimal only for what everybody would tell a stranger.
3. Name it on this page. The test insists.
