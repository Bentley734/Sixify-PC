#include "library.h"

#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef _WIN32
#include <windows.h>
#endif

enum { TRACKS = 18947, PHASE_LIMIT = 7 };
static unsigned track_pages;
static unsigned metadata_requests;
static unsigned requests;
static unsigned album_requests;
static int repeat_page;
static int playlists;
static int album_genres;

static void config_write(const char *file, const char *content) {
    FILE *f = fopen(file, "wb");
    assert(f);
    size_t n = strlen(content);
    assert(fwrite(content, 1, n, f) == n);
    assert(fclose(f) == 0);
}

#ifdef _WIN32
static void check_unicode_config(const char *file) {
    /* Create the file using the native filesystem API, then open it via UTF-8. */
    wchar_t wide[1024];
    char utf8[4096], error[128];
    int n = MultiByteToWideChar(CP_ACP, 0, file, -1, wide, 1000);
    assert(n > 0);
    wcscpy(wide + n - 1, L"-\u97f3\u697d.txt");
    assert(WideCharToMultiByte(CP_UTF8, 0, wide, -1, utf8, sizeof utf8, NULL, NULL));
    FILE *f = _wfopen(wide, L"wb");
    assert(f);
    assert(fputs("\xef\xbb\xbf  url = http://plex.test:32400/\r\n"
                 " ; comment\r\n\ttoken = synthetic-token \t\r\nlimit = 1", f) >= 0);
    assert(!fclose(f));
    struct px_catalog catalog = {0};
    assert(!px_catalog_load(utf8, &catalog, error, sizeof error) && catalog.count == 1);
    px_catalog_free(&catalog);
    assert(!_wremove(wide));
}
#endif

static void reply(const char *text, unsigned char **bytes, size_t *size, size_t max) {
    *size = strlen(text);
    assert(*size < max);
    *bytes = malloc(*size);
    assert(*bytes);
    memcpy(*bytes, text, *size);
}

int px_http_get(const struct px_server *server, const char *path, unsigned char **bytes,
                size_t *size, size_t max, char *error, size_t error_cap) {
    (void)error;
    (void)error_cap;
    assert(px_path_valid(path));
    assert(strcmp(server->url, "http://plex.test:32400") == 0);
    assert(strcmp(server->token, "synthetic-token") == 0);
    assert(!strstr(path, server->token));
    ++requests;
    if (!strcmp(path, "/library/sections")) {
        reply("{\"MediaContainer\":{\"Directory\":[{\"key\":\"4\",\"title\":\"Movies\",\"type\":\"movie\"},"
              "{\"key\":\"8\",\"title\":\"Other library\",\"type\":\"artist\"},"
              "{\"key\":\"9\",\"title\":\"Music\",\"type\":\"artist\"}]}}", bytes, size, max);
        return 0;
    }
    if (!strcmp(path, "/playlists?playlistType=audio")) {
        assert(playlists);
        reply("{\"MediaContainer\":{\"Metadata\":[{\"ratingKey\":123,\"title\":\"Road Trip\",\"playlistType\":\"audio\"}]}}",
              bytes, size, max);
        return 0;
    }
    if (!strcmp(path, "/library/metadata/4")) {
        ++metadata_requests;
        reply("{\"MediaContainer\":{\"Metadata\":[{\"ratingKey\":\"4\",\"Media\":[{\"Part\":["
              "{\"key\":\"//elsewhere/private.mp3\"},{\"key\":\"/library/parts/4/0/file.mp3\"}]}]}]}}",
              bytes, size, max);
        return 0;
    }
    const char *album_query = "/library/sections/9/all?type=9&X-Plex-Container-Start=";
    if (!strncmp(path, album_query, strlen(album_query))) {
        unsigned from = 2;
        assert(album_genres && sscanf(path + strlen(album_query), "%u", &from) == 1 && from < 2);
        ++album_requests;
        if (album_genres < 0) return -1;
        if (from == 0) {
            reply("{\"MediaContainer\":{\"size\":1,\"offset\":0,\"totalSize\":2,\"Metadata\":["
                  "{\"ratingKey\":\"22\",\"Genre\":[{\"tag\":\"Classical\"}]}]}}", bytes, size, max);
        } else {
            reply("{\"MediaContainer\":{\"size\":1,\"offset\":1,\"totalSize\":2,\"Metadata\":["
                  "{\"ratingKey\":71,\"Genre\":[{\"tag\":\"Ambient\"}]}]}}", bytes, size, max);
        }
        return 0;
    }
    const char *request = playlists ? "/playlists/123/items?" : "/library/sections/9/all?type=10&";
    assert(strncmp(path, request, strlen(request)) == 0);
    unsigned from = TRACKS + 1, wanted = 0;
    assert(sscanf(path + strlen(request), "X-Plex-Container-Start=%u&X-Plex-Container-Size=%u", &from, &wanted) == 2);
    ++track_pages;
    unsigned total = playlists ? 5 : TRACKS;
    if (repeat_page) from = 0;
    assert(from <= total && wanted <= 200 && wanted > 0);
    unsigned rows = total - from;
    if (rows > 137) rows = 137;
    if (rows > wanted) rows = wanted;
    size_t capacity = (size_t)rows * 512 + 256;
    char *text = malloc(capacity);
    assert(text);
    size_t used = (size_t)snprintf(text, capacity,
        "{\"MediaContainer\":{\"size\":%u,\"offset\":%u,\"totalSize\":%u,\"Metadata\":[", rows, from, total);
    for (unsigned i = 0; i < rows; ++i) {
        unsigned song = playlists ? 1 : from + i + 1;
        used += (size_t)snprintf(text + used, capacity - used,
            "%s{\"type\":\"track\",\"ratingKey\":%u,\"title\":\"Song %u \\u00e9 \\uD834\\uDD1E\",\"originalTitle\":\"Singer\","
            "\"grandparentTitle\":\"Album Artist\",\"parentTitle\":\"Album\",\"parentIndex\":2,\"index\":%u,\"duration\":123000,"
            "\"parentRatingKey\":\"71\",%s\"parentThumb\":\"/library/metadata/33/thumb/3\","
            "\"Media\":[{\"Part\":[{\"key\":\"%s\"}]}]}",
            i ? "," : "", song, song, i + 1, album_genres && song == 2 ? "" : "\"Genre\":[{\"tag\":\"Electronic\"}],",
            song == 4 ? "https://elsewhere/file.mp3" : "/library/parts/55/0/file.mp3");
        assert(used < capacity - 4);
    }
    snprintf(text + used, capacity - used, "]}}");
    reply(text, bytes, size, max);
    free(text);
    return 0;
}

