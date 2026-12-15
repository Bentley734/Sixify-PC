/* A fake waveOut driver with real worker threads and completion events.
 * No player, WinMM library or audio device needed. */
#include <windows.h>
#include <mmsystem.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

#define CHECK(expr) do { if (!(expr)) { \
    fprintf(stderr, "Failed at line %d: %s\n", __LINE__, #expr); exit(1); \
} } while (0)

static ULONGLONG clock_ms = 100;
static HANDLE ready, written;
static int fail_open, fail_prepare, fail_write;
static unsigned opens, resets, closes, prepared, unprepared, pulls;
static WAVEHDR *queued[16];

static MMRESULT fake_open(HWAVEOUT *device, UINT id, const WAVEFORMATEX *fmt,
                          DWORD_PTR callback, DWORD_PTR arg, DWORD flags)
{
    CHECK(id == WAVE_MAPPER && !arg && flags == CALLBACK_EVENT);
    CHECK(fmt->wFormatTag == WAVE_FORMAT_PCM && fmt->nChannels == 2 && fmt->nSamplesPerSec == 48000);
    CHECK(fmt->wBitsPerSample == 16 && fmt->nBlockAlign == 4 && fmt->nAvgBytesPerSec == 192000);
    ++opens;
    if (fail_open) return MMSYSERR_NODRIVER;
    ready = (HANDLE)callback;
    *device = (HWAVEOUT)&queued;
    return 0;
}

static MMRESULT fake_prepare(HWAVEOUT device, WAVEHDR *header, UINT size)
{
    CHECK(device == (HWAVEOUT)&queued && sizeof *header == size);
    CHECK(!header->dwFlags && header->lpData && header->dwBufferLength);
    if (fail_prepare && prepared == 1) return MMSYSERR_NOMEM;
    header->dwFlags = WHDR_PREPARED;
    ++prepared;
    return 0;
}

static MMRESULT fake_write(HWAVEOUT device, WAVEHDR *header, UINT size)
{
    CHECK(device == (HWAVEOUT)&queued && sizeof *header == size);
    CHECK(header->dwFlags & WHDR_PREPARED);
    CHECK(!(header->dwFlags & WHDR_INQUEUE));
    if (fail_write) return MMSYSERR_ERROR;
    CHECK(pulls > 0 && pulls <= ARRAYSIZE(queued));
    header->dwFlags = WHDR_PREPARED | WHDR_INQUEUE;
    queued[pulls - 1] = header;
    ReleaseSemaphore(written, 1, NULL);
    return 0;
}

static MMRESULT fake_reset(HWAVEOUT device)
{
    CHECK(device == (HWAVEOUT)&queued);
    for (size_t i = 0; i < ARRAYSIZE(queued); ++i)
        if (queued[i]) queued[i]->dwFlags = WHDR_PREPARED | WHDR_DONE;
    ++resets;
    return 0;
}

static MMRESULT fake_unprepare(HWAVEOUT device, WAVEHDR *header, UINT size)
{
    CHECK(device == (HWAVEOUT)&queued && sizeof *header == size);
    CHECK(resets > closes && (header->dwFlags & WHDR_PREPARED) && !(header->dwFlags & WHDR_INQUEUE));
    header->dwFlags = 0;
    ++unprepared;
    return 0;
}

static MMRESULT fake_close(HWAVEOUT device)
{
    CHECK(device == (HWAVEOUT)&queued && prepared == unprepared);
    CHECK(++closes == resets);
    prepared = unprepared = 0;
    memset(queued, 0, sizeof queued);
    return 0;
}

#define waveOutOpen fake_open
#define waveOutPrepareHeader fake_prepare
#define waveOutWrite fake_write
#define waveOutReset fake_reset
#define waveOutUnprepareHeader fake_unprepare
#define waveOutClose fake_close
#define GetTickCount64() clock_ms
#include "../windows_audio.c"

size_t px_player_pull(int16_t *pcm, size_t frames)
{
    CHECK(frames == BLOCK && prepared == BLOCKS);
    ++pulls;
    size_t n = pulls <= BLOCKS ? frames : pulls == BLOCKS + 1 ? 1 : 0;
    for (size_t i = 0; i < n; ++i) {
        pcm[2*i] = 1500;
        pcm[2*i + 1] = -1700;
    }
    return n;
}

static void check_block(size_t index, size_t frames)
{
    CHECK(WaitForSingleObject(written, 2000) == WAIT_OBJECT_0);
    WAVEHDR *header = queued[index];
    CHECK(header && header->dwBufferLength == BLOCK * 4);
    const int16_t *pcm = (int16_t *)header->lpData;
    for (size_t i = 0; i < BLOCK; ++i) {
        CHECK(pcm[2*i] == (i < frames ? 1500 : 0));
        CHECK(pcm[2*i + 1] == (i < frames ? -1700 : 0));
    }
}

int main(void)
{
    CHECK(BLOCK * 1000 == RATE * 10 && BLOCKS * BLOCK * 1000 == RATE * 80);
    written = CreateSemaphoreW(NULL, 0, 16, NULL);
    CHECK(written && !windows_audio(0) && !opens && !pulls);
    fail_open = 1;
    CHECK(windows_audio(1) == -1 && opens == 1);
    for (int i = 0; i < 200; ++i) CHECK(windows_audio(1) == -1);
    CHECK(opens == 1 && !closes && !pulls);
    clock_ms += 4000;
    fail_open = 0;
    fail_prepare = 1;
    CHECK(windows_audio(1) == -1 && opens == 2 && closes == 1 && !pulls);
    CHECK(!windows_audio(0));
    fail_prepare = 0;
    CHECK(!windows_audio(1));
    for (size_t i = 0; i < BLOCKS; ++i) check_block(i, BLOCK);
    for (int i = 0; i < 200; ++i) CHECK(!windows_audio(1));
    CHECK(opens == 3 && pulls == BLOCKS);
    /* Two completions can share an event. Verify FIFO refill and no stale
       samples after either a partial pull or an empty one. */
    queued[0]->dwFlags = queued[1]->dwFlags = WHDR_PREPARED | WHDR_DONE;
    SetEvent(ready);
    check_block(BLOCKS, 1);
    check_block(BLOCKS + 1, 0);
    CHECK(queued[0] == queued[BLOCKS] && queued[1] == queued[BLOCKS + 1]);
    CHECK(!windows_audio(0) && !windows_audio(0));
    CHECK(!output.device && !output.thread && !output.events[STOP] && !output.events[READY]);
    CHECK(closes == 2 && resets == 2 && pulls == BLOCKS + 2);
    fail_write = 1;
    CHECK(!windows_audio(1) && WaitForSingleObject(output.thread, 2000) == WAIT_OBJECT_0);
    CHECK(windows_audio(1) == -1 && closes == 3);
    CHECK(windows_audio(1) == -1 && opens == 4);
    CHECK(!windows_audio(0));
    CloseHandle(written);
    puts("Passed Windows audio startup, PCM refill, starvation, stop, reopen and failure backoff");
    return 0;
}
