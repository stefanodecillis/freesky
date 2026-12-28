// The FreeSky core as seen from Swift. Strings are UTF-8 JSON unless noted and are
// only valid during the call. Message shapes are the serde types of freesky-api.
#ifndef FREESKY_H
#define FREESKY_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct FreeSky FreeSky;

// Result of `input`.
enum {
  FREESKY_INPUT_OK = 0,
  FREESKY_INPUT_NOT_PERMITTED = 1,
  FREESKY_INPUT_FAILED = 2,
  // Inside an application: the user is using it themselves now, or its window is gone.
  FREESKY_INPUT_NOT_THERE = 3,
  // Inside an application: it would open something that takes the user's keyboard, or is not in this window.
  FREESKY_INPUT_NOT_FROM_INSIDE = 4
};
// Argument of freesky_human_activity.
enum { FREESKY_POINTER = 0, FREESKY_KEYBOARD = 1, FREESKY_EMERGENCY_STOP = 2 };

// What the shell provides. Callbacks arrive on the core's threads, several at once,
// until freesky_shutdown returns.
typedef struct {
  void *context;
  // An `Event` for the interface.
  void (*event)(void *context, const char *event);
  // A `HostRequest`. Answer once with freesky_reply, from any thread.
  void (*request)(void *context, uint64_t id, const char *request);
  // One `InputEvent`. Must have been handed to the system when this returns: the
  // guarantee that nothing happens after a stop depends on it. So it must be quick as well: a
  // stop waits for it only about 100 ms. A wait in here has to end as soon as a stop is asked for.
  int32_t (*input)(void *context, const char *event);
  // Let go of every held button and key before returning.
  void (*release_all)(void *context);
  // Mono PCM16 to queue for playback.
  void (*play)(void *context, uint32_t rate, const int16_t *samples, size_t count);
} FreeSkyHost;

// `config_dir` is a plain path. `capabilities` is a `Capabilities`. Returns NULL and
// logs to stderr if either is malformed. `version` is that of an application people use, such as
// "0.1.0" or "0.1.0+20261228" with the day of the build. NULL for tests and tools: then no usage data
// is ever sent.
FreeSky *freesky_start(const char *config_dir, const char *capabilities, const char *version, FreeSkyHost host);
// Stops everything and waits up to a second for it. No callback runs afterwards, and later
// calls with this handle do nothing, so threads that are still answering need no care.
// Must not be called from inside a callback, and callbacks must not wait for the thread
// that calls this.
void freesky_shutdown(FreeSky *core);

// A `Command`. Returns false if it is malformed or the core has shut down.
_Bool freesky_send(FreeSky *core, const char *command);
// {"ok": value} or {"error": PlatformError}. Unknown ids are ignored: the core may have given up waiting.
void freesky_reply(FreeSky *core, uint64_t id, const char *reply);
// Returns once no further input can start. Safe on any thread, including an event tap.
void freesky_emergency_stop(FreeSky *core);

// BGRA. Pixels are copied. `cursor_x` and `cursor_y` are logical, or NaN if unknown.
void freesky_push_frame(FreeSky *core, uint32_t display, uint64_t seq, uint32_t width, uint32_t height,
                        uint32_t stride, const uint8_t *pixels, size_t length, double cursor_x, double cursor_y);
// Microphone, mono PCM16 at the rate asked for by `start_input`.
void freesky_push_audio(FreeSky *core, const int16_t *samples, size_t count);
void freesky_human_activity(FreeSky *core, int32_t kind);

// What moves above the bar while the agent works: a loop of pictures, all on one sheet, along the
// rows from the top.
enum { FREESKY_MOTION_COLUMNS = 16, FREESKY_MOTION_ROWS = 15, FREESKY_MOTION_FRAMES_PER_SECOND = 30 };
// Draws the sheet of a `WorkingAnimation` (its plain name, such as "cloud") with pictures of `size` x
// `size` pixels, as RGBA with the colours multiplied by the opacity, without gaps between the lines.
// Needs no core. Takes a good part of a second. Returns false if the name is unknown or `length` is
// not the size of the sheet.
_Bool freesky_motion_sheet(const char *animation, uint32_t size, uint8_t *pixels, size_t length);

#ifdef __cplusplus
}
#endif
#endif