int main(int argc, char **argv) {
    assert(argc == 2);
    const char *file = argv[1];
    const char *basic = "url=http://plex.test:32400/\r\ntoken=synthetic-token\r\nlimit=0\r\n";
    config_write(file, basic);
    struct px_catalog catalog = {0};
    char error[128], path[256];
    assert(px_catalog_load(file, &catalog, error, sizeof error) == 0);
    assert(catalog.count == TRACKS && track_pages > 100 && !strcmp(catalog.source, "Music"));
    assert(!strcmp(catalog.tracks[0].title, "Song 1 \xc3\xa9 \xf0\x9d\x84\x9e"));
    assert(!strcmp(catalog.tracks[0].artist, "Singer") && !strcmp(catalog.tracks[0].genre, "Electronic"));
    assert(catalog.tracks[0].disc == 2 && catalog.tracks[0].index == 1 && catalog.tracks[0].duration_ms == 123000);
    assert(!strcmp(catalog.tracks[0].thumb, "/library/metadata/33/thumb/3"));
    assert(px_track_path(&catalog.server, &catalog.tracks[0], path, sizeof path, error, sizeof error) == 0);
    assert(!strcmp(path, "/library/parts/55/0/file.mp3") && !metadata_requests);
    assert(px_track_path(&catalog.server, &catalog.tracks[3], path, sizeof path, error, sizeof error) == 0);
    assert(!strcmp(path, "/library/parts/4/0/file.mp3") && metadata_requests == 1);
    assert(!strcmp(catalog.tracks[TRACKS - 1].key, "18947"));
    px_catalog_free(&catalog);
    assert(!catalog.count && !catalog.tracks && !catalog.server.token[0]);

    repeat_page = 1;
    assert(px_catalog_load(file, &catalog, error, sizeof error) == -1);
    assert(strstr(error, "advance") && !catalog.tracks);
    repeat_page = 0;

    config_write(file, "url=http://plex.test:32400\ntoken=synthetic-token\nsection_id=Music\nlimit=7\n");
    assert(px_catalog_load(file, &catalog, error, sizeof error) == 0 && catalog.count == PHASE_LIMIT);
    px_catalog_free(&catalog);

    album_genres = 1;
    assert(!px_catalog_load(file, &catalog, error, sizeof error));
    assert(catalog.count == PHASE_LIMIT && album_requests == 2);
    assert(!strcmp(catalog.tracks[0].genre, "Electronic") && !strcmp(catalog.tracks[1].genre, "Ambient"));
    px_catalog_free(&catalog);
    album_genres = -1;
    assert(!px_catalog_load(file, &catalog, error, sizeof error));
    assert(catalog.count == PHASE_LIMIT && album_requests == 3 && !catalog.tracks[1].genre[0] && !error[0]);
    assert(!px_track_path(&catalog.server, &catalog.tracks[1], path, sizeof path, error, sizeof error));
    px_catalog_free(&catalog);
    album_genres = 0;

    playlists = 1;
    config_write(file, "url=http://plex.test:32400\ntoken=synthetic-token\nplaylist=Road Trip\n");
    assert(px_catalog_load(file, &catalog, error, sizeof error) == 0 && catalog.count == 5);
    assert(!strcmp(catalog.source, "Road Trip") && !strcmp(catalog.tracks[4].key, "1"));
    px_catalog_free(&catalog);
    playlists = 0;

#ifdef _WIN32
    check_unicode_config(file);
#endif
    unsigned before_invalid = requests;
    config_write(file, "url=http://user:token@plex.test:32400\ntoken=synthetic-token\n");
    assert(px_catalog_load(file, &catalog, error, sizeof error) == -1 && requests == before_invalid);
    assert(!strstr(error, "user:token") && !strstr(error, "synthetic-token"));
    assert(!px_path_valid("https://other.invalid") && !px_path_valid("//other.invalid"));
    assert(!px_path_valid("/%2fother.invalid") && !px_path_valid("/library/%0a/parts"));
    assert(!px_path_valid("/library/%") && !px_path_valid("/library/#x"));
    assert(px_path_valid("/library/parts/file%20name.mp3"));
    char huge[16386];
    memset(huge, ' ', sizeof huge);
    memcpy(huge, basic, strlen(basic));
    huge[sizeof huge - 1] = 0;
    config_write(file, huge);
    assert(px_catalog_load(file, &catalog, error, sizeof error) == -1 && requests == before_invalid);
    assert(remove(file) == 0);
    assert(px_catalog_load(file, &catalog, error, sizeof error) == -1 && requests == before_invalid);
    assert(strstr(error, "mods/Plexify/plex.txt"));
    puts("Plex library tests passed (18,947 tracks, paging, playlist order, settings and media paths).");
    return 0;
}
