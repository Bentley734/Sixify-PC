/* Opt-in only. Use the installed Plex configuration, read a small page,
 * decode to memory, and discard it. Never print or persist media or metadata.
 * SPDX-License-Identifier: GPL-3.0-or-later */
#include "../library.c"
#include "../player.h"
#include "../http.h"
#include <stdatomic.h>

static atomic_ullong connected, first_data;
static struct px_stream *timed_open(const struct px_server *server, const char *path,
                                    char *error, size_t cap)
{
    struct px_stream *s = px_stream_open(server,path,error,cap);
    connected = GetTickCount64();
    return s;
}
static int timed_read(struct px_stream *stream, void *data, size_t size)
{
    int count = px_stream_read(stream,data,size);
    if (count>0 && !first_data) first_data = GetTickCount64();
    return count;
}
#define px_stream_open timed_open
#define px_stream_read timed_read
#include "../player.c"

int main(int argc, char **argv)
{
    if (argc != 2) return 2;
    struct px_catalog c = {0};
    char err[200];
    size_t capacity = 0;
    if (server_read(argv[1], &c.server, err, sizeof err)) {
        puts("Configuration missing or invalid.");
        return 2;
    }
    if (!c.server.limit || c.server.limit > 12) c.server.limit = 12;
    int rc = c.server.playlist_id[0] || c.server.playlist[0] ?
        load_playlist(&c, &capacity, err, sizeof err) : load_sections(&c, &capacity, err, sizeof err);
    if (rc || !c.count) {
        puts(!strcmp(err, "Could not connect to Plex") ? "Connection failed." :
             !strcmp(err, "Plex rejected the saved token") ? "Plex rejected authorization." :
             "Library read failed or empty.");
        px_catalog_free(&c);
        return 3;
    }
    puts("Plex library accessible.");
    size_t i = 0;
    while (i+1 < c.count && c.tracks[i].duration_ms < 15000) ++i;
    ULONGLONG start = GetTickCount64();
    if (px_player_init() || px_player_play(&c.server, c.tracks+i)) return 4;
    px_catalog_free(&c);
    struct px_player_snapshot s = {0};
    do {
        Sleep(5);
        px_player_snapshot(&s);
    } while (s.state == PX_PLAYER_LOADING && GetTickCount64() - start < 15000);
    int ok = 0;
    if (s.state == PX_PLAYER_PLAYING) {
        printf("Headers in %llu ms, first data in %llu ms, ready in %llu ms.\n",
               connected-start,first_data-start,GetTickCount64()-start);
        start = GetTickCount64();
        int16_t pcm[512];
        unsigned nonzero = 0, missing = 0;
        for (unsigned j=0; j<1500; ++j) {
            while (GetTickCount64()-start < (j*256)/48) Sleep(1);
            size_t count = px_player_pull(pcm,256);
            if (count < 256) ++missing;
            for (size_t k=0; k<2*count; ++k) nonzero |= (pcm[k]!=0);
        }
        px_player_snapshot(&s);
        printf("8 s at 48 kHz: elapsed=%u ms, buffered=%u ms, underruns=%u, short blocks=%u, signal=%s.\n",
            s.elapsed_ms,s.buffered_ms,s.underruns,missing,nonzero?"yes":"no");
        ok = s.elapsed_ms == 8000 && nonzero && !missing && !s.underruns;
    } else puts("Stream did not start.");
    px_player_stop();
    px_player_shutdown();
    return ok ? 0 : 5;
}
