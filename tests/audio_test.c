/* Exercise the production WinHTTP/MP3 path against a synthetic local server.
 * No audio device, game, or Plex installation is needed. */
#include "../player.h"
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x) do { if (!(x)) { \
    fprintf(stderr, "Failed at line %d: %s\n", __LINE__, #x); exit(1); \
} } while (0)

static struct px_player_snapshot status(void)
{
    struct px_player_snapshot s;
    px_player_snapshot(&s);
    return s;
}

static void wait_state(enum px_player_state state)
{
    ULONGLONG deadline = GetTickCount64() + 5000;
    while (GetTickCount64() < deadline && status().state != state && status().state != PX_PLAYER_ERROR)
        Sleep(2);
    struct px_player_snapshot s = status();
    if (s.state != state) fprintf(stderr, "Player state %d, expected %d: %s\n", s.state, state, s.error);
    CHECK(s.state == state);
}

static void get(const struct px_server *server, const char *path, size_t max, int success)
{
    unsigned char *body;
    size_t size;
    char error[128] = {0};
    int result = px_http_get(server, path, &body, &size, max, error, sizeof error);
    if (success && result) fprintf(stderr, "HTTP failure: %s\n", error);
    CHECK((result == 0) == success);
    if (success) CHECK(size == 5 && !strcmp((char *)body, "hello"));
    else CHECK(!size && !body && *error && !strstr(error, server->token));
    free(body);
}

int main(int argc, char **argv)
{
    CHECK(argc == 2);
    struct px_server server = {.token = "test-only"};
    snprintf(server.url, sizeof server.url, "%s", argv[1]);
    get(&server, "/hello", 5, 1);
    get(&server, "/hello", 4, 0);
    get(&server, "/chunks", 5, 1);
    get(&server, "/chunks", 4, 0);
    get(&server, "/cut", 5, 0);
    get(&server, "/rejected", 100, 0);
    get(&server, "/redirect", 100, 0);
    get(&server, "//bad/host", 100, 0);
    struct px_track song = {
        .key = "42", .part = "/library/parts/42/tone.mp3", .title = "Test", .artist = "PC"
    };
    int16_t pcm[2048];
    CHECK(!px_player_init());
    CHECK(!px_player_play(&server, &song));
    wait_state(PX_PLAYER_PLAYING);
    struct px_player_snapshot s = status();
    CHECK(!s.elapsed_ms && !s.finished_seq && !strcmp(s.title, song.title));
    Sleep(35);
    CHECK(!status().elapsed_ms && status().state == PX_PLAYER_PLAYING);
    px_player_pause(1);
    pcm[0] = 123;
    CHECK(!px_player_pull(pcm, 480) && pcm[0] == 123 && status().paused);
    px_player_volume(-3);
    px_player_pause(0);
    CHECK(status().volume == 0);
    CHECK(px_player_pull(pcm, 480) == 480);
    for (int i = 0; i < 960; ++i) CHECK(!pcm[i]);
    CHECK(status().elapsed_ms == 10);
    px_player_volume(120);
    CHECK(status().volume == 100);
    size_t total = 480;
    int peak = 0, crossings = 0, last = 0, tone_cycles = 0;
    ULONGLONG deadline = GetTickCount64() + 4000;
    while (status().state != PX_PLAYER_ENDED && GetTickCount64() < deadline) {
        size_t got = px_player_pull(pcm, 997);
        CHECK(got <= 997);
        for (size_t i = 0; i < got; ++i) {
            int v = pcm[2 * i];
            if (abs(v) > peak) peak = abs(v);
            /* Exclude near-silent MP3 padding from the pitch measurement. */
            if (v > 32 && last <= 0) {
                ++crossings;
                if (total+i >= 4800 && total+i < 28800) ++tone_cycles;
            }
            if (abs(v) > 32) last = v;
        }
        total += got;
        if (!got) Sleep(1);
    }
    CHECK(status().state == PX_PLAYER_ENDED && status().finished_seq == s.request_seq);
    printf("Decoded test tone: %zu frames, %d cycles in 500 ms\n", total, tone_cycles);
    CHECK(total == 37617 && peak > 1000 && crossings > 740 && crossings < 760);
    CHECK(tone_cycles==498 || tone_cycles==499); /* 997 Hz */
    CHECK(status().elapsed_ms == total * 1000 / 48000 && !px_player_pull(pcm, 10));

    /* Hold back the second half of a Plex response. Consume two seconds
     * from actual decoded MP3, then let the decoder refill through wrap. */
    strcpy(song.part, "/library/parts/42/delayed.mp3");
    CHECK(!px_player_play(&server, &song));
    wait_state(PX_PLAYER_PLAYING);
    deadline = GetTickCount64() + 4000;
    while (status().buffered_ms < 2100 && GetTickCount64() < deadline) Sleep(2);
    CHECK(status().buffered_ms >= 2100);
    unsigned before = status().underruns;
    ULONGLONG start = GetTickCount64();
    for (unsigned block = 0; block < 375; ++block) {
        while (GetTickCount64() - start < block * 256 / 48) Sleep(1);
        CHECK(px_player_pull(pcm, 256) == 256);
    }
    CHECK(status().elapsed_ms == 2000);
    get(&server, "/resume", 5, 1);
    deadline = GetTickCount64() + 4000;
    while (status().buffered_ms < 5000 && GetTickCount64() < deadline) Sleep(2);
    CHECK(status().buffered_ms >= 5000);
    size_t received = 375 * 256;
    deadline = GetTickCount64() + 4000;
    while (status().state != PX_PLAYER_ENDED && GetTickCount64() < deadline) {
        received += px_player_pull(pcm, 256);
        if (!(received % 2048)) Sleep(1);
    }
    CHECK(status().state == PX_PLAYER_ENDED && status().underruns == before);
    printf("Plex fixture: 2s HTTP interruption, %zu decoded frames without underruns\n", received);
    CHECK(received == 451396); /* ceil(12 x 30 MP3 frames x 1152 samples x 48000 / 44100) */

    /* The server withholds EOF until we prove streaming has started. */
    strcpy(song.part, "/library/parts/42/tone.flac");
    CHECK(!px_player_play(&server, &song));
    wait_state(PX_PLAYER_PLAYING);
    CHECK(status().request_seq != s.request_seq && !status().elapsed_ms);
    get(&server, "/release", 5, 1);
    px_player_stop();
    CHECK(status().state == PX_PLAYER_STOPPED && !px_player_pull(pcm, 1));
    strcpy(song.part, "/library/parts/42/bad.mp3");
    CHECK(!px_player_play(&server, &song));
    wait_state(PX_PLAYER_ERROR);
    CHECK(status().error[0] && !px_player_pull(pcm, 1));
    /* Start another long stream. This time leave it paused with a full
     * ring, then replace it without consuming any more frames. */
    strcpy(song.part, "/library/parts/42/delayed.mp3");
    CHECK(!px_player_play(&server, &song));
    wait_state(PX_PLAYER_PLAYING);
    px_player_pause(1);
    deadline = GetTickCount64() + 4000;
    while (status().buffered_ms < 5461 && GetTickCount64() < deadline) Sleep(2);
    CHECK(status().buffered_ms == 5461 && !status().elapsed_ms && status().paused);
    strcpy(song.key, "43");
    CHECK(!px_player_play(&server, &song));
    wait_state(PX_PLAYER_PLAYING);
    CHECK(!strcmp(status().key, "43") && !status().paused && !status().elapsed_ms);
    deadline = GetTickCount64() + 4000;
    while (status().buffered_ms < 5461 && GetTickCount64() < deadline) Sleep(2);
    CHECK(status().buffered_ms == 5461);
    px_player_shutdown(); /* Must wake a producer waiting on a full ring. */
    CHECK(!px_player_pull(pcm, 10) && status().state == PX_PLAYER_STOPPED);
    CHECK(!px_player_init());
    px_player_shutdown();
    puts("Passed HTTP limits, redirects, direct and transcoded MP3, 48 kHz pull, pause, gain, EOF and restart");
    return 0;
}
