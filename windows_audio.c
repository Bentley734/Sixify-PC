/* Windows playback. SPDX-License-Identifier: GPL-3.0-or-later */
#include "windows_audio.h"
#include "player.h"
#include <windows.h>
#include <mmsystem.h>
#include <string.h>

/* Align buffers with a 10 ms Windows mixer period. With four 256-frame
 * buffers the mapper can run dry between notifications and play at half
 * speed. Keep 80 ms queued and continue refilling independently of the UI. */
enum { RATE = 48000, BLOCK = 480, BLOCKS = 8, STOP = 0, READY = 1 };
static struct {
    HWAVEOUT device;
    HANDLE events[2], thread;
    WAVEHDR headers[BLOCKS];
    int16_t pcm[BLOCKS][BLOCK * 2];
    unsigned prepared;
} output;

static DWORD WINAPI stream(void *unused)
{
    (void)unused;
    unsigned next = 0;
    for (;;) {
        /* Reset before inspecting the headers so a completion during refill
         * remains signaled. Finish in FIFO order even if notifications merge. */
        ResetEvent(output.events[READY]);
        for (unsigned i = 0; i < BLOCKS; ++i) {
            WAVEHDR *header = &output.headers[next];
            if (((volatile WAVEHDR *)header)->dwFlags & WHDR_INQUEUE) break;
            if (WaitForSingleObject(output.events[STOP], 0) == WAIT_OBJECT_0) return 0;
            int16_t *pcm = output.pcm[next];
            size_t n = px_player_pull(pcm, BLOCK);
            memset(pcm + 2 * n, 0, (BLOCK - n) * 2 * sizeof *pcm);
            if (waveOutWrite(output.device, header, sizeof *header)) return 1;
            next = (next + 1) % BLOCKS;
        }
        DWORD result = WaitForMultipleObjects(2, output.events, FALSE, 2000);
        if (result == WAIT_OBJECT_0 + STOP) return 0;
        if (result != WAIT_OBJECT_0 + READY) return 1; /* Driver stopped responding. */
    }
}

static void stop_output(void)
{
    if (output.thread) {
        SetEvent(output.events[STOP]);
        WaitForSingleObject(output.thread, INFINITE);
        CloseHandle(output.thread);
    }
    if (output.device) {
        waveOutReset(output.device);
        for (unsigned i = 0; i < output.prepared; ++i)
            waveOutUnprepareHeader(output.device, &output.headers[i], sizeof(WAVEHDR));
        waveOutClose(output.device);
    }
    for (unsigned i = 0; i < 2; ++i)
        if (output.events[i]) CloseHandle(output.events[i]);
    memset(&output, 0, sizeof output);
}

int windows_audio(int enable)
{
    static ULONGLONG retry_at;
    if (!enable) {
        if (output.thread) stop_output();
        retry_at = 0;
        return 0;
    }
    if (output.thread) {
        if (WaitForSingleObject(output.thread, 0) == WAIT_TIMEOUT) return 0;
        goto failed;
    }
    if (GetTickCount64() < retry_at) return -1;
    output.events[STOP] = CreateEventW(NULL, TRUE, FALSE, NULL);
    output.events[READY] = CreateEventW(NULL, TRUE, FALSE, NULL);
    if (!output.events[STOP] || !output.events[READY]) goto failed;
    const WAVEFORMATEX format = {WAVE_FORMAT_PCM, 2, RATE, RATE * 4, 4, 16, 0};
    HWAVEOUT device;
    if (waveOutOpen(&device, WAVE_MAPPER, &format, (DWORD_PTR)output.events[READY],
                    0, CALLBACK_EVENT)) goto failed;
    output.device = device;
    for (unsigned i = 0; i < BLOCKS; ++i) {
        WAVEHDR *header = &output.headers[i];
        header->lpData = (LPSTR)output.pcm[i];
        header->dwBufferLength = sizeof output.pcm[i];
        if (waveOutPrepareHeader(device, header, sizeof *header)) goto failed;
        ++output.prepared;
    }
    output.thread = CreateThread(NULL, 0, stream, NULL, 0, NULL);
    if (output.thread) return 0;
failed:
    stop_output();
    retry_at = GetTickCount64() + 3000;
    return -1;
}
