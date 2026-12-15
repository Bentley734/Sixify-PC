/* SPDX-License-Identifier: GPL-3.0-or-later */
#pragma once

/* Called only by the UI worker. The worker runs independently of phone visibility.
 * Disable joins the audio worker and discards queued output before returning.
 * Repeating either request is safe. Returns -1 if the device is unavailable. */
int windows_audio(int enable);
