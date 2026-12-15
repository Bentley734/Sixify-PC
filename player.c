/* Plexify PC. Streaming decoder and pull-only stereo queue.
 * Adapted from Plexify's plex_pcm and 0.2 playback worker.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#include "player.h"
#include "http.h"
#include "resample.h"
#include <stdatomic.h>
#include <windows.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>

#define DR_MP3_NO_STDIO
/* Leave 8 KiB above the decoder's minimum to limit startup latency. */
#define DRMP3_DATA_CHUNK_SIZE 24576
#define DR_MP3_FLOAT_OUTPUT
#define DR_MP3_IMPLEMENTATION
#include "vendor/dr_mp3.h"

/* Both outputs consume 48 kHz PCM. Convert only on the decoder thread.
 * The game can request multiple 256-frame ticks in bursts, so wall time
 * between callbacks is not a sample clock. Start before filling the ring. */
enum { RATE = PX_RS_RATE, BLOCK = PX_RS_BLOCK, CAPACITY = 256 * BLOCK,
       PREBUFFER = 16 * BLOCK, REBUFFER = 48 * BLOCK };

struct selection {
    uint64_t seq;
    struct px_server server;
    struct px_track track;
};

static SRWLOCK lock = SRWLOCK_INIT;
static CONDITION_VARIABLE changed = CONDITION_VARIABLE_INIT;
static HANDLE worker;
static struct selection selection;
static struct px_player_snapshot snapshot;
static int quitting, pending;
static uint64_t sequence;

/* One decoder and one active output. Only transport changes (pause, stop,
 * track or device switch) exclude a pull. A status poll or a decoder copy
 * must never replace a perfectly good audio block with silence. */
static SRWLOCK reader = SRWLOCK_INIT;
static float queue[CAPACITY * 2];
static _Atomic uint64_t written, played;
static atomic_int eof, level;
static int paused;
static atomic_uint prime_frames = PREBUFFER, underruns, busy_pulls;

static int current(uint64_t seq)
{
    AcquireSRWLockShared(&lock);
    int active = sequence == seq;
    ReleaseSRWLockShared(&lock);
    return active;
}

/* Keep priming state visible to the UI without taking the audio reader
 * lock. A pause must not discard a partial block or bypass rebuffering. */
static void buffered_state(void)
{
    snapshot.state = snapshot.paused ? PX_PLAYER_PAUSED :
        (eof || written - played >= prime_frames) ? PX_PLAYER_PLAYING : PX_PLAYER_LOADING;
}

static void refresh_position(void)
{
    uint64_t pos = atomic_load(&played), ms = pos * 1000 / RATE;
    snapshot.elapsed_ms = ms > UINT_MAX ? UINT_MAX : (unsigned)ms;
    if (snapshot.duration_ms && snapshot.elapsed_ms > snapshot.duration_ms)
        snapshot.elapsed_ms = snapshot.duration_ms;
    if (eof && written == pos) {
        snapshot.finished_seq = snapshot.request_seq;
        snapshot.state = PX_PLAYER_ENDED;
        snapshot.paused = 0;
    } else if (snapshot.state == PX_PLAYER_PLAYING || snapshot.state == PX_PLAYER_LOADING) {
        buffered_state();
    }
}

static int enqueue(void *context, const float *samples, size_t n)
{
    uint64_t seq = *(const uint64_t *)context;
    AcquireSRWLockExclusive(&lock);
    /* Cover a wakeup between this check and the worker going to sleep. */
    while (sequence == seq && written - played + n > CAPACITY)
        SleepConditionVariableSRW(&changed, &lock, 15, 0);
    int valid = sequence == seq;
    if (valid) {
        uint64_t start = written;
        size_t tail = start % CAPACITY;
        size_t first = n < CAPACITY - tail ? n : CAPACITY - tail;
        memcpy(queue + 2 * tail, samples, first * 2 * sizeof *samples);
        memcpy(queue, samples + 2 * first, (n - first) * 2 * sizeof *samples);
        atomic_store(&written, start + n);
        buffered_state();
    }
    ReleaseSRWLockExclusive(&lock);
    return valid;
}

static void discard_audio(void)
{
    AcquireSRWLockExclusive(&reader);
    written = played = 0;
    paused = eof = 0;
    prime_frames = PREBUFFER;
    ReleaseSRWLockExclusive(&reader);
}

static int16_t pcm16(float x)
{
    if (!(x > -1.0f)) return x < 0 ? -32768 : 0;
    if (x >= 1.0f) return 32767;
    return (int16_t)(x * 32768.0f);
}

