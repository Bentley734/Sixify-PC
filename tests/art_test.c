/* SPDX-License-Identifier: GPL-3.0-or-later */
#include "art.h"
#include "library.h"
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* A 16x8 PNG with green side strips around a red-over-blue square. */
static const uint8_t landscape[] = {
    137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,16,0,0,0,8,8,2,0,0,0,127,20,232,
    192,0,0,0,39,73,68,65,84,120,218,99,100,248,207,0,7,255,25,25,176,2,70,36,53,76,12,
    36,2,218,107,96,65,113,43,178,135,80,125,49,152,253,0,0,38,180,4,18,62,48,150,179,
    0,0,0,0,73,69,78,68,174,66,96,130
};

/* An 8x24 grayscale JPEG with black, gray and white bands. */
static const uint8_t portrait[] = {
    255,216,255,224,0,16,74,70,73,70,0,1,1,0,0,1,0,1,0,0,255,219,0,67,0,8,6,6,7,6,5,8,7,
    7,7,9,9,8,10,12,20,13,12,11,11,12,25,18,19,15,20,29,26,31,30,29,26,28,28,32,36,46,39,
    32,34,44,35,28,28,40,55,41,44,48,49,52,52,52,31,39,57,61,56,50,60,46,51,52,50,255,192,
    0,11,8,0,24,0,8,1,1,17,0,255,196,0,21,0,1,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,8,7,255,196,
    0,20,16,1,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,255,218,0,8,1,1,0,0,63,0,63,144,11,251,255,217
};

/* A valid 8193x1 PNG beyond the per-dimension limit. */
static const uint8_t wide[] = {
    137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,32,1,0,0,0,1,1,0,0,0,0,177,242,118,
    243,0,0,0,17,73,68,65,84,120,218,99,96,24,5,163,96,20,140,92,0,0,4,2,0,1,105,106,201,
    43,0,0,0,0,73,69,78,68,174,66,96,130
};

static const struct px_server plex = {.url = "http://plex.test:32400"};
static const char thumb[] = "/library/metadata/33/thumb/3";
static const uint8_t *fixture;
static size_t length;
static uint8_t cover[PX_ART_BYTES];

int px_http_get(const struct px_server *server, const char *path, unsigned char **bytes,
                size_t *size, size_t max, char *error, size_t error_cap) {
    (void)error;
    (void)error_cap;
    assert(server == &plex && !strcmp(path, thumb));
    assert(max >= length && max <= 8 * 1024 * 1024);
    if (!fixture) return -1;
    *bytes = malloc(length);
    assert(*bytes);
    memcpy(*bytes, fixture, length);
    *size = length;
    return 0;
}

static int load(const uint8_t *data, size_t size) {
    fixture = data;
    length = size;
    return px_art_load(&plex, thumb, cover);
}

int main(void) {
    assert(px_art_load(&plex, "//other.test/cover", cover) == -1);
    assert(load(NULL, 0) == -1);
    assert(load(landscape, 8) == -1);
    assert(load(wide, sizeof wide) == -1);
    assert(!load(landscape, sizeof landscape));
    for (int x = 0; x < PX_ART_EDGE; ++x) {
        const uint8_t *top = cover + 4 * x;
        const uint8_t *bottom = top + 4 * PX_ART_EDGE * (PX_ART_EDGE - 1);
        assert(!top[0] && !top[1] && top[2] == 255 && top[3] == 255);
        assert(bottom[0] == 255 && !bottom[1] && !bottom[2] && bottom[3] == 255);
    }
    assert(!load(portrait, sizeof portrait));
    for (int i = 0; i < PX_ART_BYTES; i += 4) {
        assert(abs(cover[i] - 128) <= 1 && cover[i + 3] == 255);
        assert(cover[i] == cover[i + 1] && cover[i] == cover[i + 2]);
    }
    puts("Cover art tests passed (PNG, JPEG, square crop, BGRA and size limits).");
    return 0;
}
