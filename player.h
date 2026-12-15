/* Plexify PC playback worker. SPDX-License-Identifier: GPL-3.0-or-later */
#ifndef PLEXIFY_PLAYER_H
#define PLEXIFY_PLAYER_H
#include <stdint.h>
#include "library.h"

enum px_player_state {
    PX_PLAYER_STOPPED, PX_PLAYER_LOADING, PX_PLAYER_PLAYING,
    PX_PLAYER_PAUSED, PX_PLAYER_ENDED, PX_PLAYER_ERROR
};
struct px_player_snapshot {
    enum px_player_state state;
    uint64_t request_seq, finished_seq;
    unsigned elapsed_ms, duration_ms;
    /* Remaining PCM for this track and cumulative counts since init. */
    unsigned buffered_ms, underruns, busy_pulls;
    int volume, paused, focus_active;
    char key[32], title[192], artist[160], error[160];
};

/* No system audio device. A single consumer calls pull only while tuned in. */
int px_player_init(void);
/* Copy a selection and return immediately; HTTP/decoding run on a worker.
 * 0 means accepted, -1 means unavailable or invalid input. */
int px_player_play(const struct px_server *server, const struct px_track *track);
void px_player_pause(int paused);
void px_player_stop(void);
void px_player_volume(int percent);
void px_player_snapshot(struct px_player_snapshot *out);
/* One active output at a time. Nonblocking. Returns the number of 48 kHz
 * signed 16-bit stereo frames copied to stereo, including zero when paused
 * or buffering. Silence-fill the untouched tail at the output. Progress
 * advances on consumption only, never on decode or UI ticks. */
size_t px_player_pull(int16_t *stereo, size_t frames);
/* Join the worker. An outstanding HTTP operation waits for its timeout. */
void px_player_shutdown(void);
#endif
