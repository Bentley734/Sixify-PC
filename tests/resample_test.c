/* Device-free checks for streaming sample-rate conversion.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#include "../resample.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>

enum { MAX_FRAMES = 24000 };
static float input[2 * MAX_FRAMES], output[2 * MAX_FRAMES], reference[2 * MAX_FRAMES];
static const double tau = 6.28318530717958647692;

static int capture(void *ctx, const float *stereo, size_t n)
{
    size_t *used = ctx;
    assert(n && n <= 1024 && *used % 1024 == 0 && *used + n <= MAX_FRAMES);
    memcpy(output + 2 * *used, stereo, 2 * n * sizeof *stereo);
    *used += n;
    return 1;
}

static size_t convert(unsigned rate, unsigned channels, size_t n, int split)
{
    px_resampler *r = px_resampler_create(channels, rate);
    size_t used = 0;
    assert(r && px_resampler_push(r, input, 0, capture, &used));
    for (size_t i = 0; i < n;) {
        size_t chunk = split ? (i * 37 % 997) + 1 : n;
        if (chunk > n - i) chunk = n - i;
        assert(px_resampler_push(r, input + channels * i, chunk, capture, &used));
        i += chunk;
    }
    assert(px_resampler_push(r, NULL, 0, capture, &used));
    assert(!px_resampler_push(r, NULL, 0, capture, &used));
    assert(used == (n * 48000 + rate - 1) / rate);
    px_resampler_free(r);
    return used;
}

static void tones(unsigned rate, unsigned left, unsigned right, int reject)
{
    size_t n = rate / 8;
    for (size_t i = 0; i < n; ++i) {
        input[2*i] = (float)sin(tau * left * i / rate);
        input[2*i+1] = (float)(0.4 * cos(tau * right * i / rate));
    }
    size_t m = convert(rate, 2, n, 0);
    memcpy(reference, output, 2 * m * sizeof(float));
    assert(convert(rate, 2, n, 1) == m);
    assert(!memcmp(reference, output, 2 * m * sizeof(float)));
    if (rate == 48000) assert(!memcmp(input, output, 2 * m * sizeof(float)));

    /* Compare every steady-state sample, including output block seams. */
    double sum = 0;
    for (size_t i = 256; i < m - 256; ++i) {
        double dl = output[2*i] - (reject ? 0 : sin(tau * left * i / 48000));
        double dr = output[2*i+1] - 0.4 * cos(tau * right * i / 48000);
        sum += dl*dl + dr*dr;
    }
    double rms = sqrt(sum / (m - 512));
    printf("%u Hz, %u/%u Hz stereo, RMS error %.8f\n", rate, left, right, rms);
    assert(rms < 0.0001);
}

static int cancel(void *ctx, const float *samples, size_t frames)
{
    (void)ctx;
    assert(samples && frames == 1024);
    return 0;
}

int main(void)
{
    assert(!px_resampler_create(0, 44100) && !px_resampler_create(3, 44100));
    assert(!px_resampler_create(2, 7999) && !px_resampler_create(2, 192001));
    static const unsigned rates[] = {8000, 11025, 22050, 32000, 44100, 47999, 48000, 88200, 96000, 192000};
    for (size_t i = 0; i < 3503; ++i) input[i] = -1.25f;
    for (size_t k = 0; k < sizeof rates / sizeof *rates; ++k) {
        assert(!convert(rates[k], 1, 0, 1));
        for (size_t n = 1; n <= 3503; n += 3502) {
            size_t m = convert(rates[k], 1, n, 1);
            for (size_t i = 0; i < m; ++i) {
                assert(fabs(output[2*i] + 1.25) < 0.000001);
                assert(output[2*i] == output[2*i+1]);
            }
        }
    }
    px_resampler *r = px_resampler_create(1, 44100);
    assert(r && !px_resampler_push(r, input, 3503, cancel, NULL));
    px_resampler_free(r);
    tones(8000, 1000, 2200, 0);
    tones(44100, 12000, 997, 0);
    tones(47999, 15000, 2400, 0);
    tones(48000, 20000, 900, 0);
    tones(96000, 30000, 997, 1);
    tones(192000, 70000, 12000, 1);
    puts("Passed streaming resampler tests");
    return 0;
}
