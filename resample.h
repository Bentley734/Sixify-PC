/* Streaming mono/stereo conversion to 48 kHz. SPDX-License-Identifier: GPL-3.0-or-later */
#pragma once
#include <math.h>
#include <stddef.h>
#include <stdlib.h>

enum {
    PX_RS_RATE = 48000, PX_RS_BLOCK = 1024, PX_RS_PHASES = 160,
    PX_RS_RADIUS = 40, PX_RS_MAX_TAPS = 2 * PX_RS_RADIUS * 4
};

/* Interleaved stereo, same scale as the source. Preserve filter overshoots
 * until the caller applies gain. Returning zero cancels the stream. */
typedef int (*px_resample_sink)(void *ctx, const float *stereo, size_t frames);
typedef struct px_resampler {
    unsigned channels, rate, taps, delay, phase, pos, buffered;
    int started, ended;
    float last[2], history[4 * PX_RS_MAX_TAPS], out[2 * PX_RS_BLOCK];
    float coeff[];
} px_resampler;

static px_resampler *px_resampler_create(unsigned channels, unsigned rate)
{
    if ((channels != 1 && channels != 2) || rate < 8000 || rate > 192000) return NULL;
    /* Stretch the Blackman-windowed sinc for decimation. Its transition
     * band stays the same width relative to the lower of the two rates. */
    unsigned high = rate > PX_RS_RATE ? rate : PX_RS_RATE;
    unsigned radius = rate == PX_RS_RATE ? 0 :
        (PX_RS_RADIUS * high + PX_RS_RATE - 1) / PX_RS_RATE;
    unsigned taps = 2 * radius;
    px_resampler *r = calloc(1, sizeof *r + (PX_RS_PHASES + 1) * taps * sizeof(float));
    if (!r) return NULL;
    r->channels = channels;
    r->rate = rate;
    r->taps = taps;
    r->delay = radius;
    const double pi = 3.14159265358979323846, cutoff = 0.938 * PX_RS_RATE / high;
    for (unsigned p = 0; taps && p <= PX_RS_PHASES; ++p) {
        float *row = r->coeff + p * taps;
        double sum = 0;
        for (unsigned j = 0; j < taps; ++j) {
            double x = (double)j + 1 - radius - (double)p / PX_RS_PHASES;
            double a = pi * x / radius;
            double window = 0.42 + 0.50 * cos(a) + 0.08 * cos(2 * a);
            double sinc = x == 0 ? cutoff : sin(pi * cutoff * x) / (pi * x);
            row[j] = (float)(window * sinc);
            sum += row[j];
        }
        for (unsigned j = 0; j < taps; ++j) row[j] = (float)(row[j] / sum);
    }
    return r;
}

static int px_rs_emit(px_resampler *r, float left, float right, px_resample_sink sink, void *ctx)
{
    r->out[2 * r->buffered] = left;
    r->out[2 * r->buffered + 1] = right;
    if (++r->buffered < PX_RS_BLOCK) return 1;
    r->buffered = 0;
    return sink(ctx, r->out, PX_RS_BLOCK);
}

/* Mirror the ring so each convolution reads a contiguous stereo window. */
static int px_rs_frame(px_resampler *r, float left, float right, px_resample_sink sink, void *ctx)
{
    unsigned taps = r->taps;
    if (!taps) return px_rs_emit(r, left, right, sink, ctx);
    r->history[2*r->pos] = r->history[2*(r->pos + taps)] = left;
    r->history[2*r->pos + 1] = r->history[2*(r->pos + taps) + 1] = right;
    if (++r->pos == taps) r->pos = 0;
    if (r->delay) {
        --r->delay;
        return 1;
    }
    const float *samples = r->history + 2 * r->pos;
    while (r->phase < PX_RS_RATE) {
        /* 44.1 kHz lands on exact table rows. Interpolate for other rates
         * without rounding the integer clock or accumulating timing error. */
        unsigned step = r->phase * PX_RS_PHASES;
        const float *coeff = r->coeff + (step / PX_RS_RATE) * taps;
        float frac = (float)(step % PX_RS_RATE) / PX_RS_RATE;
        double sum_left = 0, sum_right = 0;
        for (unsigned j = 0; j < taps; ++j) {
            double w = coeff[j] + frac * (coeff[j+taps] - coeff[j]);
            sum_left += samples[2*j] * w;
            sum_right += samples[2*j + 1] * w;
        }
        if (!px_rs_emit(r, (float)sum_left, (float)sum_right, sink, ctx)) return 0;
        r->phase += r->rate;
    }
    r->phase -= PX_RS_RATE;
    return 1;
}

/* Pass NULL, 0 once at EOF. Extend the endpoint samples only for the
 * filter's lookahead, yielding ceil(input_frames * 48000 / rate) frames. */
static int px_resampler_push(px_resampler *r, const float *src, size_t frames,
                             px_resample_sink sink, void *ctx)
{
    if (!r || !sink || r->ended || (!src && frames)) return 0;
    if (!src) {
        r->ended = 1;
        if (r->started)
            for (unsigned j = 0; j < r->taps / 2; ++j)
                if (!px_rs_frame(r, r->last[0], r->last[1], sink, ctx)) return 0;
        return !r->buffered || sink(ctx, r->out, r->buffered);
    }
    if (!r->started && frames) {
        r->started = 1;
        for (unsigned j = 0; j < 2 * r->taps; ++j) {
            r->history[2*j] = src[0];
            r->history[2*j + 1] = src[r->channels - 1];
        }
    }
    for (size_t i = 0; i < frames; ++i, src += r->channels) {
        r->last[0] = src[0];
        r->last[1] = src[r->channels - 1];
        if (!px_rs_frame(r, r->last[0], r->last[1], sink, ctx)) {
            r->ended = 1;
            return 0;
        }
    }
    return 1;
}

static void px_resampler_free(px_resampler *r)
{
    free(r);
}
