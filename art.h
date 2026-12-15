/* SPDX-License-Identifier: GPL-3.0-or-later */
#ifndef PLEXIFY_ART_H
#define PLEXIFY_ART_H

#include <stdint.h>

#define PX_ART_EDGE 512
#define PX_ART_BYTES (PX_ART_EDGE * PX_ART_EDGE * 4)

struct px_server;
/* Load a cover from the configured Plex origin. On success (0), out is a
 * center-cropped square in top-down BGRA order with a tightly packed stride. */
int px_art_load(const struct px_server *server, const char *path, uint8_t out[PX_ART_BYTES]);

#endif