size_t px_player_pull(int16_t *stereo, size_t frames)
{
    if (!stereo || !frames) return 0;
    if (!TryAcquireSRWLockExclusive(&reader)) {
        atomic_fetch_add_explicit(&busy_pulls, 1, memory_order_relaxed);
        return 0;
    }
    uint64_t pos = played;
    int final = eof;
    size_t available = (size_t)(written - pos);
    size_t n = 0;
    unsigned threshold = prime_frames;
    if (!paused && (final || available >= threshold)) {
        if (!final && available < frames && !threshold && frames <= BLOCK) {
            /* Keep partial PCM for the next block. Recover once per gap,
             * rather than restarting on each packet from a slow stream. */
            atomic_fetch_add_explicit(&underruns, 1, memory_order_relaxed);
            prime_frames = REBUFFER;
        } else if (available) {
            if (threshold) prime_frames = 0;
            n = frames < available ? frames : available;
            float volume = (float)atomic_load(&level) * 0.01f;
            for (size_t i = 0; i < n; ++i) {
                size_t j = 2 * ((pos + i) % CAPACITY);
                stereo[2*i] = pcm16(queue[j] * volume);
                stereo[2*i+1] = pcm16(queue[j+1] * volume);
            }
            atomic_store(&played, pos + n);
        }
    }
    ReleaseSRWLockExclusive(&reader);
    if (n) WakeConditionVariable(&changed);
    return n;
}

struct input {
    struct px_stream *stream;
    uint64_t seq;
    int failed;
};

/* dr_mp3 needs complete header reads. Check for a newer request between
 * network reads and disable all seeking so decoding can start immediately. */
static size_t stream_read(void *opaque, void *data, size_t size)
{
    struct input *in = opaque;
    size_t done = 0;
    while (done < size && !in->failed && current(in->seq)) {
        int n = px_stream_read(in->stream, (uint8_t *)data + done, size - done);
        if (n < 0) in->failed = 1;
        if (n <= 0) break;
        done += (size_t)n;
    }
    return done;
}

static const char *resample(drmp3 *mp3, struct input *in)
{
    px_resampler *r = px_resampler_create(mp3->channels, mp3->sampleRate);
    if (!r) return "Unsupported audio format or low memory";
    float src[BLOCK * 2];
    int started = 0;
    const char *error = NULL;
    while (current(in->seq)) {
        unsigned n = (unsigned)drmp3_read_pcm_frames_f32(mp3, BLOCK, src);
        if (in->failed) { error = "Plex stream interrupted"; break; }
        if (!n && !started) { error = "No playable audio"; break; }
        if (!px_resampler_push(r, n ? src : NULL, n, enqueue, &in->seq) || !n) break;
        started = 1;
    }
    px_resampler_free(r);
    return error;
}

static void decode(const struct selection *song, char *error, size_t cap)
{
    char path[384];
    const char *ext = strrchr(song->track.part, '.');
    if (ext && !_stricmp(ext, ".mp3") && !strncmp(song->track.part, "/library/parts/", 15) &&
        !strchr(song->track.part, '?') && px_path_valid(song->track.part)) {
        snprintf(path, sizeof path, "%s", song->track.part);
    } else {
        /* The key is decimal only. Request a stream even if Plex omitted
         * Media.Part from the catalog or the original is FLAC, AAC, etc. */
        snprintf(path, sizeof path,
            "/music/:/transcode/universal/start.mp3?path=/library/metadata/%s"
            "&protocol=http&directPlay=0&directStream=0&directStreamAudio=0&musicBitrate=320"
            "&audioChannelCount=2&mediaIndex=0&partIndex=0&offset=0", song->track.key);
    }
    struct input in = { .seq = song->seq };
    in.stream = px_stream_open(&song->server, path, error, cap);
    if (!in.stream) return;
    drmp3 mp3;
    if (drmp3_init(&mp3, stream_read, NULL, NULL, NULL, &in, NULL)) {
        const char *message = resample(&mp3, &in);
        if (message) snprintf(error, cap, "%s", message);
        drmp3_uninit(&mp3);
    } else {
        snprintf(error, cap, "%s", in.failed ? "Plex stream interrupted" : "Plex did not return an MP3");
    }
    px_stream_close(in.stream);
}

