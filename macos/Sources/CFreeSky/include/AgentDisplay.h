#ifndef CFREESKY_AGENT_DISPLAY_H
#define CFREESKY_AGENT_DISPLAY_H

#include <stdbool.h>
#include <stdint.h>

// A display that exists only in the window server, for the agent's own desktop. macOS has the classes
// for it, but does not document them. They are looked up by name at run time and never linked, so
// that FreeSky still starts on a macOS that has taken them away.

/// Whether this macOS has everything such a display is made of.
bool FSAgentDisplayIsAvailable(void);

/// Creates the display, at scale 1. It exists until it is released, or until the process ends.
/// Returns NULL if macOS refuses, and `displayID` is then left alone.
void *FSAgentDisplayCreate(uint32_t width, uint32_t height, const char *name, uint32_t *displayID);

void FSAgentDisplayRelease(void *display);

#endif