static DWORD WINAPI run(void *unused)
{
    (void)unused;
    AcquireSRWLockExclusive(&lock);
    while (!quitting) {
        if (!pending) {
            SleepConditionVariableSRW(&changed, &lock, INFINITE, 0);
            continue;
        }
        struct selection song = selection;
        pending = 0;
        ReleaseSRWLockExclusive(&lock);
        char error[sizeof snapshot.error] = {0};
        decode(&song, error, sizeof error);
        AcquireSRWLockExclusive(&lock);
        if (sequence != song.seq) continue;
        if (error[0]) {
            discard_audio();
            snapshot.state = PX_PLAYER_ERROR;
            snapshot.paused = 0;
            snprintf(snapshot.error, sizeof snapshot.error, "%s", error);
        } else {
            eof = 1;
            buffered_state();
            refresh_position();
        }
    }
    ReleaseSRWLockExclusive(&lock);
    return 0;
}

int px_player_init(void)
{
    AcquireSRWLockExclusive(&lock);
    if (!worker) {
        snapshot = (struct px_player_snapshot){ .volume = 100 };
        level = 100;
        underruns = busy_pulls = 0;
        worker = CreateThread(NULL, 0, run, NULL, 0, NULL);
    }
    int ok = worker && !quitting;
    ReleaseSRWLockExclusive(&lock);
    return ok ? 0 : -1;
}

static void reset(void)
{
    ++sequence;
    pending = 0;
    discard_audio();
    snapshot = (struct px_player_snapshot){
        .volume = snapshot.volume, .finished_seq = snapshot.finished_seq
    };
}

int px_player_play(const struct px_server *server, const struct px_track *track)
{
    if (!server || !track || !server->url[0] || !server->token[0] || !track->key[0] ||
        !memchr(server->url, 0, sizeof server->url) || !memchr(server->token, 0, sizeof server->token) ||
        !memchr(track->part, 0, sizeof track->part) || !memchr(track->key, 0, sizeof track->key) ||
        !memchr(track->title, 0, sizeof track->title) || !memchr(track->artist, 0, sizeof track->artist) ||
        strspn(track->key, "0123456789") != strlen(track->key)) return -1;
    AcquireSRWLockExclusive(&lock);
    if (!worker || quitting) {
        ReleaseSRWLockExclusive(&lock);
        return -1;
    }
    reset();
    selection = (struct selection){ .seq = sequence, .server = *server, .track = *track };
    pending = 1;
    snapshot.request_seq = sequence;
    snapshot.duration_ms = track->duration_ms;
    snapshot.state = PX_PLAYER_LOADING;
    snprintf(snapshot.key, sizeof snapshot.key, "%s", track->key);
    snprintf(snapshot.title, sizeof snapshot.title, "%s", track->title);
    snprintf(snapshot.artist, sizeof snapshot.artist, "%s", track->artist);
    WakeConditionVariable(&changed);
    ReleaseSRWLockExclusive(&lock);
    return 0;
}

void px_player_pause(int pause)
{
    AcquireSRWLockExclusive(&lock);
    refresh_position();
    if (snapshot.paused != !!pause &&
        (snapshot.state == PX_PLAYER_PLAYING || snapshot.state == PX_PLAYER_LOADING ||
         snapshot.state == PX_PLAYER_PAUSED)) {
        AcquireSRWLockExclusive(&reader);
        snapshot.paused = paused = !!pause;
        buffered_state();
        ReleaseSRWLockExclusive(&reader);
    }
    ReleaseSRWLockExclusive(&lock);
}

void px_player_stop(void)
{
    AcquireSRWLockExclusive(&lock);
    reset();
    WakeConditionVariable(&changed);
    ReleaseSRWLockExclusive(&lock);
}

void px_player_volume(int percent)
{
    AcquireSRWLockExclusive(&lock);
    level = snapshot.volume = percent < 0 ? 0 : percent > 100 ? 100 : percent;
    ReleaseSRWLockExclusive(&lock);
}

void px_player_snapshot(struct px_player_snapshot *out)
{
    if (!out) return;
    AcquireSRWLockExclusive(&lock);
    refresh_position();
    *out = snapshot;
    out->buffered_ms = (unsigned)((written - played) * 1000 / RATE);
    out->underruns = atomic_load_explicit(&underruns, memory_order_relaxed);
    out->busy_pulls = atomic_load_explicit(&busy_pulls, memory_order_relaxed);
    ReleaseSRWLockExclusive(&lock);
}

void px_player_shutdown(void)
{
    AcquireSRWLockExclusive(&lock);
    if (worker && !quitting) {
        quitting = 1;
        reset();
        WakeConditionVariable(&changed);
        ReleaseSRWLockExclusive(&lock);
        WaitForSingleObject(worker, INFINITE);
        AcquireSRWLockExclusive(&lock);
        CloseHandle(worker);
        worker = NULL;
        SecureZeroMemory(&selection, sizeof selection);
        quitting = 0;
    }
    ReleaseSRWLockExclusive(&lock);
}
